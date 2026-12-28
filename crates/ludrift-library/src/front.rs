//! Whose window is in front, as the desktop tells: the process it belongs to.
//!
//! KWin (KDE Plasma) tells it of every window, through a small script it runs for as long as this is
//! there. Any other desktop tells it of X11 windows, which games run by Proton have; a game's own
//! Wayland window, or one inside Gamescope, isn't seen there.

use crate::window::Eyes;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;

const KWIN: &str = "org.kde.KWin";
const SCRIPTING: &str = "org.kde.kwin.Scripting";

/// The script says at once what is in front. KWin can give a new script the number of one it hasn't
/// let go of, and then it never runs: it's loaded again after this long.
const SILENT: Duration = Duration::from_secs(2);
const TRIES: u32 = 6;

/// How often KWin is asked whether it still has the script (it hasn't after a restart).
const CHECK: Duration = Duration::from_secs(15);

/// How often an X11 desktop is asked.
const LOOK: Duration = Duration::from_millis(250);

/// The desktop is gone, or doesn't tell.
#[derive(Debug, PartialEq)]
pub struct Unknown;

pub enum Front {
    Kwin(Kwin),
    X11(Box<Eyes>, Option<i32>),
}

impl Front {
    /// `kwin` is a connection made by [`connect`], with what it hears. The script stands in `folder`.
    pub fn open(kwin: Option<(Connection, Receiver<i32>)>, folder: &Path) -> Option<Front> {
        let kwin = kwin.and_then(|(bus, told)| Kwin::open(bus, told, folder));
        kwin.map(Front::Kwin).or_else(Front::x11)
    }

    fn x11() -> Option<Front> {
        Eyes::open(None).map(|eyes| Front::X11(Box::new(eyes), None))
    }

    /// The process in front (0: none that is known) when that changed, waiting up to `wait` for it.
    pub fn next(&mut self, wait: Duration) -> Result<Option<i32>, Unknown> {
        match self {
            Front::Kwin(kwin) => match kwin.next(wait) {
                Err(Unknown) => {
                    *self = Front::x11().ok_or(Unknown)?;
                    Ok(None)
                }
                told => told,
            },
            Front::X11(eyes, last) => {
                let now = eyes.active().map_err(|_| Unknown)?;
                if *last == Some(now) {
                    std::thread::sleep(wait.min(LOOK));
                    return Ok(None);
                }
                *last = Some(now);
                Ok(Some(now))
            }
        }
    }
}

/// What the script calls.
struct Ear(Sender<i32>);

#[zbus::interface(name = "org.ludrift.Front")]
impl Ear {
    fn front(&self, pid: &str) {
        let _ = self.0.send(pid.parse().unwrap_or(0));
    }
}

const EAR: &str = "/org/ludrift/Front";

/// The session's message bus, with an ear for KWin's script on it.
pub fn connect(
    to: zbus::blocking::connection::Builder<'_>,
    limit: Duration,
) -> Option<(Connection, Receiver<i32>)> {
    let (tx, told) = channel();
    let bus = to.method_timeout(limit).serve_at(EAR, Ear(tx)).ok()?;
    Some((bus.build().ok()?, told))
}

pub struct Kwin {
    bus: Connection,
    told: Receiver<i32>,
    /// The script, and what the ones loaded from it are named after.
    file: PathBuf,
    name: String,
    tries: u32,
    /// The one loaded last has said something.
    heard: bool,
    /// When it was loaded, or last asked for.
    at: Instant,
}

impl Kwin {
    /// `None` where KWin isn't running.
    fn open(bus: Connection, told: Receiver<i32>, folder: &Path) -> Option<Kwin> {
        let name = format!("ludrift-front-{}", std::process::id());
        let file = folder.join(format!("{name}.js"));
        let to = bus.unique_name().map(|n| n.to_string()).unwrap_or_default();
        let script = format!(
            "// Ludrift: whose window is in front, for the game that is played now.\n\
             function tell(window) {{\n    \
                 callDBus(\"{to}\", \"{EAR}\", \"org.ludrift.Front\", \"Front\",\n             \
                          String(window ? window.pid : 0));\n\
             }}\n\
             workspace.windowActivated.connect(tell);\n\
             tell(workspace.activeWindow);\n"
        );
        std::fs::create_dir_all(folder).ok()?;
        std::fs::write(&file, script).ok()?;
        let mut kwin = Kwin {
            bus,
            told,
            file,
            name,
            tries: 0,
            heard: false,
            at: Instant::now(),
        };
        kwin.load().then_some(kwin)
    }

    fn call<A, R>(&self, path: &str, interface: &str, method: &str, args: &A) -> Option<R>
    where
        A: serde::Serialize + zbus::zvariant::DynamicType,
        R: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let reply = self
            .bus
            .call_method(Some(KWIN), path, Some(interface), method, args);
        reply.ok()?.body().deserialize().ok()
    }

    fn named(&self, n: u32) -> String {
        format!("{}-{n}", self.name)
    }

    /// Each time under another name: the one before stays, so that KWin's next number is a new one.
    fn load(&mut self) -> bool {
        self.tries += 1;
        (self.heard, self.at) = (false, Instant::now());
        let script = (self.file.display().to_string(), self.named(self.tries));
        let Some(id) = self
            .call::<_, i32>("/Scripting", SCRIPTING, "loadScript", &script)
            .filter(|id| *id >= 0)
        else {
            return false;
        };
        let path = format!("/Scripting/Script{id}");
        self.call::<_, ()>(&path, "org.kde.kwin.Script", "run", &())
            .is_some()
    }

    fn next(&mut self, wait: Duration) -> Result<Option<i32>, Unknown> {
        match self.told.recv_timeout(wait) {
            Ok(pid) => {
                self.heard = true;
                return Ok(Some(self.told.try_iter().last().unwrap_or(pid)));
            }
            Err(RecvTimeoutError::Disconnected) => return Err(Unknown),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !self.heard && self.at.elapsed() >= SILENT {
            if self.tries >= TRIES {
                return Err(Unknown);
            }
            self.load();
        } else if self.heard && self.at.elapsed() >= CHECK {
            self.at = Instant::now();
            let name = self.named(self.tries);
            let there = self.call::<_, bool>("/Scripting", SCRIPTING, "isScriptLoaded", &name);
            if there == Some(false) {
                self.tries = 0;
                self.load();
            }
        }
        Ok(None)
    }
}

impl Drop for Kwin {
    fn drop(&mut self) {
        for n in 1..=self.tries {
            let _: Option<bool> =
                self.call("/Scripting", SCRIPTING, "unloadScript", &self.named(n));
        }
        let _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What this desktop tells, for `LUDRIFT_DEV_SECONDS`.
    #[test]
    #[ignore = "for looking at a real desktop"]
    fn dev_front() {
        let seconds = std::env::var("LUDRIFT_DEV_SECONDS").ok();
        let seconds = seconds.and_then(|s| s.parse().ok()).unwrap_or(10);
        let session = zbus::blocking::connection::Builder::session().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let mut front = Front::open(connect(session, SILENT), folder.path()).unwrap();
        let from = Instant::now();
        while from.elapsed() < Duration::from_secs(seconds) {
            if let Some(pid) = front.next(LOOK).unwrap() {
                let name = std::fs::read_to_string(format!("/proc/{pid}/comm"));
                let by = match front {
                    Front::Kwin(_) => "KWin",
                    Front::X11(..) => "X11",
                };
                let name = name.unwrap_or_default();
                println!("{by}: {pid} {}", name.trim());
            }
        }
    }
}
