//! Persistent settings, breed catalog, writable data directory, and cross-platform Auto-Start
//! (Windows Registry HKCU\...\Run + macOS ~/Library/LaunchAgents/com.eni.catcursorpet.plist).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub struct CoatInfo {
    pub key: &'static str,
    pub label: &'static str,
}

pub const COATS: &[CoatInfo] = &[
    CoatInfo { key: "kitsune", label: "Hồ Ly Song Đuôi (3D Mới)" },
    CoatInfo { key: "mochi", label: "Mochi Tai Cụp (3D Mới)" },
    CoatInfo { key: "calico", label: "Tam Thể Đuôi Cụt (3D Mới)" },
    CoatInfo { key: "ragdoll", label: "Ragdoll Bờm Bông (3D Mới)" },
    CoatInfo { key: "shorthair", label: "Anh Lông Ngắn Béo (3D Mới)" },
    CoatInfo { key: "galaxy", label: "Đêm Sao Tai Dài (3D Mới)" },
    CoatInfo { key: "black", label: "Mèo Đen (Gốc)" },
    CoatInfo { key: "orange", label: "Mèo Cam Vằn (Gốc)" },
    CoatInfo { key: "white", label: "Mèo Trắng Tuyết (Gốc)" },
    CoatInfo { key: "grey", label: "Mèo Xám Khói (Gốc)" },
    CoatInfo { key: "cream", label: "Mèo Kem Sữa (Gốc)" },
    CoatInfo { key: "tuxedo", label: "Quý Tộc Tuxedo (Gốc)" },
];

pub const QUALITIES: &[&str] = &["saver", "balanced", "smooth"];

pub const MODES: &[&str] = &["follow", "roam", "sleep"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub coat: String,
    pub scale: f64,
    pub sound: bool,
    pub sound_volume: f64,
    pub yarn_enabled: bool,
    pub mode: String,
    pub react_clicks: bool,
    pub react_scroll: bool,
    pub react_shake: bool,
    pub click_ripples: bool,
    pub show_outline: bool,
    pub show_shadow: bool,
    pub show_bones: bool,
    pub visible: bool,
    pub cursor_offset: f64,
    pub monitor_index: usize,
    pub hotkeys_enabled: bool,
    pub hotkey_modifier: String,
    pub paw_cursor: bool,
    pub quality: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            coat: "kitsune".to_string(),
            scale: 0.85,
            sound: true,
            sound_volume: 0.75,
            yarn_enabled: true,
            mode: "follow".to_string(),
            react_clicks: true,
            react_scroll: true,
            react_shake: true,
            click_ripples: false,
            show_outline: false,
            show_shadow: false,
            show_bones: false,
            visible: true,
            cursor_offset: 22.0,
            monitor_index: 0, // 0 = All monitors (cross-screen)
            hotkeys_enabled: true,
            hotkey_modifier: "ctrl".to_string(),
            paw_cursor: true,
            quality: "balanced".to_string(),
        }
    }
}

impl Settings {
    pub fn apply_patch(&mut self, patch: &serde_json::Value) {
        if let Some(obj) = patch.as_object() {
            if let Some(v) = obj.get("coat").and_then(|x| x.as_str()) {
                if COATS.iter().any(|c| c.key == v) {
                    self.coat = v.to_string();
                }
            }
            if let Some(v) = obj.get("scale").and_then(|x| x.as_f64()) {
                if v > 0.2 && v <= 3.0 {
                    self.scale = v;
                }
            }
            if let Some(v) = obj.get("sound").and_then(|x| x.as_bool()) { self.sound = v; }
            if let Some(v) = obj.get("soundVolume").and_then(|x| x.as_f64()) { self.sound_volume = v.clamp(0.0, 1.0); }
            if let Some(v) = obj.get("yarnEnabled").and_then(|x| x.as_bool()) { self.yarn_enabled = v; }
            if let Some(v) = obj.get("mode").and_then(|x| x.as_str()) {
                if MODES.contains(&v) { self.mode = v.to_string(); }
            }
            if let Some(v) = obj.get("reactClicks").and_then(|x| x.as_bool()) { self.react_clicks = v; }
            if let Some(v) = obj.get("reactScroll").and_then(|x| x.as_bool()) { self.react_scroll = v; }
            if let Some(v) = obj.get("reactShake").and_then(|x| x.as_bool()) { self.react_shake = v; }
            if let Some(v) = obj.get("clickRipples").and_then(|x| x.as_bool()) { self.click_ripples = v; }
            if let Some(v) = obj.get("showOutline").and_then(|x| x.as_bool()) { self.show_outline = v; }
            if let Some(v) = obj.get("showShadow").and_then(|x| x.as_bool()) { self.show_shadow = v; }
            if let Some(v) = obj.get("showBones").and_then(|x| x.as_bool()) { self.show_bones = v; }
            if let Some(v) = obj.get("visible").and_then(|x| x.as_bool()) { self.visible = v; }
            if let Some(v) = obj.get("cursorOffset").and_then(|x| x.as_f64()) { self.cursor_offset = v.clamp(0.0, 80.0); }
            if let Some(v) = obj.get("monitorIndex").and_then(|x| x.as_u64()) { self.monitor_index = v as usize; }
            if let Some(v) = obj.get("hotkeysEnabled").and_then(|x| x.as_bool()) { self.hotkeys_enabled = v; }
            if let Some(v) = obj.get("pawCursor").and_then(|x| x.as_bool()) { self.paw_cursor = v; }
            if let Some(v) = obj.get("quality").and_then(|x| x.as_str()) {
                if QUALITIES.contains(&v) { self.quality = v.to_string(); }
            }
            if let Some(v) = obj.get("hotkeyModifier").and_then(|x| x.as_str()) {
                if v == "ctrl" || v == "ctrl_alt" { self.hotkey_modifier = v.to_string(); }
            }
        }
    }
}

pub fn resolve_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let dir = PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("CatCursorPet");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join("data");
                if fs::create_dir_all(&candidate).is_ok() {
                    let probe = candidate.join(".wtest");
                    if fs::write(&probe, b"1").is_ok() {
                        let _ = fs::remove_file(&probe);
                        return candidate;
                    }
                }
            }
        }
        let fallback = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("CatCursorPet");
        let _ = fs::create_dir_all(&fallback);
        fallback
    }
}

pub fn load_settings(data_dir: &Path) -> Settings {
    let path = data_dir.join("settings.json");
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(s) = serde_json::from_str::<Settings>(&text) {
            return s;
        }
    }
    Settings::default()
}

pub fn save_settings(data_dir: &Path, settings: &Settings) {
    let path = data_dir.join("settings.json");
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, json);
    }
}

// ========================================================================= Windows Auto-Start
#[cfg(target_os = "windows")]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE: &str = "CatCursorPet";

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
pub fn get_autostart_enabled() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let subkey = to_wide(RUN_SUBKEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val = to_wide(RUN_VALUE);
        let mut typ: u32 = 0;
        let mut len: u32 = 0;
        let ok = RegQueryValueExW(
            hkey,
            val.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut len,
        ) == 0 && len > 2;
        RegCloseKey(hkey);
        ok
    }
}

#[cfg(target_os = "windows")]
pub fn set_autostart_enabled(enable: bool) -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let subkey = to_wide(RUN_SUBKEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
            return false;
        }
        let val = to_wide(RUN_VALUE);
        let ok = if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let w = to_wide(&cmd);
                RegSetValueExW(
                    hkey,
                    val.as_ptr(),
                    0,
                    REG_SZ,
                    w.as_ptr() as *const u8,
                    (w.len() * 2) as u32,
                ) == 0
            } else {
                false
            }
        } else {
            let r = RegDeleteValueW(hkey, val.as_ptr());
            r == 0 || r == 2
        };
        RegCloseKey(hkey);
        ok
    }
}

// ========================================================================= macOS LaunchAgent Auto-Start
#[cfg(target_os = "macos")]
fn launch_agent_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join("com.eni.catcursorpet.plist")
}

#[cfg(target_os = "macos")]
pub fn get_autostart_enabled() -> bool {
    launch_agent_path().exists()
}

#[cfg(target_os = "macos")]
pub fn set_autostart_enabled(enable: bool) -> bool {
    let plist_path = launch_agent_path();
    if !enable {
        let _ = fs::remove_file(&plist_path);
        return true;
    }
    if let Some(parent) = plist_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.eni.catcursorpet</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#,
        exe.display()
    );
    fs::write(&plist_path, plist).is_ok()
}
