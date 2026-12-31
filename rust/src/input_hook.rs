//! Cross-platform zero-lag global mouse/keyboard hook:
//! - Windows: WH_MOUSE_LL + WH_KEYBOARD_LL + 60Hz GetCursorPos poller.
//! - macOS (Apple Silicon M1-M4 / Intel): CoreGraphics CGEventTapCreate + 60Hz CGEventGetLocation poller
//!   + yarn-ball click swallowing + automatic Accessibility prompt.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::OnceLock;
use tao::event_loop::EventLoopProxy;

#[derive(Debug, Clone)]
pub enum HookEvent {
    MouseMove(i32, i32),
    MouseDown { btn: u8, x: i32, y: i32, flag: u8 },
    MouseUp { btn: u8, x: i32, y: i32 },
    Wheel(i32, i32),
    Volume(u8),
    Hotkey(u8),
}

static HOTKEYS_ENABLED: AtomicBool = AtomicBool::new(true);
static REQUIRE_ALT: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(true);

// One circle per yarn ball (desktop px): every cat in the overlay has its own ball.
static YARN_BALLS: std::sync::Mutex<Vec<(i32, i32, i32)>> = std::sync::Mutex::new(Vec::new());
static GRABBING_YARN: AtomicBool = AtomicBool::new(false);
static SWALLOW_RIGHT_UP: AtomicBool = AtomicBool::new(false);

static EVENT_SENDER: OnceLock<Box<dyn Fn(HookEvent) + Send + Sync>> = OnceLock::new();

pub fn set_hotkey_config(enabled: bool, require_alt: bool) {
    HOTKEYS_ENABLED.store(enabled, Ordering::Relaxed);
    REQUIRE_ALT.store(require_alt, Ordering::Relaxed);
}

pub fn set_yarn_hitboxes(balls: &[(i32, i32, i32)]) {
    let balls: Vec<_> = balls.iter().copied().filter(|b| b.2 > 0).collect();
    let none = balls.is_empty();
    *YARN_BALLS.lock().unwrap() = balls;
    if none {
        GRABBING_YARN.store(false, Ordering::Relaxed);
        SWALLOW_RIGHT_UP.store(false, Ordering::Relaxed);
    }
}

pub fn stop() {
    RUNNING.store(false, Ordering::Relaxed);
    #[cfg(target_os = "linux")]
    crate::kwin_cursor::shutdown();
}

#[inline]
fn is_on_yarn(x: i32, y: i32) -> bool {
    YARN_BALLS.lock().unwrap().iter().any(|&(bx, by, r)| {
        let (dx, dy, rr) = ((x - bx) as i64, (y - by) as i64, r as i64);
        dx * dx + dy * dy <= rr * rr
    })
}

#[inline]
fn emit(ev: HookEvent) {
    if let Some(f) = EVENT_SENDER.get() {
        f(ev);
    }
}

pub fn start<T: 'static + Send>(proxy: EventLoopProxy<T>, map_event: fn(HookEvent) -> T) {
    let _ = EVENT_SENDER.set(Box::new(move |ev| {
        let _ = proxy.send_event(map_event(ev));
    }));
    imp::start_threads();
}

// ========================================================================= WINDOWS HOOKS
#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
        VK_VOLUME_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
        WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
        WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WM_SYSKEYDOWN,
    };

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let msg = wparam as u32;
            if msg == WM_MOUSEMOVE {
                return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
            }

            let info = &*(lparam as *const MSLLHOOKSTRUCT);
            let x = info.pt.x;
            let y = info.pt.y;

            match msg {
                WM_LBUTTONDOWN => {
                    if is_on_yarn(x, y) {
                        GRABBING_YARN.store(true, Ordering::Relaxed);
                        emit(HookEvent::MouseDown { btn: 0, x, y, flag: 2 });
                        return 1;
                    }
                    let alt = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                    emit(HookEvent::MouseDown {
                        btn: 0,
                        x,
                        y,
                        flag: if alt { 1 } else { 0 },
                    });
                }
                WM_LBUTTONUP => {
                    emit(HookEvent::MouseUp { btn: 0, x, y });
                    if GRABBING_YARN.swap(false, Ordering::Relaxed) {
                        return 1;
                    }
                }
                WM_RBUTTONDOWN => {
                    if is_on_yarn(x, y) {
                        SWALLOW_RIGHT_UP.store(true, Ordering::Relaxed);
                        emit(HookEvent::MouseDown { btn: 1, x, y, flag: 2 });
                        return 1;
                    }
                    emit(HookEvent::MouseDown { btn: 1, x, y, flag: 0 });
                }
                WM_RBUTTONUP => {
                    emit(HookEvent::MouseUp { btn: 1, x, y });
                    if SWALLOW_RIGHT_UP.swap(false, Ordering::Relaxed) {
                        return 1;
                    }
                }
                WM_MBUTTONDOWN => emit(HookEvent::MouseDown { btn: 2, x, y, flag: 0 }),
                WM_MBUTTONUP => emit(HookEvent::MouseUp { btn: 2, x, y }),
                WM_MOUSEWHEEL => {
                    let delta = ((info.mouseData >> 16) & 0xFFFF) as i16 as i32;
                    emit(HookEvent::Wheel(0, -delta));
                }
                WM_MOUSEHWHEEL => {
                    let delta = ((info.mouseData >> 16) & 0xFFFF) as i16 as i32;
                    emit(HookEvent::Wheel(delta, 0));
                }
                _ => {}
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
            let info = &*(lparam as *const KBDLLHOOKSTRUCT);
            let vk = info.vkCode;

            if vk == VK_VOLUME_UP as u32 {
                emit(HookEvent::Volume(1));
            } else if vk == VK_VOLUME_DOWN as u32 || vk == VK_VOLUME_MUTE as u32 {
                emit(HookEvent::Volume(0));
            } else if vk == 0x51
                && (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0
                && (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0
                && (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0
            {
                // Ctrl+Alt+Shift+Q = emergency quit (always on, even if hotkeys are disabled)
                emit(HookEvent::Hotkey(0));
            } else if HOTKEYS_ENABLED.load(Ordering::Relaxed) {
                let digit: u8 = match vk {
                    0x31..=0x39 => (vk - 0x30) as u8,
                    0x61..=0x69 => (vk - 0x60) as u8,
                    _ => 0,
                };
                if digit > 0 {
                    let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                    let alt = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                    let shift = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                    let req_alt = REQUIRE_ALT.load(Ordering::Relaxed);
                    if ctrl && !shift && if req_alt { alt } else { !alt } {
                        emit(HookEvent::Hotkey(digit));
                    }
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    pub fn start_threads() {
        thread::spawn(|| {
            let mut last_x = i32::MIN;
            let mut last_y = i32::MIN;
            while RUNNING.load(Ordering::Relaxed) {
                let mut pt = POINT { x: 0, y: 0 };
                let ok = unsafe { GetCursorPos(&mut pt) != 0 };
                if ok && (pt.x != last_x || pt.y != last_y) {
                    last_x = pt.x;
                    last_y = pt.y;
                    emit(HookEvent::MouseMove(pt.x, pt.y));
                }
                thread::sleep(Duration::from_millis(16));
            }
        });

        thread::spawn(|| unsafe {
            let hmod = GetModuleHandleW(std::ptr::null());
            let h_mouse: HHOOK = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
            let h_kb: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0);

            let mut msg: MSG = std::mem::zeroed();
            while RUNNING.load(Ordering::Relaxed)
                && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0
            {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if !h_mouse.is_null() {
                UnhookWindowsHookEx(h_mouse);
            }
            if !h_kb.is_null() {
                UnhookWindowsHookEx(h_kb);
            }
        });
    }
}

// ========================================================================= MACOS COREEVENTTAP HOOKS (Apple Silicon M4 & Intel)
#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::AtomicPtr;
    use std::thread;
    use std::time::Duration;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    type CGEventTapCallBack = unsafe extern "C" fn(
        proxy: *mut c_void,
        ev_type: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void;

    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;

    const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_SCROLL_WHEEL: u32 = 22;
    const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
    const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFFFFFE;

    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
    const K_CG_SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS1: u32 = 96;
    const K_CG_SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS2: u32 = 97;

    const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 1 << 17;
    const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 1 << 18;
    const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 1 << 19;

    static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: CGEventTapCallBack,
            user_info: *mut c_void,
        ) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGEventGetFlags(event: *const c_void) -> u64;
        fn CGEventGetIntegerValueField(event: *const c_void, field: u32) -> i64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        static kCFBooleanTrue: *const c_void;
        fn CFMachPortCreateRunLoopSource(
            allocator: *const c_void,
            port: *mut c_void,
            order: isize,
        ) -> *mut c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopRun();
        fn CFRelease(cf: *const c_void);
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        static kAXTrustedCheckOptionPrompt: *const c_void;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    }

    fn request_accessibility_permission() -> bool {
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let vals = [kCFBooleanTrue];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                std::ptr::null(),
                std::ptr::null(),
            );
            let trusted = AXIsProcessTrustedWithOptions(dict);
            if !dict.is_null() {
                CFRelease(dict);
            }
            trusted
        }
    }

    unsafe extern "C" fn tap_callback(
        _proxy: *mut c_void,
        ev_type: u32,
        event: *mut c_void,
        _user_info: *mut c_void,
    ) -> *mut c_void {
        if ev_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT {
            let port = TAP_PORT.load(Ordering::Relaxed);
            if !port.is_null() {
                CGEventTapEnable(port, true);
            }
            return event;
        }

        let pt = CGEventGetLocation(event);
        let x = pt.x.round() as i32;
        let y = pt.y.round() as i32;

        match ev_type {
            K_CG_EVENT_LEFT_MOUSE_DOWN => {
                if is_on_yarn(x, y) {
                    GRABBING_YARN.store(true, Ordering::Relaxed);
                    emit(HookEvent::MouseDown { btn: 0, x, y, flag: 2 });
                    return std::ptr::null_mut(); // Swallow click cleanly on macOS!
                }
                let alt = (CGEventGetFlags(event) & K_CG_EVENT_FLAG_MASK_ALTERNATE) != 0;
                emit(HookEvent::MouseDown {
                    btn: 0,
                    x,
                    y,
                    flag: if alt { 1 } else { 0 },
                });
            }
            K_CG_EVENT_LEFT_MOUSE_UP => {
                emit(HookEvent::MouseUp { btn: 0, x, y });
                if GRABBING_YARN.swap(false, Ordering::Relaxed) {
                    return std::ptr::null_mut();
                }
            }
            K_CG_EVENT_RIGHT_MOUSE_DOWN => {
                if is_on_yarn(x, y) {
                    SWALLOW_RIGHT_UP.store(true, Ordering::Relaxed);
                    emit(HookEvent::MouseDown { btn: 1, x, y, flag: 2 });
                    return std::ptr::null_mut();
                }
                emit(HookEvent::MouseDown { btn: 1, x, y, flag: 0 });
            }
            K_CG_EVENT_RIGHT_MOUSE_UP => {
                emit(HookEvent::MouseUp { btn: 1, x, y });
                if SWALLOW_RIGHT_UP.swap(false, Ordering::Relaxed) {
                    return std::ptr::null_mut();
                }
            }
            K_CG_EVENT_OTHER_MOUSE_DOWN => emit(HookEvent::MouseDown { btn: 2, x, y, flag: 0 }),
            K_CG_EVENT_OTHER_MOUSE_UP => emit(HookEvent::MouseUp { btn: 2, x, y }),
            K_CG_EVENT_SCROLL_WHEEL => {
                let dy = CGEventGetIntegerValueField(event, K_CG_SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS1) as i32;
                let dx = CGEventGetIntegerValueField(event, K_CG_SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS2) as i32;
                if dx != 0 || dy != 0 {
                    // Scale trackpad point deltas so the cat rolls smoothly
                    emit(HookEvent::Wheel(dx * 3, -dy * 3));
                }
            }
            K_CG_EVENT_KEY_DOWN => {
                let kc = CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) as u16;
                let fl = CGEventGetFlags(event);
                let all_mods = K_CG_EVENT_FLAG_MASK_CONTROL | K_CG_EVENT_FLAG_MASK_ALTERNATE | K_CG_EVENT_FLAG_MASK_SHIFT;
                if kc == 12 && (fl & all_mods) == all_mods {
                    // Ctrl+Option+Shift+Q = emergency quit (always on, even if hotkeys are disabled)
                    emit(HookEvent::Hotkey(0));
                    return event;
                }
                if HOTKEYS_ENABLED.load(Ordering::Relaxed) {
                    let kc = CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) as u16;
                    // Standard macOS ANSI keycodes for 1..9 and NumPad 1..9
                    let digit: u8 = match kc {
                        18 | 83 => 1,
                        19 | 84 => 2,
                        20 | 85 => 3,
                        21 | 86 => 4,
                        23 | 87 => 5,
                        22 | 88 => 6,
                        26 | 89 => 7,
                        28 | 91 => 8,
                        25 | 92 => 9,
                        _ => 0,
                    };
                    if digit > 0 {
                        let flags = CGEventGetFlags(event);
                        let ctrl = (flags & K_CG_EVENT_FLAG_MASK_CONTROL) != 0;
                        let alt = (flags & K_CG_EVENT_FLAG_MASK_ALTERNATE) != 0;
                        let shift = (flags & K_CG_EVENT_FLAG_MASK_SHIFT) != 0;
                        let req_alt = REQUIRE_ALT.load(Ordering::Relaxed);
                        if ctrl && !shift && if req_alt { alt } else { !alt } {
                            emit(HookEvent::Hotkey(digit));
                        }
                    }
                }
            }
            _ => {}
        }
        event
    }

    pub fn start_threads() {
        // 1. 60Hz global cursor poller (works immediately even before Accessibility is toggled!)
        thread::spawn(|| {
            let mut last_x = i32::MIN;
            let mut last_y = i32::MIN;
            while RUNNING.load(Ordering::Relaxed) {
                unsafe {
                    let ev = CGEventCreate(std::ptr::null());
                    if !ev.is_null() {
                        let pt = CGEventGetLocation(ev);
                        CFRelease(ev);
                        let x = pt.x.round() as i32;
                        let y = pt.y.round() as i32;
                        if x != last_x || y != last_y {
                            last_x = x;
                            last_y = y;
                            emit(HookEvent::MouseMove(x, y));
                        }
                    }
                }
                thread::sleep(Duration::from_millis(16));
            }
        });

        // 2. Global CGEventTap for clicks, yarn click blocking, trackpad scroll & Ctrl+1..9
        thread::spawn(|| {
            let _ = request_accessibility_permission();
            let mask: u64 = (1 << K_CG_EVENT_LEFT_MOUSE_DOWN)
                | (1 << K_CG_EVENT_LEFT_MOUSE_UP)
                | (1 << K_CG_EVENT_RIGHT_MOUSE_DOWN)
                | (1 << K_CG_EVENT_RIGHT_MOUSE_UP)
                | (1 << K_CG_EVENT_OTHER_MOUSE_DOWN)
                | (1 << K_CG_EVENT_OTHER_MOUSE_UP)
                | (1 << K_CG_EVENT_SCROLL_WHEEL)
                | (1 << K_CG_EVENT_KEY_DOWN);

            // Retry quietly every 2s until the user ticks Accessibility permission in macOS Settings
            while RUNNING.load(Ordering::Relaxed) {
                unsafe {
                    let tap = CGEventTapCreate(
                        K_CG_SESSION_EVENT_TAP,
                        K_CG_HEAD_INSERT_EVENT_TAP,
                        K_CG_EVENT_TAP_OPTION_DEFAULT,
                        mask,
                        tap_callback,
                        std::ptr::null_mut(),
                    );
                    if !tap.is_null() {
                        TAP_PORT.store(tap, Ordering::Relaxed);
                        let src = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
                        let rl = CFRunLoopGetCurrent();
                        CFRunLoopAddSource(rl, src, kCFRunLoopCommonModes);
                        CGEventTapEnable(tap, true);
                        CFRunLoopRun();
                        break;
                    }
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
    }
}

// ========================================================================= LINUX (X11 + Wayland)
/// Ask the running instance to fire hotkey `digit` (0 = quit). Used by `CatCursorPet --action N`,
/// since Wayland never gives apps global hotkeys: bind it in the compositor instead.
#[cfg(target_os = "linux")]
pub fn send_action(digit: u8) -> bool {
    use std::io::Write;
    std::os::unix::net::UnixStream::connect(imp::action_socket_path())
        .and_then(|mut s| s.write_all(format!("{}\n", digit).as_bytes()))
        .is_ok()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use crate::platform::CursorSource;
    use std::io::BufRead;
    use std::thread;
    use std::time::Duration;

    pub fn last_pos() -> (i32, i32) {
        (LAST_X.load(Ordering::Relaxed), LAST_Y.load(Ordering::Relaxed))
    }

    pub fn action_socket_path() -> String {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
        format!("{}/cat_cursor_pet.sock", dir)
    }

    const BUTTONS: [(u32, u8); 3] = [(1 << 8, 0), (1 << 10, 1), (1 << 9, 2)]; // X11 Button1/3/2 masks

    // Last global cursor position from the poller (evdev button events carry no position).
    static LAST_X: AtomicI32 = AtomicI32::new(0);
    static LAST_Y: AtomicI32 = AtomicI32::new(0);

    pub fn start_threads() {
        // Volume changes (keys, bar widget, apps) come from the sound server, not the keyboard.
        thread::spawn(super::volume::run);

        // 1. 60Hz global cursor poller (+ X11 button edges, so drag-stretch & clicks work on X11).
        thread::spawn(|| {
            let mut src = CursorSource::new();
            if src.is_none() {
                eprintln!("CatCursorPet: no global cursor source (needs Hyprland, KDE Plasma or X11); the cat will roam on its own");
                return;
            }
            // Wayland exposes no global mouse buttons: read them from the mouse devices instead.
            if matches!(src, CursorSource::Hyprland(_) | CursorSource::KWin(_)) {
                thread::spawn(super::evdev::run);
            }
            let (mut last_x, mut last_y, mut last_mask) = (i32::MIN, i32::MIN, 0u32);
            let mut yarn_press = 0u32; // buttons pressed on the yarn: the page gets those directly
            while RUNNING.load(Ordering::Relaxed) {
                if let Some((x, y, mask)) = src.query() {
                    if x != last_x || y != last_y {
                        last_x = x;
                        last_y = y;
                        LAST_X.store(x, Ordering::Relaxed);
                        LAST_Y.store(y, Ordering::Relaxed);
                        emit(HookEvent::MouseMove(x, y));
                    }
                    for (bit, btn) in BUTTONS {
                        let (was, is) = (last_mask & bit != 0, mask & bit != 0);
                        if !was && is {
                            if is_on_yarn(x, y) {
                                yarn_press |= bit;
                            } else {
                                emit(HookEvent::MouseDown { btn, x, y, flag: 0 });
                            }
                        } else if was && !is {
                            if yarn_press & bit != 0 {
                                yarn_press &= !bit;
                            } else {
                                emit(HookEvent::MouseUp { btn, x, y });
                            }
                        }
                    }
                    last_mask = mask;
                }
                thread::sleep(Duration::from_millis(16));
            }
        });

        // 2. Action socket: `CatCursorPet --action N` (bind it to keys in Hyprland / your WM).
        if std::env::args().any(|a| a == "--multi") {
            return; // extra cats are driven from the main instance's panel
        }
        thread::spawn(|| {
            let path = action_socket_path();
            let _ = std::fs::remove_file(&path); // we hold the single-instance lock, so it is stale
            let listener = match std::os::unix::net::UnixListener::bind(&path) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("CatCursorPet: action socket {} unavailable: {}", path, e);
                    return;
                }
            };
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if std::io::BufReader::new(stream).read_line(&mut line).is_ok() {
                    if let Ok(d) = line.trim().parse::<u8>() {
                        if d <= 9 && (d == 0 || HOTKEYS_ENABLED.load(Ordering::Relaxed)) {
                            emit(HookEvent::Hotkey(d));
                        }
                    }
                }
            }
        });
    }
}

/// Wayland mouse buttons + wheel, read straight from /dev/input/event* (mice only: devices that report
/// BTN_LEFT). Needs read access to those nodes, e.g. a udev `uaccess` rule for ID_INPUT_MOUSE devices.
#[cfg(target_os = "linux")]
mod evdev {
    use super::*;
    use std::collections::HashSet;
    use std::io::Read;
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;

    const EV_KEY: u16 = 0x01;
    const EV_REL: u16 = 0x02;
    const BTN_LEFT: u16 = 0x110;
    const BTN_RIGHT: u16 = 0x111;
    const BTN_MIDDLE: u16 = 0x112;
    const REL_HWHEEL: u16 = 0x06;
    const REL_WHEEL: u16 = 0x08;
    const EVENT_SIZE: usize = 24; // struct input_event on 64-bit: timeval(16) + type(2) + code(2) + value(4)

    static OPEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    static YARN_PRESS: AtomicI32 = AtomicI32::new(0); // bit per button pressed on the yarn (the page gets those)

    /// sysfs capability bitmaps are space-separated hex words, most significant first.
    fn has_bit(bitmap: &str, bit: usize) -> bool {
        let words: Vec<&str> = bitmap.split_whitespace().rev().collect();
        let (w, b) = (bit / 64, bit % 64);
        words.get(w).and_then(|x| u64::from_str_radix(x, 16).ok()).map(|v| v >> b & 1 == 1).unwrap_or(false)
    }

    fn mice() -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir("/sys/class/input") {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with("event") {
                    continue;
                }
                let keys = std::fs::read_to_string(e.path().join("device/capabilities/key")).unwrap_or_default();
                if has_bit(&keys, BTN_LEFT as usize) {
                    out.push(format!("/dev/input/{}", name));
                }
            }
        }
        out
    }

    fn button(code: u16) -> Option<(u8, i32)> {
        match code {
            BTN_LEFT => Some((0, 1)),
            BTN_RIGHT => Some((1, 2)),
            BTN_MIDDLE => Some((2, 4)),
            _ => None,
        }
    }

    fn read_device(path: String) {
        let mut f = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(_) => {
                OPEN.lock().unwrap().as_mut().map(|s| s.remove(&path));
                return;
            }
        };
        let mut buf = [0u8; EVENT_SIZE * 32];
        while RUNNING.load(Ordering::Relaxed) {
            let n = match f.read(&mut buf) {
                Ok(n) if n > 0 => n,
                _ => break, // unplugged
            };
            for ev in buf[..n].chunks_exact(EVENT_SIZE) {
                let typ = u16::from_ne_bytes([ev[16], ev[17]]);
                let code = u16::from_ne_bytes([ev[18], ev[19]]);
                let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
                let (x, y) = super::imp::last_pos();
                match (typ, button(code)) {
                    (EV_KEY, Some((btn, bit))) if value == 1 => {
                        if is_on_yarn(x, y) {
                            YARN_PRESS.fetch_or(bit, Ordering::Relaxed);
                        } else {
                            emit(HookEvent::MouseDown { btn, x, y, flag: 0 });
                        }
                    }
                    (EV_KEY, Some((btn, bit))) if value == 0 => {
                        if YARN_PRESS.fetch_and(!bit, Ordering::Relaxed) & bit == 0 {
                            emit(HookEvent::MouseUp { btn, x, y });
                        }
                    }
                    // Same units/sign as the Windows hook: 120 per notch, + = towards the user.
                    (EV_REL, _) if code == REL_WHEEL => emit(HookEvent::Wheel(0, -value * 120)),
                    (EV_REL, _) if code == REL_HWHEEL => emit(HookEvent::Wheel(value * 120, 0)),
                    _ => {}
                }
            }
        }
        OPEN.lock().unwrap().as_mut().map(|s| s.remove(&path));
    }

    pub fn run() {
        *OPEN.lock().unwrap() = Some(HashSet::new());
        let mut warned = false;
        while RUNNING.load(Ordering::Relaxed) {
            let found = mice();
            let readable: Vec<String> = found.iter().filter(|p| std::fs::File::open(p).is_ok()).cloned().collect();
            if !found.is_empty() && readable.is_empty() && !warned {
                warned = true;
                eprintln!("CatCursorPet: cannot read mouse devices in /dev/input, so clicks/scroll are not seen on Wayland. \
                           See README (Linux) for the one-line udev rule.");
            }
            for p in readable {
                let mut open = OPEN.lock().unwrap();
                let set = open.as_mut().unwrap();
                if set.insert(p.clone()) {
                    thread::spawn(move || read_device(p));
                }
            }
            thread::sleep(Duration::from_secs(3)); // pick up hot-plugged mice
        }
    }
}

/// The cat reacts to volume changes like it does to the Windows volume keys: louder -> Volume(1),
/// quieter or muted -> Volume(0). Watches the default output through `pactl subscribe`, which works
/// with PipeWire (pipewire-pulse) and PulseAudio, so no keyboard device is read.
#[cfg(target_os = "linux")]
mod volume {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    /// (volume % of the first channel, muted) of the default output.
    fn state() -> Option<(u32, bool)> {
        let out = |args: &[&str]| Command::new("pactl").args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let vol = out(&["get-sink-volume", "@DEFAULT_SINK@"])?;
        let pct = vol.split('%').next()?.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
        let muted = out(&["get-sink-mute", "@DEFAULT_SINK@"])?.contains("yes");
        Some((pct, muted))
    }

    pub fn run() {
        let Some(mut last) = state() else {
            eprintln!("CatCursorPet: pactl not available, so the cat will not react to volume changes");
            return;
        };
        // The watcher must end with the app: otherwise every restart leaves a `pactl subscribe`
        // behind, and once PipeWire's client limit fills up no app can reach the sound server.
        let mut cmd = Command::new("pactl");
        cmd.arg("subscribe").stdout(Stdio::piped()).stderr(Stdio::null());
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = cmd.spawn();
        let Some(stdout) = child.ok().and_then(|mut c| c.stdout.take()) else {
            eprintln!("CatCursorPet: pactl subscribe failed, so the cat will not react to volume changes");
            return;
        };
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if !RUNNING.load(Ordering::Relaxed) {
                return;
            }
            if !(line.contains("'change' on sink") || line.contains("'change' on server")) {
                continue;
            }
            let Some(now) = state() else { continue };
            if now == last {
                continue;
            }
            let louder = !now.1 && (now.0 > last.0 || last.1);
            last = now;
            emit(HookEvent::Volume(louder as u8));
        }
        eprintln!("CatCursorPet: pactl subscribe ended; volume reactions stop");
    }
}
