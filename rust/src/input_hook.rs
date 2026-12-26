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

/// Most cats the app can show at once; each one owns a yarn hitbox slot.
pub const MAX_CATS: usize = 8;

struct YarnHitbox {
    x: AtomicI32,
    y: AtomicI32,
    r: AtomicI32,
}

static YARNS: [YarnHitbox; MAX_CATS] = [const {
    YarnHitbox {
        x: AtomicI32::new(0),
        y: AtomicI32::new(0),
        r: AtomicI32::new(0),
    }
}; MAX_CATS];
static GRABBING_YARN: AtomicBool = AtomicBool::new(false);
static SWALLOW_RIGHT_UP: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static LEFT_DOWN: AtomicBool = AtomicBool::new(false);

static EVENT_SENDER: OnceLock<Box<dyn Fn(HookEvent) + Send + Sync>> = OnceLock::new();

pub fn set_hotkey_config(enabled: bool, require_alt: bool) {
    HOTKEYS_ENABLED.store(enabled, Ordering::Relaxed);
    REQUIRE_ALT.store(require_alt, Ordering::Relaxed);
}

pub fn set_yarn_hitbox(slot: usize, x: i32, y: i32, r: i32) {
    let Some(yarn) = YARNS.get(slot) else { return };
    yarn.x.store(x, Ordering::Relaxed);
    yarn.y.store(y, Ordering::Relaxed);
    yarn.r.store(r, Ordering::Relaxed);
    if YARNS.iter().all(|h| h.r.load(Ordering::Relaxed) <= 0) {
        GRABBING_YARN.store(false, Ordering::Relaxed);
        SWALLOW_RIGHT_UP.store(false, Ordering::Relaxed);
    }
}

pub fn stop() {
    RUNNING.store(false, Ordering::Relaxed);
}

#[inline]
fn is_on_yarn(x: i32, y: i32) -> bool {
    YARNS.iter().any(|h| {
        let r = h.r.load(Ordering::Relaxed) as i64;
        let dx = (x - h.x.load(Ordering::Relaxed)) as i64;
        let dy = (y - h.y.load(Ordering::Relaxed)) as i64;
        r > 0 && dx * dx + dy * dy <= r * r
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
                    LEFT_DOWN.store(true, Ordering::Relaxed);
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
                    LEFT_DOWN.store(false, Ordering::Relaxed);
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
                // The cat runs at its own pace, so 30 Hz is enough unless something is being dragged
                let dragging = LEFT_DOWN.load(Ordering::Relaxed);
                thread::sleep(Duration::from_millis(if dragging { 16 } else { 32 }));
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
