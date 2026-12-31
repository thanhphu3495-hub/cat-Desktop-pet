#[path = "../../src/assets.rs"]
#[allow(dead_code)]
mod assets;

use gtk4 as gtk;
use gtk::cairo::{RectangleInt, Region};
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use webkit6::prelude::*;

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let data_dir = args
        .iter()
        .position(|a| a == "--data-dir")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let app = gtk::Application::builder()
        .application_id("local.catcursorpet.overlay")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| build(app, data_dir.clone()));
    app.run_with_args::<&str>(&[]);
}

fn send_ipc(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", line.replace('\n', " "));
    let _ = out.flush();
}

fn serve(req: &webkit6::URISchemeRequest, data_dir: &Option<PathBuf>) {
    let path = req.path().map(|p| p.to_string()).unwrap_or_default();
    let found: Option<(Vec<u8>, &str)> = if let Some(name) = path.strip_prefix("/vrm/") {
        // VRM pet models live in <data dir>/vrm/*.vrm (user-provided, never embedded).
        let name = glib::Uri::unescape_string(name, None::<&str>).map(|s| s.to_string()).unwrap_or_default();
        let ok = name.to_lowercase().ends_with(".vrm") && !name.contains('/') && !name.contains('\\') && !name.contains("..");
        data_dir
            .as_ref()
            .filter(|_| ok)
            .and_then(|d| std::fs::read(d.join("vrm").join(&name)).ok())
            .map(|b| (b, "application/octet-stream"))
    } else {
        assets::get_web_asset(&path).map(|a| (a.data.into_owned(), a.mime))
    };
    match found {
        Some((bytes, mime)) => {
            let len = bytes.len() as i64;
            let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
            req.finish(&stream, len, Some(mime));
        }
        None => req.finish_error(&mut glib::Error::new(gio::IOErrorEnum::NotFound, "not found")),
    }
}

/// Click-through everywhere except the yarn balls, which then get real pointer events in the page.
fn apply_input_shape(win: &gtk::ApplicationWindow, balls: &[(i32, i32, i32)]) {
    let Some(surface) = win.surface() else { return };
    let region = Region::create();
    for &(x, y, r) in balls {
        // Approximate the circle with 2px horizontal strips.
        let mut dy = -r;
        while dy <= r {
            let half = ((r * r - dy * dy).max(0) as f64).sqrt() as i32;
            let _ = region.union_rectangle(&RectangleInt::new(x - half, y + dy, half * 2 + 1, 2));
            dy += 2;
        }
    }
    surface.set_input_region(Some(&region));
}

/// Call one fixed function body with the message as an argument: WebKit keeps every distinct
/// evaluated script, so a new script per mouse move would leak.
fn call_js(view: &webkit6::WebView, body: &str, arg: &str) {
    let args = glib::VariantDict::new(None);
    args.insert("s", arg);
    view.call_async_javascript_function(body, Some(&args.end()), None, None, None::<&gio::Cancellable>, |_| ());
}

fn find_monitor(x: i32, y: i32, w: i32, h: i32) -> Option<gdk::Monitor> {
    let monitors = gdk::Display::default()?.monitors();
    (0..monitors.n_items())
        .filter_map(|i| monitors.item(i).and_downcast::<gdk::Monitor>())
        .find(|m| {
            let g = m.geometry();
            g.x() == x && g.y() == y && g.width() == w && g.height() == h
        })
}

fn build(app: &gtk::Application, data_dir: Option<PathBuf>) {
    let win = gtk::ApplicationWindow::new(app);
    win.init_layer_shell();
    win.set_layer(Layer::Overlay);
    win.set_namespace(Some("cat-cursor-pet"));
    for e in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        win.set_anchor(e, true);
    }
    // -1: cover the bar too (ignore other surfaces' exclusive zones) and reserve nothing.
    win.set_exclusive_zone(-1);
    win.set_keyboard_mode(KeyboardMode::None);

    let css = gtk::CssProvider::new();
    css.load_from_string("window, window.background { background: transparent; }");
    gtk::style_context_add_provider_for_display(&gdk::Display::default().expect("no display"), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let ctx = webkit6::WebContext::default().expect("no WebKit context");
    if let Some(sec) = ctx.security_manager() {
        sec.register_uri_scheme_as_secure("pet");
        sec.register_uri_scheme_as_cors_enabled("pet");
    }
    ctx.register_uri_scheme("pet", move |req| serve(req, &data_dir));

    let ucm = webkit6::UserContentManager::new();
    ucm.register_script_message_handler("ipc", None);
    ucm.connect_script_message_received(Some("ipc"), |_, v| send_ipc(&v.to_str()));

    let view = webkit6::WebView::builder().web_context(&ctx).user_content_manager(&ucm).build();
    view.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
    win.set_child(Some(&view));

    let yarn = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(i32, i32, i32)>::new()));
    {
        let yarn = yarn.clone();
        win.connect_map(move |w| apply_input_shape(w, &yarn.borrow()));
    }

    let (tx, rx) = async_channel::unbounded::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send_blocking(line).is_err() {
                break;
            }
        }
    });
    {
        let (win, view, app) = (win.clone(), view.clone(), app.clone());
        glib::spawn_future_local(async move {
            while let Ok(line) = rx.recv().await {
                let (cmd, rest) = line.split_at(line.len().min(1));
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                match cmd {
                    "f" => call_js(&view, "window.__petFast && window.__petFast(s)", rest),
                    "c" => call_js(&view, "window.__petConfig && window.__petConfig(JSON.parse(s))", rest),
                    "a" => call_js(&view, "window.__petAction && window.__petAction(JSON.parse(s))", rest),
                    "r" => {
                        let n: Vec<i32> = rest.split(' ').filter_map(|t| t.parse().ok()).collect();
                        if let [x, y, w, h] = n[..] {
                            match find_monitor(x, y, w, h) {
                                Some(m) => win.set_monitor(Some(&m)),
                                None => eprintln!("CatCursorPetOverlay: no monitor at {} {} {} {}", x, y, w, h),
                            }
                        }
                    }
                    "y" => {
                        let n: Vec<i32> = rest.split(' ').filter_map(|t| t.parse().ok()).collect();
                        // "y x y r [x y r ...]" or "y -" (no balls)
                        *yarn.borrow_mut() = n.chunks_exact(3).map(|c| (c[0], c[1], c[2])).collect();
                        apply_input_shape(&win, &yarn.borrow());
                    }
                    "v" => win.set_visible(rest == "1"),
                    "q" => break,
                    _ => eprintln!("CatCursorPetOverlay: unknown command {:?}", line),
                }
            }
            // stdin closed (the main app exited) or "q": go too.
            app.quit();
        });
    }

    view.load_uri("pet://localhost/index.html");
    win.present();
    watch_frames(&win);
}

fn log_ipc(msg: &str) {
    send_ipc(&format!("{{\"t\":\"log\",\"msg\":\"{}\"}}", msg.replace('\\', "\\\\").replace('"', "\\\"")));
}

/// Watchdog for the overlay going stale after a screen lock: the page keeps drawing at full rate
/// but the window stops presenting (seen once: web process busy, this process nearly idle). When
/// the window's frame clock stays under STALL_FPS for STALL_CHECKS windows in a row, remap it
/// (hide + show), which gives the compositor a fresh surface and WebKit fresh buffers. While the
/// screen is locked the compositor sends no frames either, so a remap can also fire there; it is
/// rate-limited and harmless.
fn watch_frames(win: &gtk::ApplicationWindow) {
    const CHECK_SECS: u32 = 2;
    const STALL_FPS: u32 = 10;
    const STALL_CHECKS: u32 = 3;
    const REMAP_COOLDOWN_SECS: u64 = 30;
    let frames = std::rc::Rc::new(std::cell::Cell::new(0u32));
    {
        let frames = frames.clone();
        win.add_tick_callback(move |_, _| {
            frames.set(frames.get() + 1);
            glib::ControlFlow::Continue
        });
    }
    let stalled = std::cell::Cell::new(0u32);
    let last_remap = std::cell::Cell::new(None::<std::time::Instant>);
    let win = win.clone();
    glib::timeout_add_seconds_local(CHECK_SECS, move || {
        let fps = frames.replace(0) / CHECK_SECS;
        if !win.is_visible() || fps >= STALL_FPS {
            stalled.set(0);
            return glib::ControlFlow::Continue;
        }
        stalled.set(stalled.get() + 1);
        let cooled = last_remap.get().map_or(true, |t| t.elapsed().as_secs() >= REMAP_COOLDOWN_SECS);
        if stalled.get() >= STALL_CHECKS && cooled {
            log_ipc(&format!("overlay: window presenting at {} fps for {}s, remapping", fps, CHECK_SECS * STALL_CHECKS));
            stalled.set(0);
            last_remap.set(Some(std::time::Instant::now()));
            win.set_visible(false);
            win.set_visible(true);
        }
        glib::ControlFlow::Continue
    });
}
