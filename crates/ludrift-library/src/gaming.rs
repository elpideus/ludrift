//! What Ludrift does for the PC while a game runs, and undoes after it: the performance power
//! profile, the desktop's Do Not Disturb, Feral's GameMode. (Downloads wait in [`crate::care`].)
//!
//! The process that follows the game holds them, each tied to its connection to the message bus:
//! when the game ends, or that process does in any way, the services undo them by themselves. No
//! setting of the desktop's is ever written.

use crate::runs;
use ludrift_core::prefs::{Prefs, WhilePlaying};
use serde::Serialize;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::Value;

/// A service that doesn't answer isn't waited for longer.
const LIMIT: Duration = Duration::from_secs(3);

/// GameMode is told the game's process once it's there: the biggest one, this long after the start.
const SETTLED: Duration = Duration::from_secs(6);

/// The power profiles service, by its current name and its first one: (name, path).
const POWER: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];
const NOTIFICATIONS: (&str, &str) = (
    "org.freedesktop.Notifications",
    "/org/freedesktop/Notifications",
);
const GAMEMODE: (&str, &str) = (
    "com.feralinteractive.GameMode",
    "/com/feralinteractive/GameMode",
);

type Service = (&'static str, &'static str);

fn connect(system: bool) -> Option<Connection> {
    let b = if system {
        zbus::blocking::connection::Builder::system()
    } else {
        zbus::blocking::connection::Builder::session()
    };
    b.ok()?.method_timeout(LIMIT).build().ok()
}

/// Calls a method of a service's own interface (which has the service's name).
fn call<A, R>(bus: &Connection, (name, path): Service, method: &str, args: &A) -> Option<R>
where
    A: serde::Serialize + zbus::zvariant::DynamicType,
    R: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    bus.call_method(Some(name), path, Some(name), method, args)
        .ok()?
        .body()
        .deserialize::<R>()
        .ok()
}

fn property<T>(bus: &Connection, (name, path): Service, what: &str) -> Option<T>
where
    T: TryFrom<zbus::zvariant::OwnedValue>,
{
    let reply = bus
        .call_method(
            Some(name),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(name, what),
        )
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    T::try_from(value).ok()
}

/// The power profiles service there is, when it has a performance profile.
fn power(system: &Connection) -> Option<Service> {
    type Profiles = Vec<std::collections::HashMap<String, zbus::zvariant::OwnedValue>>;
    POWER.into_iter().find(|s| {
        property::<Profiles>(system, *s, "Profiles").is_some_and(|all| {
            all.iter().any(|p| {
                p.get("Profile")
                    .and_then(|name| name.downcast_ref::<&str>().ok())
                    .is_some_and(|name| name == "performance")
            })
        })
    })
}

fn on_battery(system: &Connection) -> bool {
    let upower = ("org.freedesktop.UPower", "/org/freedesktop/UPower");
    property(system, upower, "OnBattery").unwrap_or(false)
}

fn can_quiet(session: &Connection) -> bool {
    call::<_, Vec<String>>(session, NOTIFICATIONS, "GetCapabilities", &())
        .is_some_and(|c| c.iter().any(|c| c == "inhibitions"))
}

fn has_gamemode(session: &Connection) -> bool {
    session
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListActivatableNames",
            &(),
        )
        .ok()
        .and_then(|r| r.body().deserialize::<Vec<String>>().ok())
        .is_some_and(|names| names.iter().any(|n| n == GAMEMODE.0))
}

/// What is done while a game runs, and what this PC has for it.
#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub chosen: WhilePlaying,
    /// The PC has a performance power profile.
    pub has_performance: bool,
    /// The desktop's notifications can be kept quiet for a while.
    pub has_quiet: bool,
    /// GameMode is installed.
    pub has_gamemode: bool,
    /// Running on battery, where the performance profile isn't used.
    pub on_battery: bool,
}

pub fn show() -> Shown {
    let session = connect(false);
    let system = connect(true);
    Shown {
        chosen: Prefs::load().while_playing,
        has_performance: system.as_ref().is_some_and(|s| power(s).is_some()),
        on_battery: system.as_ref().is_some_and(on_battery),
        has_quiet: session.as_ref().is_some_and(can_quiet),
        has_gamemode: session.as_ref().is_some_and(has_gamemode),
    }
}

/// The performance profile, held.
struct Power {
    bus: Connection,
    service: Service,
    held: u32,
    /// The profile there was. The service goes back to the one last picked through it, which isn't
    /// always the one that was active (it forgets one it restored when the PC started).
    before: Option<String>,
}

impl Power {
    fn hold(name: &str) -> Option<Power> {
        Power::hold_on(connect(true)?, name)
    }

    fn hold_on(bus: Connection, name: &str) -> Option<Power> {
        let service = power(&bus)?;
        let before: Option<String> = property(&bus, service, "ActiveProfile");
        // there already: nothing to do, and nothing to undo
        if before.as_deref() == Some("performance") || on_battery(&bus) {
            return None;
        }
        let why = format!("Playing {name}");
        let held = call(
            &bus,
            service,
            "HoldProfile",
            &("performance", why.as_str(), "ludrift"),
        )?;
        Some(Power {
            bus,
            service,
            held,
            before,
        })
    }

    fn release(&self) {
        // it isn't held any more when the user picked a profile meanwhile: theirs stays
        let released: Option<()> = call(&self.bus, self.service, "ReleaseProfile", &self.held);
        let Some(before) = self.before.as_deref().filter(|_| released.is_some()) else {
            return;
        };
        let now: Option<String> = property(&self.bus, self.service, "ActiveProfile");
        if now.as_deref() != Some(before) {
            let (name, path) = self.service;
            let _ = self.bus.call_method(
                Some(name),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "Set",
                &(name, "ActiveProfile", Value::from(before)),
            );
        }
    }
}

/// What is held for one running game. Dropped, all of it is undone.
pub struct Gaming {
    since: Instant,
    /// [`SETTLED`] passed, and everything that can be held is.
    settled: bool,
    /// Kept for as long as the game runs: the services watch them.
    power: Option<Power>,
    quiet: Option<(Connection, u32)>,
    /// The bus GameMode is on, while it still has to be told the game's process.
    gamemode: Option<Connection>,
    told: Option<(Connection, i32)>,
}

impl Gaming {
    /// The game runs now.
    pub fn start(name: &str) -> Gaming {
        let chosen = Prefs::load().while_playing;
        let power = chosen.performance.then(|| Power::hold(name)).flatten();
        let session = (chosen.quiet || chosen.gamemode)
            .then(|| connect(false))
            .flatten();
        let quiet = session.clone().filter(|_| chosen.quiet).and_then(|s| {
            if !can_quiet(&s) {
                return None;
            }
            let hints = std::collections::HashMap::<&str, Value>::new();
            let why = format!("Playing {name}");
            let held = call(
                &s,
                NOTIFICATIONS,
                "Inhibit",
                &("ludrift", why.as_str(), hints),
            )?;
            Some((s, held))
        });
        Gaming {
            since: Instant::now(),
            settled: false,
            power,
            quiet,
            gamemode: session.filter(|s| chosen.gamemode && has_gamemode(s)),
            told: None,
        }
    }

    /// Called now and then while the game runs: GameMode hears of the game once its process is
    /// there. `steam` is a Steam game's id (its Steam runs in the same session). Gives, once, what
    /// is held: a line for the game's log.
    pub fn tick(&mut self, steam: Option<&str>) -> Option<String> {
        if self.settled || self.since.elapsed() < SETTLED {
            return None;
        }
        self.settled = true;
        let own = std::process::id();
        if let Some(bus) = self.gamemode.take()
            && let Some(game) = runs::game_process(own, steam)
        {
            let done: Option<i32> = call(&bus, GAMEMODE, "RegisterGameByPID", &(own as i32, game));
            if done == Some(0) {
                self.told = Some((bus, game));
            }
        }
        let held = self.held();
        (!held.is_empty()).then(|| format!("While it runs: {}.", held.join(", ")))
    }

    /// What is held now, for the log.
    pub fn held(&self) -> Vec<&'static str> {
        [
            (self.power.is_some(), "performance power profile"),
            (self.quiet.is_some(), "desktop notifications quiet"),
            (self.told.is_some(), "GameMode"),
        ]
        .into_iter()
        .filter_map(|(on, what)| on.then_some(what))
        .collect()
    }
}

impl Drop for Gaming {
    fn drop(&mut self) {
        // the services would notice by themselves; this is at once
        if let Some(power) = &self.power {
            power.release();
        }
        if let Some((bus, held)) = &self.quiet {
            let _: Option<()> = call(bus, NOTIFICATIONS, "UnInhibit", held);
        }
        if let Some((bus, game)) = &self.told {
            let own = std::process::id() as i32;
            let _: Option<i32> = call(bus, GAMEMODE, "UnregisterGameByPID", &(own, *game));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A stand-in for the desktop's notification service, on a bus of its own.
    struct Desktop(Arc<Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Desktop {
        fn get_capabilities(&self) -> Vec<String> {
            vec!["body".into(), "inhibitions".into()]
        }
        fn inhibit(
            &self,
            who: &str,
            why: &str,
            _hints: std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
        ) -> u32 {
            self.0.lock().unwrap().push(format!("{who}: {why}"));
            7
        }
        fn un_inhibit(&self, cookie: u32) {
            self.0.lock().unwrap().push(format!("undone {cookie}"));
        }
    }

    /// The power profiles service, after a start with `active` restored from the last time: it
    /// forgets that one and goes back to "balanced".
    struct Profiles {
        active: Arc<Mutex<String>>,
        held: bool,
    }

    #[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
    impl Profiles {
        #[zbus(property)]
        fn active_profile(&self) -> String {
            self.active.lock().unwrap().clone()
        }
        #[zbus(property)]
        fn set_active_profile(&mut self, profile: String) {
            self.held = false;
            *self.active.lock().unwrap() = profile;
        }
        #[zbus(property)]
        fn profiles(&self) -> Vec<std::collections::HashMap<String, Value<'static>>> {
            ["power-saver", "balanced", "performance"]
                .map(|p| [("Profile".to_string(), Value::from(p))].into())
                .into()
        }
        fn hold_profile(&mut self, profile: String, _why: String, _who: String) -> u32 {
            self.held = true;
            *self.active.lock().unwrap() = profile;
            3
        }
        fn release_profile(&mut self, _cookie: u32) -> zbus::fdo::Result<()> {
            if !self.held {
                return Err(zbus::fdo::Error::InvalidArgs("no such hold".into()));
            }
            self.held = false;
            *self.active.lock().unwrap() = "balanced".into();
            Ok(())
        }
    }

    /// Two programs connected by a pair of sockets, one of them serving `service`: no real bus is
    /// touched. (The server's end, the client's end.)
    fn pair(
        path: &'static str,
        service: impl zbus::object_server::Interface,
    ) -> (Connection, Connection) {
        let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            zbus::blocking::connection::Builder::async_io_unix_stream(a)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p()
                .serve_at(path, service)
                .unwrap()
                .build()
                .unwrap()
        });
        let client = zbus::blocking::connection::Builder::async_io_unix_stream(b)
            .p2p()
            .method_timeout(LIMIT)
            .build()
            .unwrap();
        (server.join().unwrap(), client)
    }

    #[test]
    fn the_power_profile_is_as_it_was_after_a_game() {
        let play = |before: &str, picked_meanwhile: Option<&str>| {
            let active = Arc::new(Mutex::new(before.to_string()));
            let service = Profiles {
                active: active.clone(),
                held: false,
            };
            let (_server, bus) = pair(POWER[0].1, service);
            let power = Power::hold_on(bus.clone(), "Cuphead");
            let during = active.lock().unwrap().clone();
            if let Some(p) = picked_meanwhile {
                let props = "org.freedesktop.DBus.Properties";
                let set = (POWER[0].0, "ActiveProfile", Value::from(p));
                bus.call_method(None::<&str>, POWER[0].1, Some(props), "Set", &set)
                    .unwrap();
            }
            let held = power.is_some();
            if let Some(p) = power {
                p.release();
            }
            let after = active.lock().unwrap().clone();
            (held, during, after)
        };
        let all = |h: bool, d: &str, a: &str| (h, d.to_string(), a.to_string());
        assert_eq!(play("balanced", None), all(true, "performance", "balanced"));
        // the service would say "balanced"
        assert_eq!(
            play("power-saver", None),
            all(true, "performance", "power-saver")
        );
        // there already: left alone
        assert_eq!(
            play("performance", None),
            all(false, "performance", "performance")
        );
        // the user's pick during the game stays
        assert_eq!(
            play("balanced", Some("power-saver")),
            all(true, "performance", "power-saver")
        );
    }

    #[test]
    fn the_desktop_is_quiet_while_it_is_held() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let (_server, bus) = pair(NOTIFICATIONS.1, Desktop(told.clone()));
        assert!(can_quiet(&bus));
        let hints = std::collections::HashMap::<&str, Value>::new();
        let held: Option<u32> = call(
            &bus,
            NOTIFICATIONS,
            "Inhibit",
            &("ludrift", "Playing Cuphead", hints),
        );
        assert_eq!(held, Some(7));
        let g = Gaming {
            since: Instant::now(),
            settled: false,
            power: None,
            quiet: Some((bus, 7)),
            gamemode: None,
            told: None,
        };
        assert_eq!(g.held(), ["desktop notifications quiet"]);
        drop(g);
        assert_eq!(
            *told.lock().unwrap(),
            ["ludrift: Playing Cuphead", "undone 7"]
        );
    }
}
