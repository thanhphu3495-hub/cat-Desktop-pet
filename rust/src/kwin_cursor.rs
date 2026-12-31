//! Global cursor on KDE Plasma (Wayland). Wayland gives apps no global cursor, but a KWin script can
//! read `workspace.cursorPos` and push it to us over D-Bus on every move. This owns a session-bus
//! name, loads that script into KWin and keeps the latest position for the cursor poller.

use gtk::gio;
use gtk::glib;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

const BUS_NAME: &str = "io.github.CatCursorPet";
const OBJECT_PATH: &str = "/io/github/CatCursorPet";
const INTERFACE: &str = "io.github.CatCursorPet";
const PLUGIN: &str = "cat-cursor-pet-cursor";
const INTROSPECTION: &str = r#"<node><interface name="io.github.CatCursorPet">
  <method name="Cursor"><arg type="s" name="pos" direction="in"/></method>
</interface></node>"#;
// Sent as one "x,y" string: KWin turns script numbers into doubles or ints depending on version.
const SCRIPT: &str = r#"function send() {
  var p = workspace.cursorPos;
  callDBus("io.github.CatCursorPet", "/io/github/CatCursorPet", "io.github.CatCursorPet", "Cursor", p.x + "," + p.y);
}
workspace.cursorPosChanged.connect(send);
send();
"#;

#[derive(Default)]
struct Pos {
    x: AtomicI32,
    y: AtomicI32,
    seen: AtomicBool,
}

pub struct KWinCursor {
    pos: Arc<Pos>,
}

fn session() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()
}

fn call(conn: &gio::DBusConnection, dest: &str, path: &str, iface: &str, method: &str, args: Option<glib::Variant>) -> Result<glib::Variant, glib::Error> {
    conn.call_sync(Some(dest), path, iface, method, args.as_ref(), None, gio::DBusCallFlags::NONE, 3000, gio::Cancellable::NONE)
}

fn kwin_running(conn: &gio::DBusConnection) -> bool {
    call(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", Some(("org.kde.KWin",).into()))
        .ok()
        .and_then(|v| v.get::<(bool,)>())
        .map_or(false, |(b,)| b)
}

fn unload_script(conn: &gio::DBusConnection) {
    let _ = call(conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", Some((PLUGIN,).into()));
}

/// Load the script and start it (Plasma 6 `start`, Plasma 5 `run` on the script object).
fn load_script(conn: &gio::DBusConnection) -> Result<(), String> {
    // KWin opens the file itself, so it must be somewhere KWin can read (home is shared with distrobox).
    let path = crate::config::resolve_data_dir().join("kwin-cursor.js");
    std::fs::write(&path, SCRIPT).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    unload_script(conn); // a script left by an earlier run would keep calling a dead name
    let id = call(conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "loadScript",
                  Some((path.to_string_lossy().as_ref(), PLUGIN).into()))
        .map_err(|e| format!("loadScript: {e}"))?
        .get::<(i32,)>()
        .map(|(i,)| i)
        .ok_or("loadScript returned no id")?;
    if id < 0 {
        return Err(format!("loadScript refused the script ({id})"));
    }
    if call(conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "start", None).is_ok() {
        return Ok(());
    }
    for p in [format!("/Scripting/Script{id}"), format!("/{id}")] {
        if call(conn, "org.kde.KWin", &p, "org.kde.kwin.Script", "run", None).is_ok() {
            return Ok(());
        }
    }
    Err("KWin loaded the script but would not start it".into())
}

impl KWinCursor {
    /// Some(..) when KWin is running and took the script; None otherwise (the caller falls back).
    pub fn start() -> Option<Self> {
        let conn = session()?;
        if !kwin_running(&conn) {
            return None;
        }
        let pos = Arc::new(Pos::default());
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let p = pos.clone();
        std::thread::spawn(move || {
            // Our own main context: method calls are dispatched where the object was registered.
            let ctx = glib::MainContext::new();
            let _ = ctx.with_thread_default(|| {
                let Some(conn) = session() else { return tx.send(Err("no session bus".into())).unwrap_or(()) };
                let iface = gio::DBusNodeInfo::for_xml(INTROSPECTION).ok().and_then(|n| n.lookup_interface(INTERFACE));
                let Some(iface) = iface else { return tx.send(Err("bad introspection".into())).unwrap_or(()) };
                let pp = p.clone();
                let reg = conn.register_object(OBJECT_PATH, &iface,
                    move |_, _, _, _, _, params, inv| {
                        if let Some((s,)) = params.get::<(String,)>() {
                            let mut it = s.split(',').map(|n| n.trim().parse::<f64>().ok());
                            if let (Some(Some(x)), Some(Some(y))) = (it.next(), it.next()) {
                                pp.x.store(x.round() as i32, Ordering::Relaxed);
                                pp.y.store(y.round() as i32, Ordering::Relaxed);
                                pp.seen.store(true, Ordering::Relaxed);
                            }
                        }
                        inv.return_value(None);
                    },
                    |_, _, _, _, _| ().into(),
                    |_, _, _, _, _, _| false);
                if let Err(e) = reg {
                    return tx.send(Err(format!("register_object: {e}"))).unwrap_or(());
                }
                let owned = call(&conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                                 Some((BUS_NAME, 4u32).into())) // 4 = DO_NOT_QUEUE
                    .ok()
                    .and_then(|v| v.get::<(u32,)>())
                    .map_or(false, |(r,)| r == 1 || r == 4); // primary owner / already owner
                if !owned {
                    return tx.send(Err(format!("{BUS_NAME} is taken by another process"))).unwrap_or(());
                }
                let _ = tx.send(load_script(&conn));
                glib::MainLoop::new(Some(&ctx), false).run();
            });
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => Some(KWinCursor { pos }),
            Ok(Err(e)) => {
                eprintln!("CatCursorPet: KDE cursor tracking unavailable: {e}");
                None
            }
            Err(_) => {
                eprintln!("CatCursorPet: KDE cursor tracking unavailable: KWin did not answer");
                None
            }
        }
    }

    pub fn query(&self) -> Option<(i32, i32)> {
        self.pos.seen.load(Ordering::Relaxed).then(|| (self.pos.x.load(Ordering::Relaxed), self.pos.y.load(Ordering::Relaxed)))
    }
}

/// Take our script out of KWin on quit, so it stops calling a name nobody owns.
pub fn shutdown() {
    if let Some(conn) = session() {
        unload_script(&conn);
    }
}
