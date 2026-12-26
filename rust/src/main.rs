#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod assets;
mod config;
mod input_hook;
#[cfg(target_os = "windows")]
mod paw_cursor;
#[cfg(target_os = "windows")]
mod perf_log;
mod platform;

use config::{COATS, MODES, Settings};
use input_hook::HookEvent;
use platform::RectPx;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder, WindowId};

#[cfg(target_os = "windows")]
use tao::platform::windows::WindowBuilderExtWindows;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::http::{Response, StatusCode};
use wry::{WebContext, WebView, WebViewBuilder};
#[cfg(target_os = "windows")]
use wry::{MemoryUsageLevel, WebViewExtWindows};

#[derive(Debug, Clone)]
enum UserEvent {
    Hook(HookEvent),
    PetIpc(String),
    PanelIpc(String),
    TrayClick,
    MenuAction(MenuId),
    #[cfg(target_os = "windows")]
    DisplayChanged,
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

/// One cat on the overlay. `cats[0]` is the main cat (id 1): its settings are the saved ones and
/// drive the tray icon, the monitor and the hotkeys.
struct Cat {
    id: u32,
    settings: Settings,
}

/// Ids of the cats a panel scope covers (0 = every cat).
fn scope_ids(cats: &[Cat], scope: u32) -> Vec<u32> {
    cats.iter().map(|c| c.id).filter(|id| scope == 0 || *id == scope).collect()
}

fn hitbox_slot(id: u32) -> usize {
    (id as usize).saturating_sub(1)
}

/// The QuickPanel needs one more row when it offers a choice between cats.
fn panel_height(cats: &[Cat]) -> f64 {
    if cats.len() > 1 { 478.0 } else { 436.0 }
}

/// Show or hide the paw pointer to match the main cat, at the size its current monitor needs.
#[cfg(target_os = "windows")]
fn sync_paw(paw: &mut paw_cursor::PawCursor, main: &Settings) -> Option<Instant> {
    let (x, y) = platform::get_cursor_pos().unwrap_or((0, 0));
    let coat = (main.paw_cursor && main.visible).then_some(main.coat.as_str());
    paw.sync(coat, x, y)
}

/// The QuickPanel is hidden most of the time: let WebView2 give its memory back meanwhile.
fn show_panel_window(panel_win: &Window, panel_wv: &WebView, show: bool) {
    #[cfg(target_os = "windows")]
    let _ = panel_wv.set_memory_usage_level(if show { MemoryUsageLevel::Normal } else { MemoryUsageLevel::Low });
    #[cfg(not(target_os = "windows"))]
    let _ = panel_wv;
    panel_win.set_visible(show);
}

struct MenuIds {
    open_panel: MenuId,
    toss_yarn: MenuId,
    next_coat: MenuId,
    next_mode: MenuId,
    toggle_vis: MenuId,
    spawn_extra: MenuId,
    quit: MenuId,
}

fn build_tray_menu(settings: &Settings) -> (Menu, MenuIds) {
    let status_text = if !settings.visible {
        "○  Bé mèo đang ẩn"
    } else if settings.mode == "roam" {
        "●  Bé mèo đang tự đi dạo"
    } else if settings.mode == "sleep" {
        "●  Bé mèo đang ngủ Zzz"
    } else {
        "●  Bé mèo đang thức"
    };
    let mod_key = if settings.hotkey_modifier == "ctrl_alt" {
        "Ctrl+Alt+9"
    } else {
        "Ctrl+9"
    };
    let vis_label = if settings.visible {
        format!("Ẩn bé mèo ({})", mod_key)
    } else {
        format!("Hiện bé mèo ({})", mod_key)
    };

    let m_status = MenuItem::new(status_text, false, None);
    let m_panel = MenuItem::new("Mở bảng điều khiển nhanh (1–9)", true, None);
    let m_yarn = MenuItem::new("Ném cuộn len mới", true, None);
    let m_coat = MenuItem::new("Đổi màu lông mèo", true, None);
    let m_mode = MenuItem::new("Đổi chế độ (Theo chuột / Tự đi / Ngủ)", true, None);
    let m_vis = MenuItem::new(&vis_label, true, None);
    let m_extra = MenuItem::new("Thả thêm 1 bé mèo (+1 Pet)", true, None);
    let m_quit = MenuItem::new("Tắt hẳn Cat Cursor Pet", true, None);

    let ids = MenuIds {
        open_panel: m_panel.id().clone(),
        toss_yarn: m_yarn.id().clone(),
        next_coat: m_coat.id().clone(),
        next_mode: m_mode.id().clone(),
        toggle_vis: m_vis.id().clone(),
        spawn_extra: m_extra.id().clone(),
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
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&m_quit);

    (menu, ids)
}

fn create_protocol_handler(
) -> impl Fn(wry::WebViewId<'_>, wry::http::Request<Vec<u8>>) -> Response<std::borrow::Cow<'static, [u8]>>
{
    |_id, req| {
        let path = req.uri().path();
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

fn eval_fast(wv: &WebView, s: &str) {
    if let Ok(js_str) = serde_json::to_string(s) {
        let _ = wv.evaluate_script(&format!("window.__petFast&&window.__petFast({})", js_str));
    }
}

fn eval_config(wv: &WebView, cat: &Cat, toast: Option<&str>, silent: bool) {
    let mut cfg_val = serde_json::to_value(&cat.settings).unwrap_or(json!({}));
    if let (Some(obj), Some(t)) = (cfg_val.as_object_mut(), toast) {
        obj.insert("toast".to_string(), Value::String(t.to_string()));
    }
    let payload = json!({ "silent": silent, "config": cfg_val, "cat": cat.id });
    if let Ok(s) = serde_json::to_string(&payload) {
        let _ = wv.evaluate_script(&format!("window.__petConfig&&window.__petConfig({})", s));
    }
}

fn eval_action(wv: &WebView, action: &str, payload: Option<Value>, ids: &[u32]) {
    let obj = json!({ "action": action, "payload": payload, "cats": ids });
    if let Ok(s) = serde_json::to_string(&obj) {
        let _ = wv.evaluate_script(&format!("window.__petAction&&window.__petAction({})", s));
    }
}

fn push_panel_state(wv: &WebView, cats: &[Cat], scope: u32) {
    let shown = cats.iter().find(|c| c.id == scope).unwrap_or(&cats[0]);
    let list: Vec<Value> = cats.iter().map(|c| json!({ "id": c.id, "settings": c.settings })).collect();
    let st = json!({
        "settings": shown.settings,
        "cats": list,
        "scope": scope,
        "canPawCursor": cfg!(target_os = "windows"),
        "canQuality": true,
        "monitors": platform::monitor_list_json(),
        "autoStart": config::get_autostart_enabled(),
    });
    if let Ok(s) = serde_json::to_string(&st) {
        let _ = wv.evaluate_script(&format!("window.__panelState&&window.__panelState({})", s));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let show_panel_on_start = args.iter().any(|a| a == "--show-panel");

    if !platform::acquire_single_instance() {
        return;
    }

    platform::init_app_env();

    let data_dir = config::resolve_data_dir();
    let log_path = data_dir.join("runtime_rust.log");
    let _ = std::fs::write(&log_path, "");

    #[cfg(target_os = "windows")]
    perf_log::start(&data_dir, unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });

    let mut cats = vec![Cat { id: 1, settings: config::load_settings(&data_dir) }];
    let mut scope: u32 = 0; // cat the QuickPanel controls, 0 = every cat

    let mut current_bounds = platform::compute_target_bounds(cats[0].settings.monitor_index);
    log_line(
        &log_path,
        &format!(
            "CatCursorPet Rust starting... monitorIndex={} bounds={:?}",
            cats[0].settings.monitor_index, current_bounds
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

    // 1. Transparent click-through overlay window
    let mut ov_builder = WindowBuilder::new()
        .with_title("Cat Cursor Pet")
        .with_transparent(true)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(false);
    #[cfg(target_os = "windows")]
    {
        ov_builder = ov_builder.with_skip_taskbar(true);
    }
    let overlay_win = ov_builder
        .build(&event_loop)
        .expect("Failed to create overlay window");

    #[cfg(target_os = "windows")]
    {
        let p = proxy.clone();
        platform::watch_display_changes(&overlay_win, move || {
            let _ = p.send_event(UserEvent::DisplayChanged);
        });
    }
    current_bounds = platform::set_window_rect(&overlay_win, current_bounds);
    let _ = overlay_win.set_ignore_cursor_events(true);
    platform::apply_overlay_styles(&overlay_win);

    // 2. QuickPanel popover window
    let mut pn_builder = WindowBuilder::new()
        .with_title("Cat Cursor Pet — Điều khiển nhanh")
        .with_transparent(true)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(false);
    #[cfg(target_os = "windows")]
    {
        pn_builder = pn_builder.with_skip_taskbar(true);
    }
    let panel_win = pn_builder
        .build(&event_loop)
        .expect("Failed to create QuickPanel window");

    #[cfg(target_os = "windows")]
    platform::ignore_dpi_rescale(&panel_win);
    platform::position_quick_panel(&panel_win, panel_height(&cats));
    platform::configure_panel_styles(&panel_win);
    let panel_win_id: WindowId = panel_win.id();

    let wv_data = data_dir.join("webview2");
    let _ = std::fs::create_dir_all(&wv_data);
    let mut web_ctx_pet = WebContext::new(Some(wv_data.clone()));
    let mut web_ctx_panel = WebContext::new(Some(wv_data));

    log_line(&log_path, "Building overlay WebView...");
    let proxy_pet = proxy.clone();
    let overlay_url = format!("{}/index.html", platform::BASE_URL);
    let overlay_wv = WebViewBuilder::with_web_context(&mut web_ctx_pet)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_custom_protocol("pet".into(), create_protocol_handler())
        .with_ipc_handler(move |req| {
            let _ = proxy_pet.send_event(UserEvent::PetIpc(req.body().clone()));
        })
        .with_url(&overlay_url)
        .build(&overlay_win)
        .expect("Failed to create overlay WebView");
    log_line(&log_path, "Overlay WebView built OK. Building panel WebView...");

    let proxy_panel = proxy.clone();
    let panel_url = format!("{}/panel.html", platform::BASE_URL);
    let panel_wv = WebViewBuilder::with_web_context(&mut web_ctx_panel)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_custom_protocol("pet".into(), create_protocol_handler())
        .with_ipc_handler(move |req| {
            let _ = proxy_panel.send_event(UserEvent::PanelIpc(req.body().clone()));
        })
        .with_url(&panel_url)
        .build(&panel_win)
        .expect("Failed to create QuickPanel WebView");
    log_line(&log_path, "Panel WebView built OK.");

    // 3. System Tray / macOS Menu Bar Icon
    let (menu, mut menu_ids) = build_tray_menu(&cats[0].settings);
    let tray: Option<TrayIcon> = TrayIconBuilder::new()
        .with_tooltip("Cat Cursor Pet (Rust) — Nhấp mở bảng điều khiển")
        .with_icon(load_tray_icon(&cats[0].settings.coat))
        .with_menu(Box::new(menu))
        .build()
        .ok();

    // 4. Native OS Input Hooks (Win32 / macOS CGEventTap)
    input_hook::set_hotkey_config(cats[0].settings.hotkeys_enabled, cats[0].settings.hotkey_modifier == "ctrl_alt");
    input_hook::start(proxy.clone(), UserEvent::Hook);

    let mut pet_ready = false;
    let mut dragging_left = false;
    let mut panel_opened_at = Instant::now();

    let show_quick_panel = |panel_win: &Window, panel_wv: &WebView, cats: &[Cat], scope: u32, opened_at: &mut Instant| {
        platform::position_quick_panel(panel_win, panel_height(cats));
        show_panel_window(panel_win, panel_wv, true);
        panel_win.set_focus();
        push_panel_state(panel_wv, cats, scope);
        *opened_at = Instant::now();
    };

    let apply_bounds = |overlay_win: &Window, overlay_wv: &WebView, settings: &Settings, current_bounds: &mut RectPx, pet_ready: bool, log_path: &PathBuf| {
        let target = platform::compute_target_bounds(settings.monitor_index);
        let actual = platform::set_window_rect(overlay_win, target);
        let _ = overlay_win.set_ignore_cursor_events(true);
        platform::apply_overlay_styles(overlay_win);
        *current_bounds = actual;
        if pet_ready {
            eval_fast(overlay_wv, &format!("b:{},{},{},{}", actual.x, actual.y, actual.w, actual.h));
            eval_fast(overlay_wv, &platform::screens_message(settings.monitor_index));
        }
        log_line(log_path, &format!("Applied overlay bounds: target={:?} actual={:?}", target, actual));
    };

    #[cfg(target_os = "windows")]
    let mut paw = paw_cursor::PawCursor::default();
    #[cfg(target_os = "windows")]
    let mut paw_next: Option<Instant> = None;
    #[cfg(target_os = "windows")]
    {
        // The pointers are system-wide: clear a paw left by a killed run, and never leave one after a crash.
        paw_cursor::restore();
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            paw_cursor::restore();
            default_hook(info);
        }));
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        // `target` is a cat id, or 0 for every cat.
        let apply_patch = |patch: &Value,
                           toast: Option<String>,
                           target: u32,
                           cats: &mut Vec<Cat>,
                           scope: u32,
                           tray: &Option<TrayIcon>,
                           menu_ids: &mut MenuIds,
                           overlay_wv: &WebView,
                           panel_wv: &WebView,
                           pet_ready: bool| {
            let prev_coat = cats[0].settings.coat.clone();
            // Hotkeys and the paw pointer belong to the app, not to one cat.
            let app_wide = ["hotkeysEnabled", "hotkeyModifier", "pawCursor", "quality"].iter().any(|k| patch.get(k).is_some());
            let mut toast = toast;
            for id in scope_ids(cats, if app_wide { 0 } else { target }) {
                if let Some(cat) = cats.iter_mut().find(|c| c.id == id) {
                    cat.settings.apply_patch(patch);
                    if !cat.settings.visible || !cat.settings.yarn_enabled {
                        input_hook::set_yarn_hitbox(hitbox_slot(id), 0, 0, 0);
                    }
                    if pet_ready {
                        eval_config(overlay_wv, cat, toast.take().as_deref(), false);
                    }
                }
            }
            let main = &cats[0].settings;
            config::save_settings(&data_dir, main);
            input_hook::set_hotkey_config(main.hotkeys_enabled, main.hotkey_modifier == "ctrl_alt");

            if let Some(tr) = tray {
                if main.coat != prev_coat {
                    let _ = tr.set_icon(Some(load_tray_icon(&main.coat)));
                }
                let (new_menu, new_ids) = build_tray_menu(main);
                tr.set_menu(Some(Box::new(new_menu)));
                *menu_ids = new_ids;
            }
            push_panel_state(panel_wv, cats, scope);
        };

        let trigger_digit = |digit: u8,
                             target: u32,
                             cats: &mut Vec<Cat>,
                             scope: u32,
                             tray: &Option<TrayIcon>,
                             menu_ids: &mut MenuIds,
                             overlay_wv: &WebView,
                             panel_wv: &WebView,
                             pet_ready: bool| {
            let ids = scope_ids(cats, target);
            let first = cats.iter().find(|c| c.id == target).unwrap_or(&cats[0]).settings.clone();
            match digit {
                1 => { if pet_ready { eval_action(overlay_wv, "meow", Some(json!({ "loud": 1 })), &ids); } }
                2 => { if pet_ready { eval_action(overlay_wv, "purr", None, &ids); } }
                3 => { if pet_ready { eval_action(overlay_wv, "spinFall", None, &ids); } }
                4 => { if pet_ready { eval_action(overlay_wv, "stretch", None, &ids); } }
                5 => {
                    apply_patch(&json!({ "yarnEnabled": true }), None, target, cats, scope, tray, menu_ids, overlay_wv, panel_wv, pet_ready);
                    if pet_ready { eval_action(overlay_wv, "tossYarn", None, &ids); }
                }
                6 => {
                    // Every cat moves to its own next coat, so a mixed pack stays mixed.
                    let mut shown = false;
                    for id in ids {
                        let coat = cats.iter().find(|c| c.id == id).map(|c| c.settings.coat.clone()).unwrap_or_default();
                        let idx = COATS.iter().position(|c| c.key == coat).unwrap_or(0);
                        let next = &COATS[(idx + 1) % COATS.len()];
                        let msg = if shown { None } else { Some(format!("Đã đổi sang {}", next.label)) };
                        shown = true;
                        apply_patch(&json!({ "coat": next.key }), msg, id, cats, scope, tray, menu_ids, overlay_wv, panel_wv, pet_ready);
                    }
                }
                7 => {
                    let idx = MODES.iter().position(|&m| m == first.mode).unwrap_or(0);
                    let next_mode = MODES[(idx + 1) % MODES.len()];
                    let msg = match next_mode {
                        "roam" => "Chế độ: Tự do đi dạo",
                        "sleep" => "Chế độ: Ngủ ngoan Zzz",
                        _ => "Chế độ: Chạy theo chuột",
                    };
                    apply_patch(&json!({ "mode": next_mode }), Some(msg.to_string()), target, cats, scope, tray, menu_ids, overlay_wv, panel_wv, pet_ready);
                }
                8 => { if pet_ready { eval_action(overlay_wv, "loading", None, &ids); } }
                9 => {
                    let next_vis = !first.visible;
                    let msg = if next_vis { Some("Bé mèo quay lại rồi!".to_string()) } else { None };
                    apply_patch(&json!({ "visible": next_vis }), msg, target, cats, scope, tray, menu_ids, overlay_wv, panel_wv, pet_ready);
                }
                _ => {}
            }
        };

        // Extra cats live in this same process and are not saved: the app starts with one cat.
        let add_cat = |cats: &mut Vec<Cat>, scope: u32, overlay_wv: &WebView, panel_win: &Window, panel_wv: &WebView, pet_ready: bool| {
            let free_id = (1..=input_hook::MAX_CATS as u32).find(|id| cats.iter().all(|c| c.id != *id));
            let Some(id) = free_id else {
                if pet_ready {
                    let text = format!("Tối đa {} bé mèo thôi nhé!", input_hook::MAX_CATS);
                    eval_action(overlay_wv, "toast", Some(json!({ "text": text })), &[1]);
                }
                return;
            };
            let mut settings = cats[0].settings.clone();
            if let Some(coat) = COATS.iter().find(|k| cats.iter().all(|c| c.settings.coat != k.key)) {
                settings.coat = coat.key.to_string();
            }
            settings.mode = "roam".to_string();
            settings.visible = true;
            let cat = Cat { id, settings };
            if pet_ready {
                eval_config(overlay_wv, &cat, Some("Thêm 1 bé mèo!"), false);
            }
            cats.push(cat);
            cats.sort_by_key(|c| c.id);
            platform::position_quick_panel(panel_win, panel_height(cats));
            push_panel_state(panel_wv, cats, scope);
        };

        // The paw pointer only changes after one of our events or when its own timer ends.
        #[cfg(target_os = "windows")]
        let paw_due = matches!(
            event,
            Event::UserEvent(_) | Event::NewEvents(StartCause::ResumeTimeReached { .. })
        );
        #[cfg(target_os = "windows")]
        if let Event::UserEvent(UserEvent::Hook(ev)) = &event {
            match *ev {
                HookEvent::MouseDown { btn, x, y, .. } => paw.buttons.press(btn == 0, x, y, Instant::now()),
                HookEvent::MouseUp { btn, .. } => paw.buttons.release(btn == 0),
                HookEvent::MouseMove(x, y) => paw.buttons.moved(x, y),
                _ => {}
            }
        }

        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Focused(false),
                ..
            } if window_id == panel_win_id => {
                if panel_opened_at.elapsed().as_millis() > 400 {
                    show_panel_window(&panel_win, &panel_wv, false);
                }
            }
            Event::UserEvent(UserEvent::Hook(ev)) => match ev {
                HookEvent::MouseMove(x, y) => {
                    if pet_ready {
                        if dragging_left {
                            platform::ensure_overlay_highest(&overlay_win, &panel_win);
                        }
                        if cats.iter().any(|c| c.settings.visible) {
                            eval_fast(&overlay_wv, &format!("m:{},{}", x, y));
                        }
                    }
                }
                HookEvent::MouseDown { btn, x, y, flag } => {
                    if btn == 0 {
                        dragging_left = true;
                    }
                    if pet_ready {
                        platform::ensure_overlay_highest(&overlay_win, &panel_win);
                        eval_fast(&overlay_wv, &format!("d:{},{},{},{}", btn, x, y, flag));
                    }
                }
                HookEvent::MouseUp { btn, x, y } => {
                    if btn == 0 {
                        dragging_left = false;
                    }
                    if pet_ready {
                        platform::ensure_overlay_highest(&overlay_win, &panel_win);
                        eval_fast(&overlay_wv, &format!("u:{},{},{}", btn, x, y));
                    }
                }
                HookEvent::Wheel(dx, dy) => {
                    if pet_ready {
                        platform::ensure_overlay_highest(&overlay_win, &panel_win);
                        eval_fast(&overlay_wv, &format!("w:{},{}", dx, dy));
                    }
                }
                HookEvent::Volume(loud) => {
                    if pet_ready {
                        eval_fast(&overlay_wv, &format!("v:{}", loud));
                    }
                }
                HookEvent::Hotkey(digit) => {
                    trigger_digit(digit, 0, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                }
            },
            Event::UserEvent(UserEvent::PetIpc(body)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    match v.get("t").and_then(|x| x.as_str()) {
                        Some("ready") => {
                            pet_ready = true;
                            overlay_win.set_visible(true);
                            apply_bounds(&overlay_win, &overlay_wv, &cats[0].settings, &mut current_bounds, true, &log_path);
                            let mod_txt = if cats[0].settings.hotkey_modifier == "ctrl_alt" { "Ctrl+Alt" } else { "Ctrl" };
                            let toast = format!("Meow! (Rust Native) Dùng {}+1..9 hoặc bấm icon mèo", mod_txt);
                            for cat in &cats {
                                eval_config(&overlay_wv, cat, Some(&toast), false);
                            }
                            if let Some((cx, cy)) = platform::get_cursor_pos() {
                                eval_fast(&overlay_wv, &format!("m:{},{}", cx, cy));
                            }
                            if show_panel_on_start {
                                show_quick_panel(&panel_win, &panel_wv, &cats, scope, &mut panel_opened_at);
                            }
                            show_panel_window(&panel_win, &panel_wv, show_panel_on_start);
                            #[cfg(target_os = "windows")]
                            if perf_log::enabled(&data_dir) {
                                let _ = overlay_wv.evaluate_script("{ let n = 0; const t = setInterval(() => { petAPI.sendWork(); if (++n > 62) clearInterval(t); }, 5000); }");
                            }
                            log_line(&log_path, "PET READY! Overlay shown & click-through.");
                        }
                        #[cfg(target_os = "windows")]
                        Some("work") => {
                            if let (Some(text), Ok(mut page)) = (v.get("text").and_then(|x| x.as_str()), perf_log::PAGE_WORK.lock()) {
                                *page = text.to_string();
                            }
                        }
                        Some("yarn") => {
                            let id = v.get("cat").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                            let r = v.get("r").and_then(|x| x.as_f64()).unwrap_or(0.0);
                            let shown = cats.iter().any(|c| c.id == id && c.settings.visible && c.settings.yarn_enabled);
                            if !shown || r <= 0.0 {
                                input_hook::set_yarn_hitbox(hitbox_slot(id), 0, 0, 0);
                            } else {
                                let lx = v.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0);
                                let ly = v.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0);
                                let cw = v.get("cw").and_then(|x| x.as_f64()).unwrap_or(1.0).max(1.0);
                                let ch = v.get("ch").and_then(|x| x.as_f64()).unwrap_or(1.0).max(1.0);
                                let sx = (current_bounds.w as f64) / cw;
                                let sy = (current_bounds.h as f64) / ch;
                                let px = current_bounds.x + (lx * sx).round() as i32;
                                let py = current_bounds.y + (ly * sy).round() as i32;
                                let pr = (r * sx.max(sy)).round().max(12.0) as i32;
                                input_hook::set_yarn_hitbox(hitbox_slot(id), px, py, pr);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::PanelIpc(body)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    match v.get("t").and_then(|x| x.as_str()) {
                        Some("getState") => push_panel_state(&panel_wv, &cats, scope),
                        Some("digit") => {
                            if let Some(d) = v.get("digit").and_then(|x| x.as_u64()) {
                                trigger_digit(d as u8, scope, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                            }
                        }
                        Some("update") => {
                            if let Some(patch) = v.get("patch") {
                                let mut toast: Option<String> = None;
                                if let Some(c) = patch.get("coat").and_then(|x| x.as_str()) {
                                    if let Some(found) = COATS.iter().find(|k| k.key == c) {
                                        toast = Some(format!("Đã đổi sang {}", found.label));
                                    }
                                } else if let Some(m) = patch.get("mode").and_then(|x| x.as_str()) {
                                    toast = Some(match m {
                                        "roam" => "Chế độ: Tự do đi dạo".to_string(),
                                        "sleep" => "Chế độ: Ngủ ngoan Zzz".to_string(),
                                        _ => "Chế độ: Chạy theo chuột".to_string(),
                                    });
                                } else if let Some(sc) = patch.get("scale").and_then(|x| x.as_f64()) {
                                    toast = Some(format!("Kích thước: {}%", (sc * 100.0).round()));
                                }
                                apply_patch(patch, toast, scope, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                            }
                        }
                        Some("monitor") => {
                            if let Some(idx) = v.get("index").and_then(|x| x.as_u64()) {
                                for cat in cats.iter_mut() {
                                    cat.settings.monitor_index = idx as usize;
                                }
                                config::save_settings(&data_dir, &cats[0].settings);
                                apply_bounds(&overlay_win, &overlay_wv, &cats[0].settings, &mut current_bounds, pet_ready, &log_path);
                                let msg = if idx == 0 {
                                    "Hiển thị trên tất cả màn hình".to_string()
                                } else {
                                    format!("Chuyển sang Màn hình {}", idx)
                                };
                                if pet_ready { eval_config(&overlay_wv, &cats[0], Some(&msg), false); }
                                push_panel_state(&panel_wv, &cats, scope);
                            }
                        }
                        Some("autostart") => {
                            if let Some(en) = v.get("enabled").and_then(|x| x.as_bool()) {
                                config::set_autostart_enabled(en);
                                if pet_ready {
                                    eval_action(&overlay_wv, "toast", Some(json!({
                                        "text": if en { "Đã bật khởi động cùng máy" } else { "Đã tắt khởi động cùng máy" }
                                    })), &[1]);
                                }
                                push_panel_state(&panel_wv, &cats, scope);
                            }
                        }
                        Some("hide") => show_panel_window(&panel_win, &panel_wv, false),
                        Some("extra") => add_cat(&mut cats, scope, &overlay_wv, &panel_win, &panel_wv, pet_ready),
                        Some("scope") => {
                            let id = v.get("cat").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                            scope = if cats.iter().any(|c| c.id == id) { id } else { 0 };
                            push_panel_state(&panel_wv, &cats, scope);
                        }
                        Some("remove") => {
                            let id = v.get("cat").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                            if id > 1 && cats.iter().any(|c| c.id == id) {
                                cats.retain(|c| c.id != id);
                                input_hook::set_yarn_hitbox(hitbox_slot(id), 0, 0, 0);
                                if pet_ready { eval_action(&overlay_wv, "remove", None, &[id]); }
                                scope = 0;
                                platform::position_quick_panel(&panel_win, panel_height(&cats));
                                push_panel_state(&panel_wv, &cats, scope);
                            }
                        }
                        Some("quit") => {
                            input_hook::stop();
                            *control_flow = ControlFlow::Exit;
                        }
                        _ => {}
                    }
                }
            }
            #[cfg(target_os = "windows")]
            Event::UserEvent(UserEvent::DisplayChanged) => {
                paw.invalidate();
                // Before "ready" the overlay is still hidden; the ready handler applies the bounds.
                if pet_ready {
                    apply_bounds(&overlay_win, &overlay_wv, &cats[0].settings, &mut current_bounds, true, &log_path);
                    push_panel_state(&panel_wv, &cats, scope);
                }
            }
            Event::UserEvent(UserEvent::TrayClick) => {
                if panel_win.is_visible() {
                    show_panel_window(&panel_win, &panel_wv, false);
                } else {
                    show_quick_panel(&panel_win, &panel_wv, &cats, scope, &mut panel_opened_at);
                }
            }
            Event::UserEvent(UserEvent::MenuAction(id)) => {
                if id == menu_ids.open_panel {
                    show_quick_panel(&panel_win, &panel_wv, &cats, scope, &mut panel_opened_at);
                } else if id == menu_ids.toss_yarn {
                    trigger_digit(5, 0, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                } else if id == menu_ids.next_coat {
                    trigger_digit(6, 0, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                } else if id == menu_ids.next_mode {
                    trigger_digit(7, 0, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                } else if id == menu_ids.toggle_vis {
                    trigger_digit(9, 0, &mut cats, scope, &tray, &mut menu_ids, &overlay_wv, &panel_wv, pet_ready);
                } else if id == menu_ids.spawn_extra {
                    add_cat(&mut cats, scope, &overlay_wv, &panel_win, &panel_wv, pet_ready);
                } else if id == menu_ids.quit {
                    input_hook::stop();
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::LoopDestroyed => {
                #[cfg(target_os = "windows")]
                paw_cursor::restore();
                return;
            }
            _ => {}
        }

        #[cfg(target_os = "windows")]
        if pet_ready && *control_flow != ControlFlow::Exit {
            if paw_due {
                paw_next = sync_paw(&mut paw, &cats[0].settings);
            }
            if let Some(at) = paw_next {
                *control_flow = ControlFlow::WaitUntil(at);
            }
        }
    });
}
