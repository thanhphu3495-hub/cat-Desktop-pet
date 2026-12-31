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
    CoatInfo { key: "kitsune", label: "Twin-Tail Kitsune (3D)" },
    CoatInfo { key: "mochi", label: "Scottish Fold Mochi (3D)" },
    CoatInfo { key: "calico", label: "Bobtail Calico (3D)" },
    CoatInfo { key: "ragdoll", label: "Fluffy Ragdoll (3D)" },
    CoatInfo { key: "shorthair", label: "Chubby Shorthair (3D)" },
    CoatInfo { key: "galaxy", label: "Starlight Galaxy (3D)" },
    CoatInfo { key: "black", label: "Black (Classic)" },
    CoatInfo { key: "orange", label: "Orange Tabby (Classic)" },
    CoatInfo { key: "white", label: "Snow White (Classic)" },
    CoatInfo { key: "grey", label: "Smoke Grey (Classic)" },
    CoatInfo { key: "cream", label: "Cream (Classic)" },
    CoatInfo { key: "tuxedo", label: "Tuxedo (Classic)" },
];

pub const MODES: &[&str] = &["follow", "roam", "sleep"];
/// Extra cats beyond the main one; each redraws with the shared overlay, so this bounds the cost.
pub const MAX_EXTRA_CATS: usize = 7;

/// Modes an extra cat can have: only the main cat follows the cursor.
pub const EXTRA_MODES: &[&str] = &["roam", "sleep"];

/// One extra cat. Older settings stored just the coat name, which still loads (roaming, main cat's size).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ExtraCatRepr")]
pub struct ExtraCat {
    pub coat: String,
    pub mode: String,
    /// 0 = the main cat's size (replaced with the real size when settings load or change).
    pub scale: f64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ExtraCatRepr {
    Coat(String),
    Full {
        coat: String,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        scale: f64,
    },
}

impl From<ExtraCatRepr> for ExtraCat {
    fn from(r: ExtraCatRepr) -> Self {
        match r {
            ExtraCatRepr::Coat(coat) => ExtraCat { coat, mode: String::new(), scale: 0.0 },
            ExtraCatRepr::Full { coat, mode, scale } => ExtraCat { coat, mode, scale },
        }
    }
}

impl ExtraCat {
    /// None for an unknown coat; a bad mode becomes roam, a bad size the main cat's.
    fn validated(mut self, main_scale: f64) -> Option<Self> {
        if !COATS.iter().any(|c| c.key == self.coat) {
            return None;
        }
        if !EXTRA_MODES.contains(&self.mode.as_str()) {
            self.mode = "roam".to_string();
        }
        if !(self.scale > 0.2 && self.scale <= 3.0) {
            self.scale = main_scale;
        }
        Some(self)
    }
}

impl Settings {
    /// The extra-cat list with one more roaming cat, in the first coat no cat wears yet. None when full.
    pub fn with_extra_cat(&self) -> Option<Vec<ExtraCat>> {
        if self.extra_cats.len() >= MAX_EXTRA_CATS {
            return None;
        }
        let taken = |k: &str| k == self.coat || self.extra_cats.iter().any(|c| c.coat == k);
        let pick = COATS.iter().map(|c| c.key).find(|k| !taken(k))
            .unwrap_or(COATS[self.extra_cats.len() % COATS.len()].key);
        let mut list = self.extra_cats.clone();
        list.push(ExtraCat { coat: pick.to_string(), mode: "roam".to_string(), scale: self.scale });
        Some(list)
    }

    /// Fill in what older settings files left out of the extra cats.
    pub fn normalize_extra_cats(&mut self) {
        let main_scale = self.scale;
        self.extra_cats = std::mem::take(&mut self.extra_cats).into_iter()
            .filter_map(|c| c.validated(main_scale))
            .take(MAX_EXTRA_CATS)
            .collect();
    }
}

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
    /// Frame cap for drawing the cat; 0 = every display refresh.
    pub max_fps: u32,
    /// Linux/Wayland: GTK4 renderer for the overlay process ("gl", "vulkan"; "" = GTK's default).
    /// Read at startup only.
    pub renderer: String,
    /// Linux "All monitors" mode: [x, y, w, h] of the monitor the cat was last on; it starts there.
    pub last_monitor: Vec<i32>,
    /// The extra cats sharing the overlay with the main cat, each with its own coat, mode and size.
    pub extra_cats: Vec<ExtraCat>,
    pub visible: bool,
    pub cursor_offset: f64,
    pub monitor_index: usize,
    pub hotkeys_enabled: bool,
    pub hotkey_modifier: String,
    /// cat (default) or vrm: VRM crawling on all fours, model read from data/vrm.
    pub pet_kind: String,
    pub vrm_model: String,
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
            max_fps: 30,
            renderer: String::new(),
            last_monitor: Vec::new(),
            extra_cats: Vec::new(),
            visible: true,
            cursor_offset: 22.0,
            monitor_index: 0, // 0 = All monitors (cross-screen)
            hotkeys_enabled: true,
            hotkey_modifier: "ctrl".to_string(),
            pet_kind: "cat".to_string(),
            vrm_model: String::new(),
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
            if let Some(v) = obj.get("maxFps").and_then(|x| x.as_u64()) {
                if v == 0 || (10..=240).contains(&v) { self.max_fps = v as u32; }
            }
            if let Some(v) = obj.get("renderer").and_then(|x| x.as_str()) {
                if v.is_empty() || v == "gl" || v == "vulkan" { self.renderer = v.to_string(); }
            }
            if let Some(list) = obj.get("extraCats").and_then(|x| x.as_array()) {
                self.extra_cats = list.iter()
                    .filter_map(|x| serde_json::from_value::<ExtraCat>(x.clone()).ok())
                    .filter_map(|c| c.validated(self.scale))
                    .take(MAX_EXTRA_CATS)
                    .collect();
            }
            if let Some(v) = obj.get("visible").and_then(|x| x.as_bool()) { self.visible = v; }
            if let Some(v) = obj.get("cursorOffset").and_then(|x| x.as_f64()) { self.cursor_offset = v.clamp(0.0, 80.0); }
            if let Some(v) = obj.get("monitorIndex").and_then(|x| x.as_u64()) { self.monitor_index = v as usize; }
            if let Some(v) = obj.get("hotkeysEnabled").and_then(|x| x.as_bool()) { self.hotkeys_enabled = v; }
            if let Some(v) = obj.get("hotkeyModifier").and_then(|x| x.as_str()) {
                if v == "ctrl" || v == "ctrl_alt" { self.hotkey_modifier = v.to_string(); }
            }
            if let Some(v) = obj.get("petKind").and_then(|x| x.as_str()) {
                if v == "cat" || v == "vrm" { self.pet_kind = v.to_string(); }
            }
            if let Some(v) = obj.get("vrmModel").and_then(|x| x.as_str()) {
                // plain .vrm file names only (blocks path traversal)
                if v.is_empty() || (v.to_lowercase().ends_with(".vrm") && !v.contains('/') && !v.contains('\\') && !v.contains("..")) { self.vrm_model = v.to_string(); }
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

    #[cfg(target_os = "linux")]
    {
        let base = std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".local/share"));
        let dir = base.join("CatCursorPet");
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

/// Names of the .vrm files the user dropped into <data dir>/vrm (sorted).
pub fn list_vrm_models() -> Vec<String> {
    let dir = resolve_data_dir().join("vrm");
    let mut out: Vec<String> = fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_lowercase().ends_with(".vrm"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

pub fn load_settings(data_dir: &Path) -> Settings {
    let path = data_dir.join("settings.json");
    if let Ok(text) = fs::read_to_string(&path) {
        // Windows editors/PowerShell often prepend a UTF-8 BOM, which serde_json rejects.
        let text = text.trim_start_matches('\u{feff}').to_string();
        if let Ok(mut s) = serde_json::from_str::<Settings>(&text) {
            s.normalize_extra_cats();
            return s;
        }
    }
    Settings::default()
}

pub fn save_settings(data_dir: &Path, settings: &Settings, allow_multi: bool) {
    if allow_multi {
        return;
    }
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

// ========================================================================= Linux XDG Auto-Start
#[cfg(target_os = "linux")]
fn autostart_desktop_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config"));
    base.join("autostart").join("cat-cursor-pet.desktop")
}

#[cfg(target_os = "linux")]
pub fn get_autostart_enabled() -> bool {
    autostart_desktop_path().exists()
}

#[cfg(target_os = "linux")]
pub fn set_autostart_enabled(enable: bool) -> bool {
    let path = autostart_desktop_path();
    if !enable {
        let _ = fs::remove_file(&path);
        return true;
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Cat Cursor Pet\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    fs::write(&path, entry).is_ok()
}
