#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod assets;
mod config;
mod input_hook;
#[cfg(target_os = "linux")]
mod kwin_cursor;
mod overlay;
mod platform;

use config::{COATS, MAX_EXTRA_CATS, MODES, Settings};
use input_hook::HookEvent;
use overlay::Overlay;
use platform::RectPx;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "windows")]
use tao::platform::windows::WindowBuilderExtWindows;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowBuilderExtUnix;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::http::{Response, StatusCode};
use wry::{WebContext, WebView, WebViewBuilder};

#[derive(Debug, Clone)]
enum UserEvent {
    Hook(HookEvent),
    PetIpc(String),
    PanelIpc(String),
    TrayClick,
    MenuAction(MenuId),
}

fn log_line(log_path: &PathBuf, msg: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(f, "{}", msg);
    }
}

fn load_tray_icon(coat: &str) -> Icon {
    let bytes = assets::get_tray_icon_png(coat);
    if let Some((rgba, w, h)) = assets::decode_png_rgba(bytes) {
        if let Ok(ic) = Icon::from_rgba(rgba, w, h) {
            return ic;
        }
    }
    Icon::from_rgba([234u8, 183, 60, 255].repeat(16 * 16), 16, 16).unwrap()
}

/// trigger_digit codes past the 1-9 hotkeys.
const EXTRA_ADD: u8 = 100;
const EXTRA_CLEAR: u8 = 101;

struct MenuIds {
    open_panel: MenuId,
    toss_yarn: MenuId,
    next_coat: MenuId,
    next_mode: MenuId,
    toggle_vis: MenuId,
    spawn_extra: MenuId,
    remove_extras: MenuId,
    quit: MenuId,
}

fn build_tray_menu(settings: &Settings) -> (Menu, MenuIds) {
    let status_text = if !settings.visible {
        "○  Cat is hidden"
    } else if settings.mode == "roam" {
        "●  Cat is roaming"
    } else if settings.mode == "sleep" {
        "●  Cat is sleeping Zzz"
    } else {
        "●  Cat is awake"
    };
    let mod_key = if settings.hotkey_modifier == "ctrl_alt" {
        "Ctrl+Alt+9"
    } else {
        "Ctrl+9"
    };
    let vis_label = if settings.visible {
        format!("Hide cat ({})", mod_key)
    } else {
        format!("Show cat ({})", mod_key)
    };

    let m_status = MenuItem::new(status_text, false, None);
    let m_panel = MenuItem::new("Open quick panel (1–9)", true, None);
    let m_yarn = MenuItem::new("Toss a new yarn ball", true, None);
    let m_coat = MenuItem::new("Change coat", true, None);
    let m_mode = MenuItem::new("Change mode (Follow / Roam / Sleep)", true, None);
    let m_vis = MenuItem::new(&vis_label, true, None);
    let m_extra = MenuItem::new("Add another cat (+1 Pet)", settings.extra_cats.len() < MAX_EXTRA_CATS, None);
    let m_remove = MenuItem::new("Remove extra cats", !settings.extra_cats.is_empty(), None);
    let m_quit = MenuItem::new("Quit Cat Cursor Pet", true, None);

    let ids = MenuIds {
        open_panel: m_panel.id().clone(),
        toss_yarn: m_yarn.id().clone(),
        next_coat: m_coat.id().clone(),
        next_mode: m_mode.id().clone(),
        toggle_vis: m_vis.id().clone(),
        spawn_extra: m_extra.id().clone(),
        remove_extras: m_remove.id().clone(),
        quit: m_quit.id().clone(),
    };

    let menu = Menu::new();
    let _ = menu.append(&m_status);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&m_panel);
    let _ = menu.append(&m_yarn);
    let _ = menu.append(&m_coat);
    let _ = menu.append(&m_mode);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&m_vis);
    let _ = menu.append(&m_extra);
    let _ = menu.append(&m_remove);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&m_quit);

    (menu, ids)
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn create_protocol_handler(
) -> impl Fn(wry::WebViewId<'_>, wry::http::Request<Vec<u8>>) -> Response<std::borrow::Cow<'static, [u8]>>
{
    |_id, req| {
        let path = req.uri().path();
        // VRM pet models live next to the exe: <data dir>/vrm/*.vrm (user-provided, never embedded).
        if let Some(name) = path.strip_prefix("/vrm/") {
            let decoded = urlencoding_decode(name);
            let ok = decoded.to_lowercase().ends_with(".vrm") && !decoded.contains('/') && !decoded.contains('\\') && !decoded.contains("..");
            if ok {
                let file = config::resolve_data_dir().join("vrm").join(&decoded);
                if let Ok(bytes) = std::fs::read(&file) {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header("Content-Type", "application/octet-stream")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(std::borrow::Cow::Owned(bytes))
                        .unwrap();
                }
            }
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(std::borrow::Cow::Borrowed(&b"VRM not found"[..]))
                .unwrap();
        }
        if let Some(asset) = assets::get_web_asset(path) {
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", asset.mime)
                .header("Access-Control-Allow-Origin", "*")
                .body(asset.data)
                .unwrap()
        } else {
            Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(std::borrow::Cow::Borrowed(&b"Not Found"[..]))
                .unwrap()
        }
    }
}

fn push_panel_state(wv: &WebView, settings: &Settings) {
    let st = json!({
        "settings": settings,
        "monitors": platform::monitor_list_json(),
        "autoStart": config::get_autostart_enabled(),
        "vrmModels": config::list_vrm_models(),
    });
    if let Ok(s) = serde_json::to_string(&st) {
        let _ = wv.evaluate_script(&format!("window.__panelState&&window.__panelState({})", s));
    }
}

/// wry needs the GTK container on Linux (`build` only supports X11 there); a plain window elsewhere.
fn build_webview<'a>(builder: WebViewBuilder<'a>, win: &'a Window) -> wry::Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        return builder.build_gtk(win.default_vbox().expect("tao window has no GTK vbox"));
    }
    #[cfg(not(target_os = "linux"))]
    builder.build(win)
}

/// The tao window + wry web view overlay (Windows, macOS, Linux/X11, and the Linux fallback).
fn build_native_overlay(
    event_loop: &tao::event_loop::EventLoop<UserEvent>,
    web_ctx_pet: &mut WebContext,
    proxy: &EventLoopProxy<UserEvent>,
    current_bounds: RectPx,
    log_path: &PathBuf,
) -> Overlay {
    // 1. Transparent click-through overlay window
    let mut ov_builder = WindowBuilder::new()
        .with_title("Cat Cursor Pet")
        .with_transparent(true)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(false);
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        ov_builder = ov_builder.with_skip_taskbar(true);
    }
    let overlay_win = ov_builder
        .build(event_loop)
        .expect("Failed to create overlay window");

    platform::set_window_rect(&overlay_win, current_bounds);
    // Linux: apply_overlay_styles sets the input region itself (tao's async request would override it).
    #[cfg(not(target_os = "linux"))]
    let _ = overlay_win.set_ignore_cursor_events(true);
    platform::apply_overlay_styles(&overlay_win);
    log_line(log_path, "Building overlay WebView...");
    let proxy_pet = proxy.clone();
    let overlay_url = format!("{}/index.html", platform::BASE_URL);
    let overlay_b = WebViewBuilder::with_web_context(web_ctx_pet)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_custom_protocol("pet".into(), create_protocol_handler())
        .with_ipc_handler(move |req| {
            let _ = proxy_pet.send_event(UserEvent::PetIpc(req.body().clone()));
        })
        .with_url(&overlay_url);
    let overlay_wv = build_webview(overlay_b, &overlay_win).expect("Failed to create overlay WebView");
    Overlay::Native { win: overlay_win, wv: overlay_wv }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Linux: `CatCursorPet --action N` drives the running cat (bind it to keys in your compositor).
    #[cfg(target_os = "linux")]
    if let Some(i) = args.iter().position(|a| a == "--action") {
        let digit = args.get(i + 1).and_then(|d| d.parse::<u8>().ok()).filter(|d| *d <= 9);
        let Some(digit) = digit else {
            eprintln!("usage: CatCursorPet --action <0-9>   (0 = quit, 1-9 = Ctrl+1..9 actions)");
            std::process::exit(2);
        };
        if !input_hook::send_action(digit) {
            eprintln!("CatCursorPet is not running");
            std::process::exit(1);
        }
        return;
    }
    let allow_multi = args.iter().any(|a| a == "--multi");
    let show_panel_on_start = args.iter().any(|a| a == "--show-panel");

    if !platform::acquire_single_instance(allow_multi) {
        return;
    }

    platform::init_app_env();

    let data_dir = config::resolve_data_dir();
    let log_path = data_dir.join("runtime_rust.log");
    let _ = std::fs::write(&log_path, "");

    let mut settings = config::load_settings(&data_dir);
    if allow_multi {
        settings.coat = if settings.coat == "kitsune" {
            "mochi".to_string()
        } else {
            "kitsune".to_string()
        };
        settings.mode = "roam".to_string();
    }

    #[cfg(target_os = "linux")]
    platform::set_follow_cursor_display(settings.mode == "follow");
    let mut current_bounds = platform::compute_target_bounds(settings.monitor_index);
    // "All monitors": start on the monitor the cat was on last time, if it is still connected.
    #[cfg(target_os = "linux")]
    if settings.monitor_index == 0 {
        if let [x, y, w, h] = settings.last_monitor[..] {
            if let Some(m) = platform::get_monitors_sorted().iter().find(|m| m.bounds.x == x && m.bounds.y == y && m.bounds.w == w && m.bounds.h == h) {
                current_bounds = m.bounds;
            }
        }
    }
    log_line(
        &log_path,
        &format!(
            "CatCursorPet Rust starting... monitorIndex={} bounds={:?}",
            settings.monitor_index, current_bounds
        ),
    );

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();

    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = p.send_event(UserEvent::TrayClick);
            }
        }));
    }
    {
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            let _ = p.send_event(UserEvent::MenuAction(ev.id));
        }));
    }

    let wv_data = data_dir.join("webview2");
    let _ = std::fs::create_dir_all(&wv_data);
    let mut web_ctx_pet = WebContext::new(Some(wv_data.clone()));
    let mut web_ctx_panel = WebContext::new(Some(wv_data));

    // 1. Transparent click-through overlay. Linux/Wayland: the GTK4 helper process (see overlay.rs).
    #[cfg(target_os = "linux")]
    let helper = if platform::uses_layer_shell() {
        let p = proxy.clone();
        let started = overlay::helper::Helper::spawn(&data_dir, &settings.renderer, move |line| {
            let msg = line.unwrap_or_else(|| r#"{"t":"overlayExit"}"#.to_string());
            let _ = p.send_event(UserEvent::PetIpc(msg));
        });
        match started {
            Ok(h) => {
                h.set_rect(current_bounds);
                log_line(&log_path, "Overlay: GTK4 helper process started.");
                Some(h)
            }
            Err(e) => {
                log_line(&log_path, &format!("Overlay helper failed to start ({}); using the GTK3 overlay", e));
                None
            }
        }
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    let overlay = match helper {
        Some(h) => Overlay::Helper(h),
        None => build_native_overlay(&event_loop, &mut web_ctx_pet, &proxy, current_bounds, &log_path),
    };
    #[cfg(not(target_os = "linux"))]
    let overlay = build_native_overlay(&event_loop, &mut web_ctx_pet, &proxy, current_bounds, &log_path);
    let overlay_win_id: Option<WindowId> = overlay.window_id();
    let mut target_bounds: RectPx = current_bounds;
    // How many times we re-assert the target rect if the OS moves/shrinks the overlay (DPI hops).
    let mut reapply_budget: u8 = 3;
    // Re-raising a full-screen layered TOPMOST window forces DWM to recomposite the whole desktop;
    // doing it on every mouse move while dragging (60+/s) caused heavy stutter. Throttle it.
    let mut last_raise = Instant::now() - std::time::Duration::from_secs(5);

    // 2. QuickPanel popover window
    let mut pn_builder = WindowBuilder::new()
        .with_title("Cat Cursor Pet — Quick Panel")
        .with_transparent(true)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(false);
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        pn_builder = pn_builder.with_skip_taskbar(true);
    }
    let panel_win = pn_builder
        .build(&event_loop)
        .expect("Failed to create QuickPanel window");

    platform::position_quick_panel(&panel_win);
    platform::configure_panel_styles(&panel_win);
    let panel_win_id: WindowId = panel_win.id();

    log_line(&log_path, "Building panel WebView...");

    let proxy_panel = proxy.clone();
    let panel_url = format!("{}/panel.html", platform::BASE_URL);
    let panel_b = WebViewBuilder::with_web_context(&mut web_ctx_panel)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_custom_protocol("pet".into(), create_protocol_handler())
        .with_ipc_handler(move |req| {
            let _ = proxy_panel.send_event(UserEvent::PanelIpc(req.body().clone()));
        })
        .with_url(&panel_url);
    let panel_wv = build_webview(panel_b, &panel_win).expect("Failed to create QuickPanel WebView");
    log_line(&log_path, "Panel WebView built OK.");

    // 3. System Tray / macOS Menu Bar Icon
    let (menu, mut menu_ids) = build_tray_menu(&settings);
    let tray: Option<TrayIcon> = TrayIconBuilder::new()
        .with_tooltip("Cat Cursor Pet (Rust) — Click to open the panel")
        .with_icon(load_tray_icon(&settings.coat))
        .with_menu(Box::new(menu))
        .build()
        .ok();

    // 4. Native OS Input Hooks (Win32 / macOS CGEventTap)
    input_hook::set_hotkey_config(settings.hotkeys_enabled, settings.hotkey_modifier == "ctrl_alt");
    input_hook::start(proxy.clone(), UserEvent::Hook);

    let mut pet_ready = false;
    let mut dragging_left = false;
    let mut panel_opened_at = Instant::now();
    // Re-detect resolution / monitor plug / taskbar changes every few seconds (cheap EnumDisplayMonitors).
    let mut last_bounds_check = Instant::now();

    let show_quick_panel = |panel_win: &Window, panel_wv: &WebView, settings: &Settings, opened_at: &mut Instant| {
        platform::position_quick_panel(panel_win);
        // Make the WebView exactly fill the panel window (otherwise it can overflow right/bottom and get clipped).
        let inner = panel_win.inner_size();
        let _ = panel_wv.set_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: wry::dpi::PhysicalSize::new(inner.width, inner.height).into(),
        });
        panel_win.set_visible(true);
        panel_win.set_focus();
        push_panel_state(panel_wv, settings);
        *opened_at = Instant::now();
    };

    let apply_bounds = |overlay: &Overlay, settings: &Settings, target_bounds: &mut RectPx, current_bounds: &mut RectPx, pet_ready: bool, log_path: &PathBuf| {
        let target = platform::compute_target_bounds(settings.monitor_index);
        overlay.set_rect(target);
        overlay.apply_styles();
        *target_bounds = target;
        // Never trust the requested rect: mixed DPI (Windows) or AppKit clamping (macOS) may change it.
        let actual = overlay.rect();
        *current_bounds = actual;
        if pet_ready {
            overlay.eval_fast(&format!("b:{},{},{},{}", actual.x, actual.y, actual.w, actual.h));
        }
        log_line(log_path, &format!("Applied overlay bounds: target={:?} actual={:?}", target, actual));
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let apply_patch = |patch: &Value,
                           toast: Option<String>,
                           settings: &mut Settings,
                           tray: &Option<TrayIcon>,
                           menu_ids: &mut MenuIds,
                           overlay: &Overlay,
                           panel_wv: &WebView,
                           pet_ready: bool| {
            let prev_coat = settings.coat.clone();
            settings.apply_patch(patch);
            #[cfg(target_os = "linux")]
            platform::set_follow_cursor_display(settings.mode == "follow");
            config::save_settings(&data_dir, settings, allow_multi);

            if !settings.visible || !settings.yarn_enabled {
                input_hook::set_yarn_hitboxes(&[]);
            }
            input_hook::set_hotkey_config(
                settings.hotkeys_enabled,
                settings.hotkey_modifier == "ctrl_alt",
            );

            if let Some(tr) = tray {
                if settings.coat != prev_coat {
                    let _ = tr.set_icon(Some(load_tray_icon(&settings.coat)));
                }
                let (new_menu, new_ids) = build_tray_menu(settings);
                tr.set_menu(Some(Box::new(new_menu)));
                *menu_ids = new_ids;
            }
            if pet_ready {
                overlay.eval_config(settings, toast.as_deref(), false);
            }
            push_panel_state(panel_wv, settings);
        };

        let trigger_digit = |digit: u8,
                             settings: &mut Settings,
                             tray: &Option<TrayIcon>,
                             menu_ids: &mut MenuIds,
                             overlay: &Overlay,
                             panel_wv: &WebView,
                             pet_ready: bool| {
            match digit {
                // Not hotkeys: the tray and panel use these to add a cat to the overlay or clear the extras.
                EXTRA_ADD => match settings.with_extra_cat() {
                    Some(list) => apply_patch(&json!({ "extraCats": list }), Some("Another cat joined!".to_string()), settings, tray, menu_ids, overlay, panel_wv, pet_ready),
                    None => if pet_ready {
                        overlay.eval_action("toast", Some(json!({ "text": format!("That's {} extra cats already", MAX_EXTRA_CATS) })));
                    },
                },
                EXTRA_CLEAR => apply_patch(&json!({ "extraCats": [] }), Some("Back to one cat".to_string()), settings, tray, menu_ids, overlay, panel_wv, pet_ready),
                1 => { if pet_ready { overlay.eval_action("meow", Some(json!({ "loud": 1 }))); } }
                2 => { if pet_ready { overlay.eval_action("purr", None); } }
                3 => { if pet_ready { overlay.eval_action("spinFall", None); } }
                4 => { if pet_ready { overlay.eval_action("stretch", None); } }
                5 => {
                    apply_patch(&json!({ "yarnEnabled": true }), None, settings, tray, menu_ids, overlay, panel_wv, pet_ready);
                    if pet_ready { overlay.eval_action("tossYarn", None); }
                }
                6 => {
                    let idx = COATS.iter().position(|c| c.key == settings.coat).unwrap_or(0);
                    let next = &COATS[(idx + 1) % COATS.len()];
                    apply_patch(&json!({ "coat": next.key }), Some(format!("Switched to {}", next.label)), settings, tray, menu_ids, overlay, panel_wv, pet_ready);
                }
                7 => {
                    let idx = MODES.iter().position(|&m| m == settings.mode).unwrap_or(0);
                    let next_mode = MODES[(idx + 1) % MODES.len()];
                    let msg = match next_mode {
                        "roam" => "Mode: Free roam",
                        "sleep" => "Mode: Sleep Zzz",
                        _ => "Mode: Follow cursor",
                    };
                    apply_patch(&json!({ "mode": next_mode }), Some(msg.to_string()), settings, tray, menu_ids, overlay, panel_wv, pet_ready);
                }
                8 => { if pet_ready { overlay.eval_action("loading", None); } }
                9 => {
                    let next_vis = !settings.visible;
                    let msg = if next_vis { Some("The cat is back!".to_string()) } else { None };
                    apply_patch(&json!({ "visible": next_vis }), msg, settings, tray, menu_ids, overlay, panel_wv, pet_ready);
                }
                _ => {}
            }
        };

        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Focused(false),
                ..
            } if window_id == panel_win_id => {
                // Linux: a <select> opens a GTK popup menu that takes focus; that is not "clicked away".
                #[cfg(target_os = "linux")]
                let popup_open = platform::popup_menu_open();
                #[cfg(not(target_os = "linux"))]
                let popup_open = false;
                if !popup_open && panel_opened_at.elapsed().as_millis() > 400 {
                    panel_win.set_visible(false);
                }
            }
            // Windows mixed-DPI: when the overlay crosses monitors, WM_DPICHANGED would SHRINK it to the
            // "suggested" size — that squeezed the whole playground into one corner. Keep our exact size.
            #[cfg(target_os = "windows")]
            Event::WindowEvent {
                window_id,
                event: WindowEvent::ScaleFactorChanged { new_inner_size, .. },
                ..
            } if Some(window_id) == overlay_win_id => {
                *new_inner_size = tao::dpi::PhysicalSize::new(target_bounds.w.max(1) as u32, target_bounds.h.max(1) as u32);
                log_line(&log_path, &format!("Overlay DPI changed -> forcing size {}x{}", target_bounds.w, target_bounds.h));
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Moved(_) | WindowEvent::Resized(_),
                ..
            } if Some(window_id) == overlay_win_id => {
                let actual = overlay.rect();
                let changed = actual.x != current_bounds.x
                    || actual.y != current_bounds.y
                    || actual.w != current_bounds.w
                    || actual.h != current_bounds.h;
                if changed {
                    current_bounds = actual;
                    if pet_ready {
                        overlay.eval_fast(&format!("b:{},{},{},{}", actual.x, actual.y, actual.w, actual.h));
                    }
                    let off_target = (actual.x - target_bounds.x).abs() > 2
                        || (actual.y - target_bounds.y).abs() > 2
                        || (actual.w - target_bounds.w).abs() > 2
                        || (actual.h - target_bounds.h).abs() > 2;
                    if off_target && reapply_budget > 0 {
                        reapply_budget -= 1;
                        overlay.set_rect(target_bounds);
                    }
                    log_line(&log_path, &format!("Overlay moved/resized by OS: actual={:?} target={:?}", actual, target_bounds));
                }
            }
            Event::UserEvent(UserEvent::Hook(ev)) => match ev {
                HookEvent::MouseMove(x, y) => {
                    // Auto-follow resolution changes, monitor plug/unplug & taskbar changes.
                    if pet_ready && !dragging_left && last_bounds_check.elapsed().as_millis() > 3000 {
                        last_bounds_check = Instant::now();
                        let fresh = platform::compute_target_bounds(settings.monitor_index);
                        if fresh.x != target_bounds.x || fresh.y != target_bounds.y || fresh.w != target_bounds.w || fresh.h != target_bounds.h {
                            log_line(&log_path, &format!("Display layout changed: {:?} -> {:?}", target_bounds, fresh));
                            reapply_budget = 3;
                            apply_bounds(&overlay, &settings, &mut target_bounds, &mut current_bounds, pet_ready, &log_path);
                        }
                    }
                    // macOS (and Linux/Wayland layer surfaces): one window can't span displays, so hop
                    // the playground to whichever display the cursor enters (only in "All monitors" mode).
                    // On X11 the overlay spans every monitor, so the cursor is always inside it.
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    {
                        // Linux: only a cat that follows the cursor hops (a roaming one would teleport).
                        let hop_ok = cfg!(target_os = "macos") || settings.mode == "follow";
                        if hop_ok && pet_ready && settings.monitor_index == 0 && !target_bounds.contains(x, y) {
                            reapply_budget = 3;
                            apply_bounds(&overlay, &settings, &mut target_bounds, &mut current_bounds, pet_ready, &log_path);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    {
                        let here = vec![target_bounds.x, target_bounds.y, target_bounds.w, target_bounds.h];
                        if pet_ready && settings.monitor_index == 0 && settings.last_monitor != here {
                            settings.last_monitor = here;
                            config::save_settings(&data_dir, &settings, allow_multi);
                        }
                    }
                    if pet_ready {
                        if dragging_left && last_raise.elapsed().as_millis() >= 300 {
                            last_raise = Instant::now();
                            overlay.raise_above(&panel_win);
                        }
                        overlay.eval_fast(&format!("m:{},{}", x, y));
                    }
                }
                HookEvent::MouseDown { btn, x, y, flag } => {
                    if btn == 0 {
                        dragging_left = true;
                        overlay.set_drag_level(true);
                    }
                    if pet_ready {
                        // Send the press to the page FIRST so the kick/grab reacts instantly.
                        overlay.eval_fast(&format!("d:{},{},{},{}", btn, x, y, flag));
                        if last_raise.elapsed().as_millis() >= 120 {
                            last_raise = Instant::now();
                            overlay.raise_above(&panel_win);
                        }
                    }
                }
                HookEvent::MouseUp { btn, x, y } => {
                    if btn == 0 {
                        dragging_left = false;
                        overlay.set_drag_level(false);
                    }
                    if pet_ready {
                        overlay.eval_fast(&format!("u:{},{},{}", btn, x, y));
                        if last_raise.elapsed().as_millis() >= 120 {
                            last_raise = Instant::now();
                            overlay.raise_above(&panel_win);
                        }
                    }
                }
                HookEvent::Wheel(dx, dy) => {
                    if pet_ready {
                        if last_raise.elapsed().as_millis() >= 300 {
                            last_raise = Instant::now();
                            overlay.raise_above(&panel_win);
                        }
                        overlay.eval_fast(&format!("w:{},{}", dx, dy));
                    }
                }
                HookEvent::Volume(loud) => {
                    if pet_ready {
                        overlay.eval_fast(&format!("v:{}", loud));
                    }
                }
                HookEvent::Hotkey(0) => {
                    log_line(&log_path, "Emergency quit hotkey (Ctrl+Alt+Shift+Q) pressed. Bye!");
                    input_hook::stop();
                    *control_flow = ControlFlow::Exit;
                }
                HookEvent::Hotkey(digit) => {
                    trigger_digit(digit, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                }
            },
            Event::UserEvent(UserEvent::PetIpc(body)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    match v.get("t").and_then(|x| x.as_str()) {
                        Some("ready") => {
                            pet_ready = true;
                            overlay.set_visible(true);
                            reapply_budget = 3;
                            apply_bounds(&overlay, &settings, &mut target_bounds, &mut current_bounds, true, &log_path);
                            let mod_txt = if settings.hotkey_modifier == "ctrl_alt" { "Ctrl+Alt" } else { "Ctrl" };
                            let toast = format!("Meow! (Rust Native) Use {}+1..9 or click the cat icon", mod_txt);
                            overlay.eval_config(&settings, Some(&toast), false);
                            if let Some((cx, cy)) = platform::get_cursor_pos() {
                                overlay.eval_fast(&format!("m:{},{}", cx, cy));
                            }
                            if show_panel_on_start {
                                show_quick_panel(&panel_win, &panel_wv, &settings, &mut panel_opened_at);
                            }
                            log_line(&log_path, "PET READY! Overlay shown & click-through.");
                        }
                        Some("overlayExit") => {
                            log_line(&log_path, "The overlay process exited; quitting.");
                            input_hook::stop();
                            *control_flow = ControlFlow::Exit;
                        }
                        Some("log") => {
                            let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("");
                            log_line(&log_path, &format!("[js] {}", msg.chars().take(400).collect::<String>()));
                        }
                        Some("yarn") => {
                            // One [x, y, r] per yarn ball in overlay CSS px ("balls"); older pages send one x/y/r.
                            let num = |a: &Value, k: usize| a.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
                            let mut balls: Vec<(f64, f64, f64)> = match v.get("balls").and_then(|x| x.as_array()) {
                                Some(list) => list.iter().map(|b| (num(b, 0), num(b, 1), num(b, 2))).collect(),
                                None => vec![(
                                    v.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    v.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    v.get("r").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                )],
                            };
                            balls.retain(|b| b.2 > 0.0);
                            if !settings.visible || !settings.yarn_enabled {
                                balls.clear();
                            }
                            let cw = v.get("cw").and_then(|x| x.as_f64()).unwrap_or(1.0).max(1.0);
                            let ch = v.get("ch").and_then(|x| x.as_f64()).unwrap_or(1.0).max(1.0);
                            let sx = (current_bounds.w as f64) / cw;
                            let sy = (current_bounds.h as f64) / ch;
                            let desktop: Vec<(i32, i32, i32)> = balls.iter().map(|&(lx, ly, r)| (
                                current_bounds.x + (lx * sx).round() as i32,
                                current_bounds.y + (ly * sy).round() as i32,
                                (r * sx.max(sy)).round().max(12.0) as i32,
                            )).collect();
                            input_hook::set_yarn_hitboxes(&desktop);
                            #[cfg(target_os = "linux")]
                            {
                                let local: Vec<(i32, i32, i32)> = balls.iter()
                                    .map(|&(lx, ly, r)| (lx.round() as i32, ly.round() as i32, r.max(12.0).round() as i32))
                                    .collect();
                                overlay.set_yarn_shape(&local);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::PanelIpc(body)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    match v.get("t").and_then(|x| x.as_str()) {
                        Some("getState") => push_panel_state(&panel_wv, &settings),
                        Some("metrics") => {
                            let r = platform::get_window_rect(&panel_win);
                            log_line(&log_path, &format!("Panel metrics: css={}x{} dpr={} window={:?}",
                                v.get("w").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                v.get("h").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                v.get("dpr").and_then(|x| x.as_f64()).unwrap_or(0.0), r));
                        }
                        Some("digit") => {
                            if let Some(d) = v.get("digit").and_then(|x| x.as_u64()) {
                                trigger_digit(d as u8, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                            }
                        }
                        Some("update") => {
                            if let Some(patch) = v.get("patch") {
                                let mut toast: Option<String> = None;
                                if let Some(c) = patch.get("coat").and_then(|x| x.as_str()) {
                                    if let Some(found) = COATS.iter().find(|k| k.key == c) {
                                        toast = Some(format!("Switched to {}", found.label));
                                    }
                                } else if let Some(m) = patch.get("mode").and_then(|x| x.as_str()) {
                                    toast = Some(match m {
                                        "roam" => "Mode: Free roam".to_string(),
                                        "sleep" => "Mode: Sleep Zzz".to_string(),
                                        _ => "Mode: Follow cursor".to_string(),
                                    });
                                } else if let Some(sc) = patch.get("scale").and_then(|x| x.as_f64()) {
                                    toast = Some(format!("Size: {}%", (sc * 100.0).round()));
                                }
                                apply_patch(patch, toast, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                            }
                        }
                        Some("monitor") => {
                            if let Some(idx) = v.get("index").and_then(|x| x.as_u64()) {
                                settings.monitor_index = idx as usize;
                                config::save_settings(&data_dir, &settings, allow_multi);
                                reapply_budget = 3;
                                apply_bounds(&overlay, &settings, &mut target_bounds, &mut current_bounds, pet_ready, &log_path);
                                let msg = if idx == 0 {
                                    "Showing on all monitors".to_string()
                                } else {
                                    format!("Moved to monitor {}", idx)
                                };
                                if pet_ready { overlay.eval_config(&settings, Some(&msg), false); }
                                push_panel_state(&panel_wv, &settings);
                            }
                        }
                        Some("autostart") => {
                            if let Some(en) = v.get("enabled").and_then(|x| x.as_bool()) {
                                config::set_autostart_enabled(en);
                                if pet_ready {
                                    overlay.eval_action("toast", Some(json!({
                                        "text": if en { "Launch at startup enabled" } else { "Launch at startup disabled" }
                                    })));
                                }
                                push_panel_state(&panel_wv, &settings);
                            }
                        }
                        Some("hide") => panel_win.set_visible(false),
                        Some("extra") => trigger_digit(EXTRA_ADD, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready),
                        Some("clearExtra") => trigger_digit(EXTRA_CLEAR, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready),
                        Some("quit") => {
                            input_hook::stop();
                            *control_flow = ControlFlow::Exit;
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::TrayClick) => {
                if panel_win.is_visible() {
                    panel_win.set_visible(false);
                } else {
                    show_quick_panel(&panel_win, &panel_wv, &settings, &mut panel_opened_at);
                }
            }
            Event::UserEvent(UserEvent::MenuAction(id)) => {
                if id == menu_ids.open_panel {
                    show_quick_panel(&panel_win, &panel_wv, &settings, &mut panel_opened_at);
                } else if id == menu_ids.toss_yarn {
                    trigger_digit(5, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.next_coat {
                    trigger_digit(6, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.next_mode {
                    trigger_digit(7, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.toggle_vis {
                    trigger_digit(9, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.spawn_extra {
                    trigger_digit(EXTRA_ADD, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.remove_extras {
                    trigger_digit(EXTRA_CLEAR, &mut settings, &tray, &mut menu_ids, &overlay, &panel_wv, pet_ready);
                } else if id == menu_ids.quit {
                    input_hook::stop();
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}
