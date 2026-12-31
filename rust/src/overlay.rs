//! The cat overlay: the full-screen, click-through surface the cat is drawn in.
//!
//! - `Native`: a tao window with a wry web view (Windows, macOS, Linux/X11, and the fallback).
//! - `Helper` (Linux/Wayland): the `CatCursorPetOverlay` process (overlay-gtk4), GTK4 + WebKit 6.
//!   GTK3's web view copies every full-screen frame from the GPU back to the CPU before showing
//!   it; GTK4 hands it to the compositor directly (measured: half the CPU, ~40% less GPU at 60 fps).

use crate::config::Settings;
use crate::platform::{self, RectPx};
use serde_json::{json, Value};
use tao::window::{Window, WindowId};
use wry::WebView;

pub enum Overlay {
    Native { win: Window, wv: WebView },
    #[cfg(target_os = "linux")]
    Helper(helper::Helper),
}

fn config_payload(settings: &Settings, toast: Option<&str>, silent: bool) -> String {
    let mut cfg_val = serde_json::to_value(settings).unwrap_or(json!({}));
    if let (Some(obj), Some(t)) = (cfg_val.as_object_mut(), toast) {
        obj.insert("toast".to_string(), Value::String(t.to_string()));
    }
    json!({ "silent": silent, "config": cfg_val }).to_string()
}

fn action_payload(action: &str, payload: Option<Value>) -> String {
    json!({ "action": action, "payload": payload }).to_string()
}

impl Overlay {
    /// One fast "x:..." message (mouse, bounds, volume) to the page.
    pub fn eval_fast(&self, s: &str) {
        match self {
            Overlay::Native { wv, .. } => native_eval_fast(wv, s),
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.send(&format!("f {}", s)),
        }
    }

    pub fn eval_config(&self, settings: &Settings, toast: Option<&str>, silent: bool) {
        let p = config_payload(settings, toast, silent);
        match self {
            Overlay::Native { wv, .. } => {
                let _ = wv.evaluate_script(&format!("window.__petConfig&&window.__petConfig({})", p));
            }
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.send(&format!("c {}", p)),
        }
    }

    pub fn eval_action(&self, action: &str, payload: Option<Value>) {
        let p = action_payload(action, payload);
        match self {
            Overlay::Native { wv, .. } => {
                let _ = wv.evaluate_script(&format!("window.__petAction&&window.__petAction({})", p));
            }
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.send(&format!("a {}", p)),
        }
    }

    pub fn set_rect(&self, r: RectPx) {
        match self {
            Overlay::Native { win, .. } => platform::set_window_rect(win, r),
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.set_rect(r),
        }
    }

    /// Where the overlay really is (the OS may have moved or resized a native window).
    pub fn rect(&self) -> RectPx {
        match self {
            Overlay::Native { win, .. } => platform::get_window_rect(win),
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.rect.get(),
        }
    }

    /// Click-through and stacking; re-applied after every move.
    pub fn apply_styles(&self) {
        match self {
            Overlay::Native { win, .. } => {
                // Linux: apply_overlay_styles sets the input region itself (tao's async request would override it).
                #[cfg(not(target_os = "linux"))]
                let _ = win.set_ignore_cursor_events(true);
                platform::apply_overlay_styles(win);
            }
            #[cfg(target_os = "linux")]
            Overlay::Helper(_) => {}
        }
    }

    pub fn set_visible(&self, visible: bool) {
        match self {
            Overlay::Native { win, .. } => win.set_visible(visible),
            #[cfg(target_os = "linux")]
            Overlay::Helper(h) => h.send(if visible { "v 1" } else { "v 0" }),
        }
    }

    /// Linux: the yarn balls (overlay px) are the only parts of the overlay that take clicks.
    #[cfg(target_os = "linux")]
    pub fn set_yarn_shape(&self, balls: &[(i32, i32, i32)]) {
        match self {
            Overlay::Native { win, .. } => platform::set_yarn_input_shape(win, balls),
            Overlay::Helper(h) => h.send(&if balls.is_empty() {
                "y -".to_string()
            } else {
                let nums: Vec<String> = balls.iter().map(|(x, y, r)| format!("{} {} {}", x, y, r)).collect();
                format!("y {}", nums.join(" "))
            }),
        }
    }

    pub fn raise_above(&self, panel_win: &Window) {
        match self {
            Overlay::Native { win, .. } => platform::ensure_overlay_highest(win, panel_win),
            #[cfg(target_os = "linux")]
            Overlay::Helper(_) => {}
        }
    }

    pub fn set_drag_level(&self, dragging: bool) {
        match self {
            Overlay::Native { win, .. } => platform::set_overlay_drag_level(win, dragging),
            #[cfg(target_os = "linux")]
            Overlay::Helper(_) => {}
        }
    }

    /// The native window's id, for its OS move/resize events (the helper has none).
    pub fn window_id(&self) -> Option<WindowId> {
        match self {
            Overlay::Native { win, .. } => Some(win.id()),
            #[cfg(target_os = "linux")]
            Overlay::Helper(_) => None,
        }
    }
}

// Linux: evaluate_script compiles a new script per call and WebKit keeps every one (~3.5 KB each,
// measured), which leaked hundreds of MB a day at one message per mouse move. Calling one fixed
// function body with the message as an argument does not.
#[cfg(target_os = "linux")]
fn native_eval_fast(wv: &WebView, s: &str) {
    use webkit2gtk::WebViewExt;
    use wry::WebViewExtUnix;
    let args = gtk::glib::VariantDict::new(None);
    args.insert("s", s);
    wv.webview().call_async_javascript_function(
        "window.__petFast && window.__petFast(s)",
        Some(&args.end()),
        None,
        None,
        None::<&gtk::gio::Cancellable>,
        |_| (),
    );
}

#[cfg(not(target_os = "linux"))]
fn native_eval_fast(wv: &WebView, s: &str) {
    if let Ok(js_str) = serde_json::to_string(s) {
        let _ = wv.evaluate_script(&format!("window.__petFast&&window.__petFast({})", js_str));
    }
}

#[cfg(target_os = "linux")]
pub mod helper {
    use crate::platform::{self, RectPx};
    use std::cell::{Cell, RefCell};
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Child, ChildStdin, Command, Stdio};

    pub struct Helper {
        stdin: RefCell<ChildStdin>,
        child: Child,
        pub rect: Cell<RectPx>,
    }

    impl Helper {
        /// Start `CatCursorPetOverlay` from next to this executable. Each stdout line is one page
        /// message; `on_line(None)` once the process has gone.
        pub fn spawn(data_dir: &Path, renderer: &str, on_line: impl Fn(Option<String>) + Send + 'static) -> std::io::Result<Helper> {
            let exe = std::env::current_exe()?.with_file_name("CatCursorPetOverlay");
            let mut cmd = Command::new(&exe);
            cmd.arg("--data-dir").arg(data_dir).stdin(Stdio::piped()).stdout(Stdio::piped());
            // The panel's choice beats an inherited GSK_RENDERER (Omarchy sets "gl" on NVIDIA).
            if !renderer.is_empty() {
                cmd.env("GSK_RENDERER", renderer);
            }
            let mut child = cmd.spawn()?;
            let stdin = child.stdin.take().expect("piped stdin");
            let stdout = child.stdout.take().expect("piped stdout");
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    on_line(Some(line));
                }
                on_line(None);
            });
            Ok(Helper { stdin: RefCell::new(stdin), child, rect: Cell::new(RectPx { x: 0, y: 0, w: 1, h: 1 }) })
        }

        pub fn send(&self, line: &str) {
            let mut w = self.stdin.borrow_mut();
            if writeln!(w, "{}", line.replace('\n', " ")).and_then(|_| w.flush()).is_err() {
                eprintln!("CatCursorPet: overlay process is gone");
            }
        }

        pub fn set_rect(&self, r: RectPx) {
            self.rect.set(r);
            platform::remember_overlay_rect(r);
            self.send(&format!("r {} {} {} {}", r.x, r.y, r.w, r.h));
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            self.send("q");
            let _ = self.child.wait();
        }
    }
}
