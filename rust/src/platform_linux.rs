//! Linux backend (GTK3 via tao).
//! - Wayland: overlay + QuickPanel are wlr-layer-shell surfaces (Hyprland, Sway, KDE, ...), the only
//!   way to get a click-through, always-on-top, non-tiled full-monitor surface. Cursor position comes
//!   from the Hyprland IPC socket (Wayland itself never exposes a global cursor).
//! - X11: a normal override-style always-on-top window spanning the virtual screen; XQueryPointer.

use super::{MonitorRect, RectPx};
use gtk::cairo::{RectangleInt, Region};
use gtk::gdk;
use gtk::prelude::*;
use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::platform::unix::WindowExtUnix;
use tao::window::Window;

/// Last rect the overlay was placed at (layer surfaces report no position, so we remember it).
static OVERLAY_RECT: Mutex<Option<RectPx>> = Mutex::new(None);
/// Only in "follow" mode does the overlay hop to the cursor's monitor; a roaming/sleeping cat stays put.
static FOLLOW_CURSOR_DISPLAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_follow_cursor_display(on: bool) {
    FOLLOW_CURSOR_DISPLAY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The monitor the overlay is on now, when it must not follow the cursor (and that monitor still exists).
pub fn pinned_monitor(mons: &[MonitorRect]) -> Option<RectPx> {
    if FOLLOW_CURSOR_DISPLAY.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let cur = (*OVERLAY_RECT.lock().unwrap())?;
    mons.iter().map(|m| m.bounds).find(|b| b.x == cur.x && b.y == cur.y && b.w == cur.w && b.h == cur.h)
}

/// Yarn hitbox in overlay-local logical px: the only part of the overlay that takes clicks.
static YARN_SHAPE: Mutex<Vec<(i32, i32, i32)>> = Mutex::new(Vec::new());

pub fn uses_layer_shell() -> bool {
    gtk::is_initialized_main_thread() && is_wayland_display() && gtk_layer_shell::is_supported()
}

fn is_wayland_display() -> bool {
    gdk::Display::default()
        .map(|d| d.type_().name() == "GdkWaylandDisplay")
        .unwrap_or(false)
}

pub fn init_app_env() {
    // Monitors are queried before tao builds its event loop; gtk::init is idempotent.
    if let Err(e) = gtk::init() {
        eprintln!("CatCursorPet: GTK init failed: {}", e);
        std::process::exit(1);
    }
}

pub fn acquire_single_instance(allow_multi: bool) -> bool {
    if allow_multi {
        return true;
    }
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    let lock_path = format!("{}/cat_cursor_pet.lock", dir);
    if let Ok(file) = OpenOptions::new().create(true).write(true).open(&lock_path) {
        use std::os::unix::io::AsRawFd;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        const LOCK_EX: i32 = 2;
        const LOCK_NB: i32 = 4;
        let ok = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 };
        if ok {
            std::mem::forget(file); // held for the process lifetime; released by the OS on exit
        }
        return ok;
    }
    true
}

pub fn get_monitors_sorted() -> Vec<MonitorRect> {
    let mut list = Vec::new();
    if let Some(display) = gdk::Display::default() {
        for i in 0..display.n_monitors() {
            if let Some(m) = display.monitor(i) {
                let g = m.geometry();
                let wa = m.workarea();
                list.push(MonitorRect {
                    is_primary: m.is_primary(),
                    bounds: RectPx { x: g.x(), y: g.y(), w: g.width(), h: g.height() },
                    work: RectPx { x: wa.x(), y: wa.y(), w: wa.width(), h: wa.height() },
                    scale: m.scale_factor() as f64,
                });
            }
        }
    }
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.bounds.x.cmp(&b.bounds.x))
            .then_with(|| a.bounds.y.cmp(&b.bounds.y))
    });
    if list.is_empty() {
        let r = RectPx { x: 0, y: 0, w: 1920, h: 1080 };
        list.push(MonitorRect { is_primary: true, bounds: r, work: r, scale: 1.0 });
    }
    list
}

fn monitor_for_rect(r: RectPx) -> Option<gdk::Monitor> {
    let display = gdk::Display::default()?;
    display.monitor_at_point(r.x + r.w / 2, r.y + r.h / 2)
}

/// Turn a (still unrealized) tao window into a layer surface. Idempotent.
fn ensure_layer(win: &Window, layer: Layer, overlay: bool) {
    let gw = win.gtk_window();
    if gw.is_layer_window() {
        return;
    }
    if gw.is_realized() {
        // GTK requires init before realize; tao only realizes on first show, so this is a bug.
        eprintln!("CatCursorPet: window realized before layer-shell init; falling back to a normal window");
        return;
    }
    gw.init_layer_shell();
    gw.set_layer(layer);
    if overlay {
        gw.set_namespace("cat-cursor-pet");
        for e in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            gw.set_anchor(e, true);
        }
        // -1: cover the bar too (ignore other surfaces' exclusive zones) and reserve nothing.
        gw.set_exclusive_zone(-1);
        gw.set_keyboard_mode(KeyboardMode::None);
    } else {
        gw.set_namespace("cat-cursor-pet-panel");
        gw.set_anchor(Edge::Top, true);
        gw.set_anchor(Edge::Right, true);
        gw.set_layer_shell_margin(Edge::Top, 8);
        gw.set_layer_shell_margin(Edge::Right, 12);
        gw.set_keyboard_mode(KeyboardMode::OnDemand);
    }
}

/// The overlay helper process lives outside this one; record where it was sent.
pub fn remember_overlay_rect(r: RectPx) {
    *OVERLAY_RECT.lock().unwrap() = Some(r);
}

pub fn set_window_rect(win: &Window, r: RectPx) {
    *OVERLAY_RECT.lock().unwrap() = Some(r);
    if uses_layer_shell() {
        ensure_layer(win, Layer::Overlay, true);
        if let Some(m) = monitor_for_rect(r) {
            win.gtk_window().set_monitor(&m);
        }
        // The GTK window keeps its previous output's size when hopping; shrink it to the new one.
        win.gtk_window().resize(r.w.max(1), r.h.max(1));
        return;
    }
    win.set_outer_position(LogicalPosition::new(r.x as f64, r.y as f64));
    win.set_inner_size(LogicalSize::new(r.w as f64, r.h as f64));
}

pub fn get_window_rect(win: &Window) -> RectPx {
    if uses_layer_shell() && win.gtk_window().is_layer_window() {
        if let Some(r) = *OVERLAY_RECT.lock().unwrap() {
            return r;
        }
    }
    let s = win.scale_factor().max(0.5);
    let pos = win
        .outer_position()
        .map(|p| p.to_logical::<f64>(s))
        .unwrap_or(LogicalPosition::new(0.0, 0.0));
    let size = win.inner_size().to_logical::<f64>(s);
    RectPx {
        x: pos.x.round() as i32,
        y: pos.y.round() as i32,
        w: size.width.round() as i32,
        h: size.height.round() as i32,
    }
}

pub fn set_overlay_drag_level(_win: &Window, _dragging: bool) {}

pub fn position_quick_panel(panel_win: &Window) {
    let pm = get_monitors_sorted()[0].clone();
    let w = 356;
    let h = (800).min(pm.work.h - 50).max(320);
    if uses_layer_shell() {
        ensure_layer(panel_win, Layer::Overlay, false);
        let gw = panel_win.gtk_window();
        gw.set_size_request(w, h);
        gw.resize(w, h);
        return;
    }
    let x = (pm.work.x + pm.work.w - w - 12).max(pm.work.x + 8);
    panel_win.set_outer_position(LogicalPosition::new(x as f64, (pm.work.y + 8) as f64));
    panel_win.set_inner_size(LogicalSize::new(w as f64, h as f64));
}

/// Click-through everywhere except the yarn balls (which then get real pointer events in the page).
fn apply_input_shape(win: &Window) {
    let region = Region::create();
    for &(x, y, r) in YARN_SHAPE.lock().unwrap().iter() {
        // Approximate the circle with 2px horizontal strips.
        let mut dy = -r;
        while dy <= r {
            let half = ((r * r - dy * dy).max(0) as f64).sqrt() as i32;
            let _ = region.union_rectangle(&RectangleInt::new(x - half, y + dy, half * 2 + 1, 2));
            dy += 2;
        }
    }
    win.gtk_window().input_shape_combine_region(Some(&region));
}

pub fn set_yarn_input_shape(win: &Window, balls: &[(i32, i32, i32)]) {
    *YARN_SHAPE.lock().unwrap() = balls.to_vec();
    apply_input_shape(win);
}

pub fn apply_overlay_styles(win: &Window) {
    if uses_layer_shell() {
        ensure_layer(win, Layer::Overlay, true);
    }
    apply_input_shape(win);
}

pub fn configure_panel_styles(panel_win: &Window) {
    if uses_layer_shell() {
        ensure_layer(panel_win, Layer::Overlay, false);
    }
}

pub fn ensure_overlay_highest(_overlay_win: &Window, _panel_win: &Window) {}

/// True while a popup window is on screen, such as WebKit's list for a <select> (tooltips excluded).
pub fn popup_menu_open() -> bool {
    gtk::Window::list_toplevels().iter().any(|w| {
        w.downcast_ref::<gtk::Window>().is_some_and(|w| {
            w.window_type() == gtk::WindowType::Popup && w.is_visible()
                && gtk::glib::prelude::ObjectExt::type_(w).name() != "GtkTooltipWindow"
        })
    })
}


pub fn get_cursor_pos() -> Option<(i32, i32)> {
    CursorSource::new().query().map(|(x, y, _)| (x, y))
}

/// Global pointer reader: Hyprland IPC on Wayland, XQueryPointer on X11.
pub enum CursorSource {
    Hyprland(String),
    /// KDE Plasma on Wayland: KWin pushes the cursor to us (one shared tracker per process).
    KWin(&'static crate::kwin_cursor::KWinCursor),
    X11(*mut x11::xlib::Display),
    None,
}

// The X11 display pointer is only ever used by the thread that owns the CursorSource.
unsafe impl Send for CursorSource {}

impl CursorSource {
    pub fn new() -> Self {
        if let Ok(sig) = std::env::var("HYPRLAND_INSTANCE_SIGNATURE") {
            let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
            for p in [format!("{}/hypr/{}/.socket.sock", rt, sig), format!("/tmp/hypr/{}/.socket.sock", sig)] {
                if std::path::Path::new(&p).exists() {
                    return CursorSource::Hyprland(p);
                }
            }
        }
        let wayland = std::env::var("WAYLAND_DISPLAY").is_ok()
            && std::env::var("GDK_BACKEND").map(|b| b != "x11").unwrap_or(true);
        if wayland {
            static KWIN: std::sync::OnceLock<Option<crate::kwin_cursor::KWinCursor>> = std::sync::OnceLock::new();
            if let Some(k) = KWIN.get_or_init(crate::kwin_cursor::KWinCursor::start).as_ref() {
                return CursorSource::KWin(k);
            }
        }
        if !wayland {
            let d = unsafe { x11::xlib::XOpenDisplay(std::ptr::null()) };
            if !d.is_null() {
                return CursorSource::X11(d);
            }
        }
        CursorSource::None
    }

    pub fn is_none(&self) -> bool {
        matches!(self, CursorSource::None)
    }

    /// (x, y, X11 button mask). The mask is always 0 on Wayland: no compositor exposes buttons.
    pub fn query(&mut self) -> Option<(i32, i32, u32)> {
        match self {
            CursorSource::Hyprland(path) => {
                let mut s = UnixStream::connect(&*path).ok()?;
                s.write_all(b"j/cursorpos").ok()?;
                let mut buf = String::new();
                s.read_to_string(&mut buf).ok()?;
                let v: serde_json::Value = serde_json::from_str(&buf).ok()?;
                Some((v.get("x")?.as_f64()? as i32, v.get("y")?.as_f64()? as i32, 0))
            }
            CursorSource::X11(d) => unsafe {
                let root = x11::xlib::XDefaultRootWindow(*d);
                let (mut rr, mut cr) = (0, 0);
                let (mut rx, mut ry, mut wx, mut wy) = (0, 0, 0, 0);
                let mut mask = 0u32;
                let ok = x11::xlib::XQueryPointer(*d, root, &mut rr, &mut cr, &mut rx, &mut ry, &mut wx, &mut wy, &mut mask);
                if ok == 0 { None } else { Some((rx, ry, mask)) }
            },
            CursorSource::KWin(k) => k.query().map(|(x, y)| (x, y, 0)),
            CursorSource::None => None,
        }
    }
}

impl Drop for CursorSource {
    fn drop(&mut self) {
        if let CursorSource::X11(d) = self {
            unsafe { x11::xlib::XCloseDisplay(*d) };
        }
    }
}
