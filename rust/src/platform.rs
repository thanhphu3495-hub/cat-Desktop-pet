//! Platform abstraction layer for Windows 10/11 (Win32) & macOS Apple Silicon M4 (AppKit + CoreGraphics).

use serde_json::{json, Value};
use tao::window::Window;

#[derive(Debug, Clone, Copy)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone)]
pub struct MonitorRect {
    pub is_primary: bool,
    pub bounds: RectPx,
    pub work: RectPx,
    pub scale: f64,
}

#[cfg(target_os = "windows")]
pub const BASE_URL: &str = "http://pet.localhost";

#[cfg(target_os = "macos")]
pub const BASE_URL: &str = "pet://localhost";

pub fn compute_target_bounds(monitor_index: usize) -> RectPx {
    let mons = get_monitors_sorted();
    if monitor_index > 0 && monitor_index <= mons.len() {
        let wa = mons[monitor_index - 1].work;
        #[cfg(target_os = "windows")]
        return RectPx {
            x: wa.x + 1,
            y: wa.y + 1,
            w: (wa.w - 2).max(320),
            h: (wa.h - 2).max(240),
        };
        #[cfg(target_os = "macos")]
        return RectPx {
            x: wa.x,
            y: wa.y,
            w: wa.w.max(320),
            h: wa.h.max(240),
        };
    }
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_r = i32::MIN;
    let mut max_b = i32::MIN;
    for m in &mons {
        min_x = min_x.min(m.work.x);
        min_y = min_y.min(m.work.y);
        max_r = max_r.max(m.work.x + m.work.w);
        max_b = max_b.max(m.work.y + m.work.h);
    }
    #[cfg(target_os = "windows")]
    return RectPx {
        x: min_x + 1,
        y: min_y + 1,
        w: (max_r - min_x - 2).max(320),
        h: (max_b - min_y - 2).max(240),
    };
    #[cfg(target_os = "macos")]
    return RectPx {
        x: min_x,
        y: min_y,
        w: (max_r - min_x).max(320),
        h: (max_b - min_y).max(240),
    };
}

/// "s:x,y,w,h;..." message with the work areas the overlay currently covers.
pub fn screens_message(monitor_index: usize) -> String {
    let mons = get_monitors_sorted();
    let areas: Vec<String> = mons
        .iter()
        .enumerate()
        .filter(|(i, _)| monitor_index == 0 || monitor_index > mons.len() || i + 1 == monitor_index)
        .map(|(_, m)| format!("{},{},{},{},{}", m.work.x, m.work.y, m.work.w, m.work.h, m.scale))
        .collect();
    format!("s:{}", areas.join(";"))
}

pub fn monitor_list_json() -> Value {
    let mons = get_monitors_sorted();
    let mut arr = vec![json!({ "index": 0, "label": "Tất cả màn hình (Ghép ngang)" })];
    for (i, m) in mons.iter().enumerate() {
        let tag = if m.is_primary { " (Chính)" } else { "" };
        arr.push(json!({
            "index": i + 1,
            "label": format!("Màn hình {}{} — {}×{}", i + 1, tag, m.bounds.w, m.bounds.h),
        }));
    }
    Value::Array(arr)
}

// ========================================================================= WINDOWS IMPLEMENTATION
#[cfg(target_os = "windows")]
mod imp {
    use super::{MonitorRect, RectPx};
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{
        BOOL, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible,
        SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST,
        SPI_SETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        SWP_NOZORDER, SWP_SHOWWINDOW, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    const MONITORINFOF_PRIMARY: u32 = 1;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *const std::ffi::c_void,
            b_initial_owner: BOOL,
            lp_name: *const u16,
        ) -> HANDLE;
    }

    pub fn init_app_env() {
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "--autoplay-policy=no-user-gesture-required --force-color-profile=srgb --disable-direct-composition-video-overlays --disable-background-timer-throttling --disable-renderer-backgrounding",
        );
    }

    pub fn acquire_single_instance() -> bool {
        let name: Vec<u16> = "Global\\CatCursorPet_Rust_SingleInstance\0"
            .encode_utf16()
            .collect();
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
            if h.is_null() {
                return true;
            }
            windows_sys::Win32::Foundation::GetLastError()
                != windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS
        }
    }

    unsafe extern "system" fn monitor_enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam as *mut Vec<MonitorRect>);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let mut dpi_x: u32 = 96;
            let mut dpi_y: u32 = 96;
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let scale = (dpi_x.max(96) as f64) / 96.0;
            list.push(MonitorRect {
                is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
                bounds: RectPx {
                    x: mi.rcMonitor.left,
                    y: mi.rcMonitor.top,
                    w: mi.rcMonitor.right - mi.rcMonitor.left,
                    h: mi.rcMonitor.bottom - mi.rcMonitor.top,
                },
                work: RectPx {
                    x: mi.rcWork.left,
                    y: mi.rcWork.top,
                    w: mi.rcWork.right - mi.rcWork.left,
                    h: mi.rcWork.bottom - mi.rcWork.top,
                },
                scale,
            });
        }
        1
    }

    pub fn get_monitors_sorted() -> Vec<MonitorRect> {
        let mut list: Vec<MonitorRect> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(monitor_enum_cb),
                (&mut list as *mut Vec<MonitorRect>) as LPARAM,
            );
        }
        list.sort_by(|a, b| {
            b.is_primary
                .cmp(&a.is_primary)
                .then_with(|| a.bounds.x.cmp(&b.bounds.x))
                .then_with(|| a.bounds.y.cmp(&b.bounds.y))
        });
        if list.is_empty() {
            list.push(MonitorRect {
                is_primary: true,
                bounds: RectPx { x: 0, y: 0, w: 1920, h: 1080 },
                work: RectPx { x: 0, y: 0, w: 1920, h: 1032 },
                scale: 1.0,
            });
        }
        list
    }

    /// Move + resize in one call and return the rect the window really ended up with.
    pub fn set_window_rect(win: &Window, r: RectPx) -> RectPx {
        let hwnd = win.hwnd() as HWND;
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                r.x,
                r.y,
                r.w,
                r.h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rc) != 0 && rc.right > rc.left && rc.bottom > rc.top {
                return RectPx {
                    x: rc.left,
                    y: rc.top,
                    w: rc.right - rc.left,
                    h: rc.bottom - rc.top,
                };
            }
        }
        r
    }

    static ON_DISPLAY_CHANGE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    unsafe extern "system" fn fixed_size_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        notify: usize,
    ) -> LRESULT {
        match msg {
            // Both windows are laid out in physical pixels by this module. tao's default handler
            // would rescale them by the DPI ratio: the cat drifts off the cursor and the
            // QuickPanel grows past the screen edge.
            WM_DPICHANGED => return 0,
            WM_DISPLAYCHANGE if notify != 0 => {
                if let Some(f) = ON_DISPLAY_CHANGE.get() {
                    f();
                }
            }
            WM_SETTINGCHANGE if notify != 0 && wparam == SPI_SETWORKAREA as usize => {
                if let Some(f) = ON_DISPLAY_CHANGE.get() {
                    f();
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    /// Keep the overlay size independent of DPI changes and report monitor layout changes.
    pub fn watch_display_changes(win: &Window, on_change: impl Fn() + Send + Sync + 'static) {
        let _ = ON_DISPLAY_CHANGE.set(Box::new(on_change));
        unsafe {
            SetWindowSubclass(win.hwnd() as HWND, Some(fixed_size_subclass_proc), 0xCA7, 1);
        }
    }

    /// Stop tao from resizing the QuickPanel when it moves to a monitor with another DPI.
    pub fn ignore_dpi_rescale(win: &Window) {
        unsafe {
            SetWindowSubclass(win.hwnd() as HWND, Some(fixed_size_subclass_proc), 0xCA7, 0);
        }
    }

    pub fn position_quick_panel(panel_win: &Window, height: f64) {
        let pm = get_monitors_sorted()[0].clone();
        let w = ((356.0 * pm.scale).round() as i32).min(pm.work.w - 20);
        let h = ((height * pm.scale).round() as i32).min(pm.work.h - 20);
        let x = (pm.work.x + pm.work.w - w - 12).max(pm.work.x + 8);
        let y = (pm.work.y + pm.work.h - h - 12).max(pm.work.y + 8);
        set_window_rect(panel_win, RectPx { x, y, w, h });
    }

    pub fn apply_overlay_styles(win: &Window) {
        let hwnd = win.hwnd() as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = ex
                | (WS_EX_LAYERED as isize)
                | (WS_EX_TRANSPARENT as isize)
                | (WS_EX_NOACTIVATE as isize)
                | (WS_EX_TOOLWINDOW as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn configure_panel_styles(panel_win: &Window) {
        unsafe {
            let pref: u32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                panel_win.hwnd() as HWND,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&pref as *const u32) as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub fn ensure_overlay_highest(overlay_win: &Window, panel_win: &Window) {
        let ov_hwnd = overlay_win.hwnd() as HWND;
        let pn_hwnd = panel_win.hwnd() as HWND;
        let panel_vis = panel_win.is_visible();
        unsafe {
            let mut need_raise = false;
            let mut w = GetWindow(ov_hwnd, GW_HWNDPREV);
            let mut guard = 0;
            while !w.is_null() && guard < 32 {
                guard += 1;
                if IsWindowVisible(w) != 0 && !(panel_vis && w == pn_hwnd) {
                    need_raise = true;
                    break;
                }
                w = GetWindow(w, GW_HWNDPREV);
            }
            if !need_raise {
                return;
            }
            SetWindowPos(
                ov_hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
            if panel_vis {
                SetWindowPos(
                    pn_hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn get_cursor_pos() -> Option<(i32, i32)> {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            if GetCursorPos(&mut pt) != 0 {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }
}

// ========================================================================= MACOS APPLE SILICON (M1-M4) IMPLEMENTATION
#[cfg(target_os = "macos")]
mod imp {
    use super::{MonitorRect, RectPx};
    use std::ffi::{c_char, c_void, CStr};
    use std::fs::OpenOptions;
    use tao::dpi::{LogicalPosition, LogicalSize};
    use tao::platform::macos::WindowExtMacOS;
    use tao::window::Window;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(
            max_displays: u32,
            active_displays: *mut u32,
            display_count: *mut u32,
        ) -> i32;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    unsafe fn sel(name: &CStr) -> *mut c_void {
        sel_registerName(name.as_ptr())
    }

    unsafe fn msg_send_0(obj: *mut c_void, s: *mut c_void) -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s)
    }

    unsafe fn msg_send_bool(obj: *mut c_void, s: *mut c_void, v: i8) {
        let f: extern "C" fn(*mut c_void, *mut c_void, i8) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, v);
    }

    unsafe fn msg_send_isize(obj: *mut c_void, s: *mut c_void, v: isize) {
        let f: extern "C" fn(*mut c_void, *mut c_void, isize) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, v);
    }

    unsafe fn msg_send_usize(obj: *mut c_void, s: *mut c_void, v: usize) {
        let f: extern "C" fn(*mut c_void, *mut c_void, usize) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, v);
    }

    unsafe fn msg_send_ptr(obj: *mut c_void, s: *mut c_void, v: *mut c_void) {
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, v);
    }

    pub fn init_app_env() {
        // Hide Dock icon on macOS (run cleanly as a Menu Bar accessory app like native Mac pets)
        unsafe {
            let cls = objc_getClass(c"NSApplication".as_ptr());
            if !cls.is_null() {
                let app = msg_send_0(cls, sel(c"sharedApplication"));
                if !app.is_null() {
                    // NSApplicationActivationPolicyAccessory = 1
                    msg_send_isize(app, sel(c"setActivationPolicy:"), 1);
                }
            }
        }
    }

    pub fn acquire_single_instance() -> bool {
        // Simple flock-style PID lock in /tmp so double-clicking doesn't spawn duplicates
        let lock_path = "/tmp/cat_cursor_pet_macos.lock";
        if let Ok(file) = OpenOptions::new().create(true).write(true).open(lock_path) {
            use std::os::unix::io::AsRawFd;
            extern "C" {
                fn flock(fd: i32, operation: i32) -> i32;
            }
            const LOCK_EX: i32 = 2;
            const LOCK_NB: i32 = 4;
            let ok = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 };
            if ok {
                // Keep fd open for process lifetime so OS auto-releases lock on exit/crash
                std::mem::forget(file);
            }
            return ok;
        }
        true
    }

    pub fn get_monitors_sorted() -> Vec<MonitorRect> {
        let mut ids = [0u32; 16];
        let mut count: u32 = 0;
        let main_id = unsafe { CGMainDisplayID() };
        let mut list = Vec::new();
        unsafe {
            if CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) == 0 {
                for &id in &ids[..(count as usize).min(16)] {
                    let r = CGDisplayBounds(id);
                    let rect = RectPx {
                        x: r.origin.x.round() as i32,
                        y: r.origin.y.round() as i32,
                        w: r.size.width.round() as i32,
                        h: r.size.height.round() as i32,
                    };
                    list.push(MonitorRect {
                        is_primary: id == main_id,
                        bounds: rect,
                        work: rect,
                        scale: 1.0, // macOS CoreGraphics + tao Logical coords are already 1:1 in points!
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
            let r = RectPx { x: 0, y: 0, w: 1512, h: 982 }; // MacBook Pro 14" M4 default points
            list.push(MonitorRect { is_primary: true, bounds: r, work: r, scale: 1.0 });
        }
        list
    }

    pub fn set_window_rect(win: &Window, r: RectPx) -> RectPx {
        win.set_outer_position(LogicalPosition::new(r.x as f64, r.y as f64));
        win.set_inner_size(LogicalSize::new(r.w as f64, r.h as f64));
        r
    }

    pub fn position_quick_panel(panel_win: &Window, height: f64) {
        // On macOS, Menu Bar is at the TOP-RIGHT, so anchor QuickPanel neatly below the Menu Bar!
        let pm = get_monitors_sorted()[0].clone();
        let w = 356.0;
        let h = height;
        let x = (pm.work.x as f64 + pm.work.w as f64 - w - 12.0).max(pm.work.x as f64 + 8.0);
        let y = pm.work.y as f64 + 34.0;
        panel_win.set_outer_position(LogicalPosition::new(x, y));
        panel_win.set_inner_size(LogicalSize::new(w, h));
    }

    pub fn apply_overlay_styles(win: &Window) {
        unsafe {
            let ns_win = win.ns_window() as *mut c_void;
            if ns_win.is_null() {
                return;
            }
            // kCGScreenSaverWindowLevel (1000) sits above regular windows, Dock, and Finder drag preview!
            msg_send_isize(ns_win, sel(c"setLevel:"), 1000);
            msg_send_bool(ns_win, sel(c"setIgnoresMouseEvents:"), 1);
            msg_send_bool(ns_win, sel(c"setOpaque:"), 0);
            msg_send_bool(ns_win, sel(c"setHasShadow:"), 0);
            let ns_color_cls = objc_getClass(c"NSColor".as_ptr());
            if !ns_color_cls.is_null() {
                let clear = msg_send_0(ns_color_cls, sel(c"clearColor"));
                if !clear.is_null() {
                    msg_send_ptr(ns_win, sel(c"setBackgroundColor:"), clear);
                }
            }
            // CanJoinAllSpaces (1<<0) | Stationary (1<<4) | IgnoresCycle (1<<6) | FullScreenAuxiliary (1<<8)
            let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);
            msg_send_usize(ns_win, sel(c"setCollectionBehavior:"), behavior);
        }
    }

    pub fn configure_panel_styles(panel_win: &Window) {
        unsafe {
            let ns_win = panel_win.ns_window() as *mut c_void;
            if ns_win.is_null() {
                return;
            }
            // Keep QuickPanel 1 level above the pet overlay when open
            msg_send_isize(ns_win, sel(c"setLevel:"), 1001);
            msg_send_bool(ns_win, sel(c"setOpaque:"), 0);
            let behavior: usize = (1 << 0) | (1 << 8); // CanJoinAllSpaces | FullScreenAuxiliary
            msg_send_usize(ns_win, sel(c"setCollectionBehavior:"), behavior);
        }
    }

    pub fn ensure_overlay_highest(overlay_win: &Window, panel_win: &Window) {
        unsafe {
            let ns_win = overlay_win.ns_window() as *mut c_void;
            if !ns_win.is_null() {
                let _ = msg_send_0(ns_win, sel(c"orderFrontRegardless"));
            }
            if panel_win.is_visible() {
                let pn = panel_win.ns_window() as *mut c_void;
                if !pn.is_null() {
                    let _ = msg_send_0(pn, sel(c"orderFrontRegardless"));
                }
            }
        }
    }

    pub fn get_cursor_pos() -> Option<(i32, i32)> {
        unsafe {
            let ev = CGEventCreate(std::ptr::null());
            if ev.is_null() {
                return None;
            }
            let pt = CGEventGetLocation(ev);
            CFRelease(ev);
            Some((pt.x.round() as i32, pt.y.round() as i32))
        }
    }
}

pub use imp::{
    acquire_single_instance, apply_overlay_styles, configure_panel_styles, ensure_overlay_highest,
    get_cursor_pos, get_monitors_sorted, init_app_env, position_quick_panel, set_window_rect,
};
#[cfg(target_os = "windows")]
pub use imp::{ignore_dpi_rescale, watch_display_changes};
