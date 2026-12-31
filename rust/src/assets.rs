//! Embedded web assets & tray icons compiled directly into the single Rust binary.
//! Injects synchronous IPC shims into HTML <head> for both Windows WebView2 and macOS WKWebView.

use std::borrow::Cow;

pub struct Asset {
    pub mime: &'static str,
    pub data: Cow<'static, [u8]>,
}

const PET_SHIM_TAG: &str = r#"<script>
(function() {
  const fastCbs = [];
  const cfgCbs = [];
  const actCbs = [];
  const post = (obj) => {
    const s = JSON.stringify(obj);
    if (window.ipc && window.ipc.postMessage) window.ipc.postMessage(s);
    else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.ipc) window.webkit.messageHandlers.ipc.postMessage(s);
    else if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(s);
  };
  window.__petFast = (s) => { for (const f of fastCbs) f(s); };
  window.__petConfig = (p) => { for (const f of cfgCbs) f(p); };
  window.__petAction = (p) => { for (const f of actCbs) f(p); };
  window.petAPI = {
    onFastMessage: (cb) => fastCbs.push(cb),
    onConfig: (cb) => cfgCbs.push(cb),
    onAction: (cb) => actCbs.push(cb),
    sendReady: () => post({ t: 'ready' }),
    log: (msg) => post({ t: 'log', msg: String(msg) }),
    // balls: [[x, y, r], ...], one per cat's yarn (x/y/r: the first, for older hosts).
    updateYarnHitbox: (x, y, r, balls) => post({
      t: 'yarn', x, y, r, balls: balls || [[x, y, r]], cw: window.innerWidth || 1, ch: window.innerHeight || 1
    }),
  };
})();
</script>"#;

const PANEL_SHIM_TAG: &str = r#"<script>
(function() {
  const stateCbs = [];
  let lastState = null;
  let pendingResolves = [];
  const post = (obj) => {
    const s = JSON.stringify(obj);
    if (window.ipc && window.ipc.postMessage) window.ipc.postMessage(s);
    else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.ipc) window.webkit.messageHandlers.ipc.postMessage(s);
    else if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(s);
  };
  window.__panelState = (st) => {
    lastState = st;
    for (const f of stateCbs) { try { f(st); } catch (_) {} }
    while (pendingResolves.length) { try { pendingResolves.shift()(st); } catch (_) {} }
  };
  window.panelAPI = {
    onState: (cb) => {
      stateCbs.push(cb);
      if (lastState) { try { cb(lastState); } catch (_) {} }
    },
    getState: () => new Promise((resolve) => {
      if (lastState) { resolve(lastState); return; }
      pendingResolves.push(resolve);
      post({ t: 'getState' });
    }),
    triggerDigit: (digit) => post({ t: 'digit', digit }),
    updateConfig: (patch) => post({ t: 'update', patch }),
    selectMonitor: (index) => post({ t: 'monitor', index }),
    setAutoStart: (enabled) => post({ t: 'autostart', enabled }),
    hidePanel: () => post({ t: 'hide' }),
    spawnExtra: () => post({ t: 'extra' }),
    clearExtra: () => post({ t: 'clearExtra' }),
    quitApp: () => post({ t: 'quit' }),
  };
  const metrics = () => post({ t: 'metrics', w: window.innerWidth, h: window.innerHeight, dpr: window.devicePixelRatio || 1 });
  window.addEventListener('resize', metrics);
  window.addEventListener('DOMContentLoaded', metrics);
})();
</script>"#;

/// Linux: the overlay's input region is the yarn ball, so the page receives REAL pointer events there
/// (instead of a swallowing OS hook). Forward them in the same "d:/u:/m:/w:" format the host uses,
/// with flag 2 = direct hit on the yarn. Coordinates are made global with the last "b:" bounds.
#[cfg(target_os = "linux")]
const LINUX_INPUT_SHIM_TAG: &str = r#"<script>
(function() {
  let bx = 0, by = 0, held = 0;
  const fast = window.__petFast;

  window.__petFast = (s) => {
    if (s.charCodeAt(0) === 98) { const p = s.slice(2).split(','); bx = +p[0] || 0; by = +p[1] || 0; }
    fast(s);
  };
  const btn = (e) => (e.button === 2 ? 1 : e.button === 1 ? 2 : 0);
  const gx = (e) => Math.round(e.clientX + bx), gy = (e) => Math.round(e.clientY + by);
  window.addEventListener('mousedown', (e) => { held++; fast('d:' + btn(e) + ',' + gx(e) + ',' + gy(e) + ',2'); e.preventDefault(); }, true);
  window.addEventListener('mouseup', (e) => { held = Math.max(0, held - 1); fast('u:' + btn(e) + ',' + gx(e) + ',' + gy(e)); }, true);
  window.addEventListener('mousemove', (e) => { if (held) fast('m:' + gx(e) + ',' + gy(e)); }, true);
  window.addEventListener('wheel', (e) => { fast('w:' + Math.round(e.deltaX) + ',' + Math.round(e.deltaY)); e.preventDefault(); }, { capture: true, passive: false });
  window.addEventListener('contextmenu', (e) => e.preventDefault(), true);
})();
</script>"#;

fn inject_into_head(raw_html: &str, shim: &str) -> Vec<u8> {
    if let Some(pos) = raw_html.find("<head>") {
        let idx = pos + "<head>".len();
        let mut out = String::with_capacity(raw_html.len() + shim.len() + 2);
        out.push_str(&raw_html[..idx]);
        out.push('\n');
        out.push_str(shim);
        out.push_str(&raw_html[idx..]);
        out.into_bytes()
    } else {
        format!("{}\n{}", shim, raw_html).into_bytes()
    }
}

pub fn get_web_asset(path: &str) -> Option<Asset> {
    let clean = path.trim_start_matches('/');
    match clean {
        "" | "index.html" => {
            let html = include_str!("../../www/index.html");
            Some(Asset {
                mime: "text/html; charset=utf-8",
                #[cfg(not(target_os = "linux"))]
                data: Cow::Owned(inject_into_head(html, PET_SHIM_TAG)),
                #[cfg(target_os = "linux")]
                data: Cow::Owned(inject_into_head(html, &format!("{}\n{}", PET_SHIM_TAG, LINUX_INPUT_SHIM_TAG))),
            })
        }
        "panel.html" => {
            let html = include_str!("../../electron/panel.html");
            Some(Asset {
                mime: "text/html; charset=utf-8",
                data: Cow::Owned(inject_into_head(html, PANEL_SHIM_TAG)),
            })
        }
        "pet-social.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/pet-social.js")),
        }),
        "pet-app.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/pet-app.js")),
        }),
        "vrm-pet.bundle.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/vrm-pet.bundle.js")),
        }),
        "engine/pose.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/engine/pose.js")),
        }),
        "engine/rig.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/engine/rig.js")),
        }),
        "engine/clips.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/engine/clips.js")),
        }),
        "engine/controller.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/engine/controller.js")),
        }),
        "engine/sounds.js" => Some(Asset {
            mime: "application/javascript; charset=utf-8",
            data: Cow::Borrowed(include_bytes!("../../www/engine/sounds.js")),
        }),
        _ => None,
    }
}

pub fn get_tray_icon_png(coat: &str) -> &'static [u8] {
    match coat {
        "kitsune" => include_bytes!("../../electron/cat-icon-kitsune.png"),
        "mochi" => include_bytes!("../../electron/cat-icon-mochi.png"),
        "calico" => include_bytes!("../../electron/cat-icon-calico.png"),
        "ragdoll" => include_bytes!("../../electron/cat-icon-ragdoll.png"),
        "shorthair" => include_bytes!("../../electron/cat-icon-shorthair.png"),
        "galaxy" => include_bytes!("../../electron/cat-icon-galaxy.png"),
        "orange" => include_bytes!("../../electron/cat-icon-orange.png"),
        "white" => include_bytes!("../../electron/cat-icon-white.png"),
        "grey" => include_bytes!("../../electron/cat-icon-grey.png"),
        "cream" => include_bytes!("../../electron/cat-icon-cream.png"),
        "tuxedo" => include_bytes!("../../electron/cat-icon-tuxedo.png"),
        _ => include_bytes!("../../electron/cat-icon-black.png"),
    }
}

/// Decode an embedded PNG into (rgba, width, height) for tray-icon.
pub fn decode_png_rgba(png_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(png_bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((rgba, info.width, info.height))
}
