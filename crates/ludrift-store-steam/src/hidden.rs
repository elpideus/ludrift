//! Ludrift's Steam, out of sight: the user should never know Steam runs underneath. It always
//! starts with `-silent` (no main window); the only window it may show is its sign-in. And it gets
//! **a private message bus** (a dbus-daemon that can start nothing): its tray icon
//! (libappindicator) and notifications never reach the desktop. A stand-in tray watcher on that bus
//! takes the icon and shows nothing, so libappindicator doesn't fall back to an old-style tray icon.
//!
//! The real bus goes along in `LUDRIFT_REAL_DBUS_SESSION_BUS_ADDRESS`: `ludrift-run` puts it back
//! for the games.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
#[cfg(test)]
use std::time::Duration;

/// The variable a Steam session changes; its real value goes along for the games.
pub const SWAPPED: &str = "DBUS_SESSION_BUS_ADDRESS";

/// Takes Steam's tray icon (StatusNotifierItem) and shows nothing.
struct Watcher;

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, _service: &str) {}
    fn register_status_notifier_host(&self, _service: &str) {}
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// A private bus for one run of Ludrift's Steam. It stops when it's dropped.
pub struct Session {
    dir: PathBuf,
    bus_address: String,
    bus: Child,
    _watcher: zbus::blocking::Connection,
}

impl Session {
    pub fn new() -> Result<Session, String> {
        let dir = private_dir()?;
        let (bus, bus_address) = start_bus(&dir)?;
        let watcher = zbus::blocking::connection::Builder::address(bus_address.as_str())
            .and_then(|b| b.name("org.kde.StatusNotifierWatcher"))
            .and_then(|b| b.serve_at("/StatusNotifierWatcher", Watcher))
            .and_then(|b| b.build())
            .map_err(|e| format!("Steam's private bus: {e}"))?;
        Ok(Session {
            dir,
            bus_address,
            bus,
            _watcher: watcher,
        })
    }

    /// Steam's bus is the private one; the real one goes along for the games (empty: wasn't set).
    pub fn apply(&self, c: &mut Command) {
        c.env(
            format!("LUDRIFT_REAL_{SWAPPED}"),
            std::env::var(SWAPPED).unwrap_or_default(),
        );
        c.env(SWAPPED, &self.bus_address);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.bus.kill();
        let _ = self.bus.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A fresh folder only the user can enter, under `$XDG_RUNTIME_DIR/ludrift`.
fn private_dir() -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt as _;
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ludrift");
    let _ = std::fs::create_dir_all(&base);
    let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
    for n in 0..100 {
        let dir = base.join(format!("steam-{}-{n}", std::process::id()));
        if std::fs::create_dir(&dir).is_ok() {
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            return Ok(dir);
        }
    }
    Err(format!("{}: no room for Steam's session", base.display()))
}

/// A message bus that can't start any service.
fn start_bus(dir: &Path) -> Result<(Child, String), String> {
    use std::io::BufRead as _;
    let conf = dir.join("bus.conf");
    std::fs::write(
        &conf,
        format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
             <busconfig><type>session</type><listen>unix:dir={}</listen><auth>EXTERNAL</auth>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n",
            dir.display()
        ),
    )
    .map_err(|e| format!("{}: {e}", conf.display()))?;
    let mut bus = Command::new("dbus-daemon")
        .args(["--nofork", "--nopidfile", "--print-address=1"])
        .arg(format!("--config-file={}", conf.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("dbus-daemon didn't start: {e}"))?;
    let mut line = String::new();
    let read = bus
        .stdout
        .take()
        .map(|out| std::io::BufReader::new(out).read_line(&mut line));
    let address = line.trim().to_string();
    if !matches!(read, Some(Ok(n)) if n > 0) || address.is_empty() {
        let _ = bus.kill();
        let _ = bus.wait();
        return Err("dbus-daemon gave no address".into());
    }
    Ok((bus, address))
}

/// Whether this PC has what a hidden Steam needs.
pub fn available() -> bool {
    ["dbus-daemon"].iter().all(|p| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(p).is_file()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_gets_a_private_bus_whose_tray_watcher_shows_nothing() {
        if !available() {
            return;
        }
        let s = Session::new().unwrap();
        let mut c = Command::new("true");
        s.apply(&mut c);
        let envs: Vec<(String, String)> = c
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string())))
            .collect();
        let get = |k: &str| envs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let bus = get("DBUS_SESSION_BUS_ADDRESS").unwrap();
        assert!(bus.starts_with("unix:"));
        assert!(get("LUDRIFT_REAL_DBUS_SESSION_BUS_ADDRESS").is_some());
        let conn = zbus::blocking::connection::Builder::address(bus.as_str())
            .unwrap()
            .build()
            .unwrap();
        let reply = conn
            .call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(
                    "org.kde.StatusNotifierWatcher",
                    "IsStatusNotifierHostRegistered",
                ),
            )
            .unwrap();
        let v: zbus::zvariant::OwnedValue = reply.body().deserialize().unwrap();
        assert!(bool::try_from(v).unwrap());
        let dir = s.dir.clone();
        drop(s);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!dir.exists());
    }
}
