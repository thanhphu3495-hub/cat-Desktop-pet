//! Cat-paw mouse pointer. The paw is drawn in code at the size the monitor needs, in the colours of
//! the main cat, and replaces the Windows arrow and link pointers while the cat is visible. It slaps on a
//! click and closes while dragging.

use std::time::{Duration, Instant};

/// Paw pointer image: straight-alpha RGBA rows from the top, plus the hotspot at the fingertip.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub struct PawImage {
    pub size: usize,
    pub rgba: Vec<u8>,
    pub hotspot: (u16, u16),
}

type Rgb = [f64; 3];

/// (fur, pads) for each coat
fn colors(coat: &str) -> (Rgb, Rgb) {
    let (fur, pads) = match coat {
        "kitsune" => (0xFFFDF8, 0xF29A94),
        "mochi" => (0xFFF2EE, 0xF7A8BA),
        "calico" => (0xFCF9F2, 0xF5AEB8),
        "ragdoll" => (0xFBF7F0, 0xE2B4B8),
        "shorthair" => (0x7D8B9E, 0xD6A4AE),
        "galaxy" => (0x1B1D3B, 0xA87CE0),
        "orange" => (0xEE8E35, 0xFFD9C2),
        "white" => (0xF7F7F5, 0xF5AEB8),
        "grey" => (0x6E7480, 0xE0A9B2),
        "cream" => (0xF3DFC1, 0xE59A8C),
        "tuxedo" => (0x1E2028, 0xD69CA6),
        _ => (0x1C1C21, 0xD69CA6),
    };
    let rgb = |c: u32| [(c >> 16 & 255) as f64, (c >> 8 & 255) as f64, (c & 255) as f64];
    (rgb(fur), rgb(pads))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pose {
    /// Relaxed hand
    Open,
    /// Over links: toes spread, claws out
    Link,
    /// Slapping down on a click
    Tap,
    /// Closed around whatever is being dragged
    Grip,
}

/// Side of the drawing at 100% scale, in pixels.
const BOX: f64 = 36.0;

/// Draw the hand for a monitor scale. The fingertip stays on the hotspot in every pose.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn draw(coat: &str, scale: f64, pose: Pose) -> PawImage {
    const RIM: Rgb = [58.0, 38.0, 38.0];
    const HALO: Rgb = [255.0, 255.0, 255.0];
    const CLAW: Rgb = [255.0, 250.0, 235.0];
    const SAMPLES: usize = 4;
    const TIP: f64 = 7.0; // the fingertip is at (TIP, TIP)

    let (fur, pads) = colors(coat);
    let size = (BOX * scale).round() as usize;
    // (hand size, toe angle, toe distance, toe radius); the hand points up-left like the arrow it replaces
    let (k, spread, reach, toe_r) = match pose {
        Pose::Open => (1.0, 47.0, 8.6, 4.2),
        Pose::Link => (1.0, 55.0, 8.6, 4.2),
        Pose::Tap => (0.86, 58.0, 9.0, 4.4),
        Pose::Grip => (0.94, 52.0, 6.6, 3.9),
    };
    let palm = if pose == Pose::Grip { 7.4 } else { 8.3 };
    // Creases have to show on dark fur too
    let dark = fur.iter().sum::<f64>() < 240.0;
    let crease = if dark { fur.map(|v| v + (255.0 - v) * 0.5) } else { RIM };
    let tip_dist = (reach + toe_r) * k;
    let c = TIP + tip_dist * std::f64::consts::FRAC_1_SQRT_2;
    let at = |angle: f64, dist: f64| {
        let a = (225.0 + angle).to_radians();
        (c + a.cos() * dist * k, c + a.sin() * dist * k)
    };
    let toes = [at(-spread, reach - 0.6), at(0.0, reach), at(spread, reach - 0.6)];
    let claws = [at(-spread, reach + 4.2), at(0.0, reach + 4.8), at(spread, reach + 4.2)];
    let pad = [at(180.0, 2.6), at(-125.0, 3.4), at(125.0, 3.4), at(0.0, 0.2)];

    let circle = |p: (f64, f64), c: (f64, f64), r: f64| (p.0 - c.0).hypot(p.1 - c.1) - r;
    let capsule = |p: (f64, f64), a: (f64, f64), b: (f64, f64), r: f64| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t) - r
    };
    let color_at = |p: (f64, f64)| -> Option<Rgb> {
        let mut d = circle(p, (c, c), palm * k);
        for t in toes {
            d = d.min(circle(p, t, toe_r * k));
        }
        if d < 0.0 {
            if pose == Pose::Grip {
                // Curled toes: a crease around them and between neighbours, the pads are hidden inside the fist
                let mut t = toes.map(|t| circle(p, t, toe_r * k));
                t.sort_by(f64::total_cmp);
                let on_crease = t[0].abs() < 0.55 || (t[1] < 0.0 && t[1] - t[0] < 0.8);
                return Some(if on_crease { crease } else { fur });
            }
            let on_pad = pad.iter().any(|q| circle(p, *q, 2.7 * k) < 0.0)
                || toes.iter().any(|t| circle(p, *t, 2.1 * k) < 0.0);
            return Some(if on_pad { pads } else { fur });
        }
        if pose == Pose::Link && (0..3).any(|i| capsule(p, toes[i], claws[i], 0.8) < 0.0) {
            return Some(CLAW);
        }
        if d < 1.2 {
            return Some(RIM);
        }
        if d < 1.9 {
            return Some(HALO);
        }
        if pose == Pose::Tap {
            // Impact marks around the fingers
            let near = [-76.0, -28.0, 28.0, 76.0]
                .iter()
                .map(|a| capsule(p, at(*a, reach + 7.2), at(*a, reach + 9.6), 0.0))
                .fold(f64::MAX, f64::min);
            if near < 0.8 {
                return Some(RIM);
            }
            if near < 1.5 {
                return Some(HALO);
            }
        }
        None
    };

    let unit = BOX / size as f64;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0; 3];
            let mut hits = 0.0;
            for s in 0..SAMPLES * SAMPLES {
                let sx = x as f64 + ((s % SAMPLES) as f64 + 0.5) / SAMPLES as f64;
                let sy = y as f64 + ((s / SAMPLES) as f64 + 0.5) / SAMPLES as f64;
                if let Some(c) = color_at((sx * unit, sy * unit)) {
                    hits += 1.0;
                    for i in 0..3 {
                        sum[i] += c[i];
                    }
                }
            }
            for v in sum {
                rgba.push(if hits > 0.0 { (v / hits).round() as u8 } else { 0 });
            }
            rgba.push((hits * 255.0 / (SAMPLES * SAMPLES) as f64).round() as u8);
        }
    }
    PawImage {
        size,
        rgba,
        hotspot: ((TIP / unit) as u16, (TIP / unit) as u16),
    }
}

/// Which pose the mouse buttons call for. Kept apart from the Windows calls so that it only needs a clock.
#[derive(Default)]
pub struct Buttons {
    down_at: Option<Instant>,        // last press, forgotten once the slap has been shown
    held: Option<(Instant, i32, i32)>, // left button: since when and where
    dragged: bool,
}

impl Buttons {
    const SLAP: Duration = Duration::from_millis(130);
    const HOLD: Duration = Duration::from_millis(220);
    const DRAG_PX: i32 = 6;

    pub fn press(&mut self, left: bool, x: i32, y: i32, now: Instant) {
        self.down_at = Some(now);
        if left {
            self.held = Some((now, x, y));
            self.dragged = false;
        }
    }

    pub fn release(&mut self, left: bool) {
        if left {
            self.held = None;
        }
    }

    pub fn moved(&mut self, x: i32, y: i32) {
        if let Some((_, x0, y0)) = self.held {
            self.dragged |= (x - x0).abs().max((y - y0).abs()) >= Self::DRAG_PX;
        }
    }

    /// Current pose (`Open` stands for "no button"), and when it changes by itself.
    pub fn pose(&self, now: Instant) -> (Pose, Option<Instant>) {
        if let Some((since, _, _)) = self.held {
            let grip_at = since + Self::HOLD;
            return if self.dragged || now >= grip_at { (Pose::Grip, None) } else { (Pose::Tap, Some(grip_at)) };
        }
        match self.down_at.map(|t| t + Self::SLAP) {
            Some(end) if now < end => (Pose::Tap, Some(end)),
            _ => (Pose::Open, None),
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::PawCursor;
#[cfg(target_os = "windows")]
pub use imp::restore;

#[cfg(target_os = "windows")]
mod imp {
    use super::{draw, Buttons, PawImage, Pose};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyCursor, SetSystemCursor, SystemParametersInfoW,
        LR_DEFAULTCOLOR, OCR_HAND, OCR_NORMAL, SPI_SETCURSORS, SYSTEM_CURSOR_ID,
    };

    /// Reload the pointers of the user's own cursor scheme.
    pub fn restore() {
        unsafe {
            SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), 0);
        }
    }

    /// Cursor resource layout: hotspot, BITMAPINFOHEADER, BGRA rows from the bottom, 1-bit AND mask.
    fn resource(img: &PawImage) -> Vec<u8> {
        let n = img.size;
        let mask_row = n.div_ceil(32) * 4;
        let mut res: Vec<u8> = Vec::with_capacity(44 + n * n * 4 + mask_row * n);
        res.extend(img.hotspot.0.to_le_bytes());
        res.extend(img.hotspot.1.to_le_bytes());
        res.extend(40u32.to_le_bytes());
        res.extend((n as i32).to_le_bytes());
        res.extend((n as i32 * 2).to_le_bytes()); // colour rows + mask rows
        res.extend(1u16.to_le_bytes());
        res.extend(32u16.to_le_bytes());
        res.extend([0u8; 24]);
        for row in img.rgba.chunks_exact(n * 4).rev() {
            for p in row.chunks_exact(4) {
                res.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        for row in img.rgba.chunks_exact(n * 4).rev() {
            let mut bits = vec![0u8; mask_row];
            for (x, p) in row.chunks_exact(4).enumerate() {
                if p[3] == 0 {
                    bits[x / 8] |= 0x80 >> (x % 8);
                }
            }
            res.extend(bits);
        }
        res
    }

    /// The four poses for one coat and monitor DPI, ready to be loaded.
    struct Poses {
        coat: String,
        dpi: u32,
        images: [(Pose, Vec<u8>); 4],
    }

    #[derive(Default)]
    pub struct PawCursor {
        pub buttons: Buttons,
        poses: Option<Poses>,
        shown: Option<Pose>,
    }

    impl PawCursor {
        /// Show the hand in the colours of `coat`, or the user's own pointers for `None`.
        /// Cheap when nothing changed. Returns when it must run again for the pose to change.
        pub fn sync(&mut self, coat: Option<&str>, x: i32, y: i32) -> Option<Instant> {
            let Some(coat) = coat else {
                if self.shown.take().is_some() {
                    restore();
                }
                return None;
            };
            let (mut dpi, mut dpi_y) = (96u32, 96u32);
            unsafe {
                let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
                GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            }
            if !self.poses.as_ref().is_some_and(|p| p.coat == coat && p.dpi == dpi) {
                let scale = (dpi as f64 / 96.0).clamp(1.0, 5.0);
                let images = [Pose::Open, Pose::Link, Pose::Tap, Pose::Grip]
                    .map(|pose| (pose, resource(&draw(coat, scale, pose))));
                self.poses = Some(Poses { coat: coat.to_string(), dpi, images });
                self.shown = None;
            }
            let (pose, next) = self.buttons.pose(Instant::now());
            if self.shown != Some(pose) {
                let link = if pose == Pose::Open { Pose::Link } else { pose };
                self.load(pose, OCR_NORMAL);
                self.load(link, OCR_HAND);
                self.shown = Some(pose);
            }
            next
        }

        fn load(&self, pose: Pose, id: SYSTEM_CURSOR_ID) {
            let Some((_, res)) = self.poses.iter().flat_map(|p| &p.images).find(|(p, _)| *p == pose) else { return };
            unsafe {
                let cursor = CreateIconFromResourceEx(res.as_ptr(), res.len() as u32, 0, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR);
                // On success the system owns the cursor and destroys it.
                if !cursor.is_null() && SetSystemCursor(cursor, id) == 0 {
                    DestroyCursor(cursor);
                }
            }
        }

        /// Windows may have reloaded its pointers (display change): load the hand again on the next `sync`.
        pub fn invalidate(&mut self) {
            self.poses = None;
        }
    }
}
