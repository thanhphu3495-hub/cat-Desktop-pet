//! Platform abstraction layer for Windows 10/11 (Win32) & macOS Apple Silicon M4 (AppKit + CoreGraphics).

use serde_json::{json, Value};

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

#[cfg(target_os = "linux")]
pub const BASE_URL: &str = "pet://localhost";

impl RectPx {
    #[allow(dead_code)] // used by macOS display hopping
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

pub fn compute_target_bounds(monitor_index: usize) -> RectPx {
    let mons = get_monitors_sorted();
    if monitor_index > 0 && monitor_index <= mons.len() {
        // Full monitor (taskbar INCLUDED) so the cat can stroll down onto the taskbar.
        // Windows keeps a 1px inset so the OS never treats our topmost overlay as a "fullscreen app".
        #[cfg(target_os = "windows")]
        {
            let b = mons[monitor_index - 1].bounds;
            return RectPx {
                x: b.x + 1,
                y: b.y + 1,
                w: (b.w - 2).max(320),
                h: (b.h - 2).max(240),
            };
        }
        #[cfg(target_os = "macos")]
        {
            let wa = mons[monitor_index - 1].work;
            return RectPx {
                x: wa.x,
                y: wa.y,
                w: wa.w.max(320),
                h: wa.h.max(240),
            };
        }
        #[cfg(target_os = "linux")]
        {
            return mons[monitor_index - 1].bounds;
        }
    }
    // macOS: an NSWindow can NOT span several displays ("Displays have separate Spaces" is ON by
    // default) — AppKit clamps it onto one screen, which squeezed the pet into a corner.
    // So "All monitors" on macOS = the display currently under the cursor (main.rs hops it along).
    #[cfg(target_os = "macos")]
    {
        let (cx, cy) = get_cursor_pos().unwrap_or((mons[0].bounds.x, mons[0].bounds.y));
        let m = mons
            .iter()
            .find(|m| m.bounds.contains(cx, cy))
            .unwrap_or(&mons[0]);
        let wa = m.work;
        return RectPx { x: wa.x, y: wa.y, w: wa.w.max(320), h: wa.h.max(240) };
    }
    // Linux/Wayland: a layer surface lives on ONE output, so "All monitors" hops like macOS.
    // Linux/X11: one override window can span the whole virtual screen, like Windows.
    #[cfg(target_os = "linux")]
    {
        if imp::uses_layer_shell() {
            if let Some(r) = imp::pinned_monitor(&mons) {
                return r;
            }
            let (cx, cy) = get_cursor_pos().unwrap_or((mons[0].bounds.x, mons[0].bounds.y));
            let m = mons.iter().find(|m| m.bounds.contains(cx, cy)).unwrap_or(&mons[0]);
            return m.bounds;
        }
        let min_x = mons.iter().map(|m| m.bounds.x).min().unwrap_or(0);
        let min_y = mons.iter().map(|m| m.bounds.y).min().unwrap_or(0);
        let max_r = mons.iter().map(|m| m.bounds.x + m.bounds.w).max().unwrap_or(1920);
        let max_b = mons.iter().map(|m| m.bounds.y + m.bounds.h).max().unwrap_or(1080);
        return RectPx { x: min_x, y: min_y, w: max_r - min_x, h: max_b - min_y };
    }
    #[cfg(target_os = "windows")]
    {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_r = i32::MIN;
        let mut max_b = i32::MIN;
        for m in &mons {
            // Full monitor rect (taskbar included) — the cat may walk onto the taskbar.
            min_x = min_x.min(m.bounds.x);
            min_y = min_y.min(m.bounds.y);
            max_r = max_r.max(m.bounds.x + m.bounds.w);
            max_b = max_b.max(m.bounds.y + m.bounds.h);
        }
        RectPx {
            x: min_x + 1,
            y: min_y + 1,
            w: (max_r - min_x - 2).max(320),
            h: (max_b - min_y - 2).max(240),
        }
    }
}

pub fn monitor_list_json() -> Value {
    let mons = get_monitors_sorted();
    let mut arr = vec![json!({ "index": 0, "label": "All monitors (side by side)" })];
    for (i, m) in mons.iter().enumerate() {
        let tag = if m.is_primary { " (Primary)" } else { "" };
        arr.push(json!({
            "index": i + 1,
            "label": format!("Monitor {}{} — {}×{}", i + 1, tag, m.bounds.w, m.bounds.h),
        }));
    }
    Value::Array(arr)
}

// ========================================================================= WINDOWS IMPLEMENTATION
#[cfg(target_os = "windows")]
mod imp {
    use super::{MonitorRect, RectPx};
    use tao::dpi::PhysicalPosition;
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use windows_sys::Win32::Foundation::{BOOL, HANDLE, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SetWindowLongPtrW,
        SetWindowPos, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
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

    pub fn acquire_single_instance(allow_multi: bool) -> bool {
        if allow_multi {
            return true;
        }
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

    /// Place the overlay with raw Win32. tao's set_inner_size() was silently ignored for this hidden,
    /// undecorated, non-resizable window (it stayed ~804×627 at the top-left => "cat stuck in a corner").
    pub fn set_window_rect(win: &Window, r: RectPx) {
        let hwnd = win.hwnd() as HWND;
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                r.x,
                r.y,
                r.w.max(1),
                r.h.max(1),
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            );
        }
    }

    /// Read back where Windows ACTUALLY placed the overlay (physical px — same space as WH_MOUSE_LL).
    pub fn get_window_rect(win: &Window) -> RectPx {
        let hwnd = win.hwnd() as HWND;
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe {
            if GetWindowRect(hwnd, &mut rc) == 0 {
                let pos = win.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
                let size = win.inner_size();
                return RectPx { x: pos.x, y: pos.y, w: size.width as i32, h: size.height as i32 };
            }
        }
        RectPx { x: rc.left, y: rc.top, w: rc.right - rc.left, h: rc.bottom - rc.top }
    }

    /// Windows already keeps the overlay above SysDragImage via ensure_overlay_highest().
    pub fn set_overlay_drag_level(_win: &Window, _dragging: bool) {}

    pub fn position_quick_panel(panel_win: &Window) {
        let pm = get_monitors_sorted()[0].clone();
        let w = (356.0 * pm.scale).round() as i32;
        // Tall enough for every section, but clamped to the screen (content scrolls if still too short).
        let h = ((800.0 * pm.scale).round() as i32).min(pm.work.h - 24).max(320);
        let x = (pm.work.x + pm.work.w - w - 12).max(pm.work.x + 8);
        let y = (pm.work.y + pm.work.h - h - 12).max(pm.work.y + 8);
        // Raw Win32 placement — tao's set_inner_size is unreliable on these hidden undecorated windows.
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

    pub fn acquire_single_instance(allow_multi: bool) -> bool {
        if allow_multi {
            return true;
        }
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

    pub fn set_window_rect(win: &Window, r: RectPx) {
        win.set_outer_position(LogicalPosition::new(r.x as f64, r.y as f64));
        win.set_inner_size(LogicalSize::new(r.w as f64, r.h as f64));
    }

    /// Read back the REAL overlay frame in logical points (same space as CGEventGetLocation).
    /// AppKit may clamp/move frames (menu bar, display edges), so never trust the requested rect.
    pub fn get_window_rect(win: &Window) -> RectPx {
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

    // Resting level 21 = above Dock (20) but BELOW the menu bar (24/25), so the Menu Bar cat icon
    // is ALWAYS clickable (escape hatch). During a left-drag we jump to 1000 (kCGScreenSaverWindowLevel)
    // to stay above Finder's drag preview, then drop back on mouse-up.
    const OVERLAY_LEVEL_REST: isize = 21;
    const OVERLAY_LEVEL_DRAG: isize = 1000;

    pub fn set_overlay_drag_level(win: &Window, dragging: bool) {
        unsafe {
            let ns_win = win.ns_window() as *mut c_void;
            if ns_win.is_null() {
                return;
            }
            let lvl = if dragging { OVERLAY_LEVEL_DRAG } else { OVERLAY_LEVEL_REST };
            msg_send_isize(ns_win, sel(c"setLevel:"), lvl);
        }
    }

    pub fn position_quick_panel(panel_win: &Window) {
        // On macOS, Menu Bar is at the TOP-RIGHT, so anchor QuickPanel neatly below the Menu Bar!
        let pm = get_monitors_sorted()[0].clone();
        let w = 356.0;
        let h = (800.0_f64).min(pm.work.h as f64 - 34.0 - 16.0).max(320.0);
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
            msg_send_isize(ns_win, sel(c"setLevel:"), OVERLAY_LEVEL_REST);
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

#[cfg(target_os = "linux")]
#[path = "platform_linux.rs"]
mod imp;

#[cfg(target_os = "linux")]
pub use imp::{popup_menu_open, remember_overlay_rect, uses_layer_shell, set_follow_cursor_display, set_yarn_input_shape, CursorSource};

pub use imp::{
    acquire_single_instance, apply_overlay_styles, configure_panel_styles, ensure_overlay_highest,
    get_cursor_pos, get_monitors_sorted, get_window_rect, init_app_env, position_quick_panel,
    set_overlay_drag_level, set_window_rect,
};
