//! Cat Cursor Pet overlay for Linux/Wayland: shows the cat page full screen in a click-through
//! GTK4 layer surface. The main app (GTK3, which owns the tray, panel and input) starts this
//! process and drives it with one command per stdin line; the page's messages come back as one
//! JSON line each on stdout.
//!
//! Commands: `f <msg>` fast message, `c <json>` config, `a <json>` action,
//! `r <x> <y> <w> <h>` move to the monitor with these bounds, `y <x> <y> <r>` / `y -` yarn input
//! circle in overlay px, `v 0|1` visible, `q` quit.

#[cfg(target_os = "linux")]
mod overlay;

#[cfg(target_os = "linux")]
fn main() {
    overlay::run();
}

#[cfg(not(target_os = "linux"))]
fn main() {}
