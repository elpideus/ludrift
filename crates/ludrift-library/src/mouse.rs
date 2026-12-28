//! The mouse's DPI in a game: lowered while a window of the game is in front, as it was everywhere
//! else.
//!
//! KWin's pointer speed goes up as the DPI goes down, so the pointer in the game's menus moves as it
//! does on the desktop; games that turn a camera take the mouse's own movement, which is slower.
//!
//! What the mouse was at stands in a file for as long as it's changed. Whatever ends the session's
//! process, the mouse gets it back: at once when the process is asked to end (the PC shuts down),
//! else from the next game, or from Ludrift's next start ([`restore`]).

use crate::front::{self, Front};
use crate::runs;
use ludrift_core::{dirs, playing};
use ludrift_settings::mouse::{self, Dpi, Mouse};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

/// KWin isn't waited for longer.
const LIMIT: Duration = Duration::from_secs(2);

/// How soon the end of the game is noticed.
const WAKE: Duration = Duration::from_millis(250);

const KWIN: &str = "org.kde.KWin";
const DEVICES: &str = "/org/kde/KWin/InputDevice";
const DEVICE: &str = "org.kde.KWin.InputDevice";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What a mouse is at on the desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Was {
    vendor: u32,
    product: u32,
    dpi: Dpi,
    /// KWin's pointer speed for it, where Ludrift changes it.
    #[serde(default)]
    speed: Option<f64>,
}

/// The file: the mice as they were, and the session that changed them.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Desktop {
    session: u32,
    mice: Vec<Was>,
}

/// The pointer speed that keeps the pointer as fast as it was. With KWin's flat profile the pointer
/// goes at DPI × (1 + speed).
fn as_fast(was: Dpi, speed: f64, now: Dpi) -> f64 {
    let same = f64::from(was.0) * (1.0 + speed) / f64::from(now.0) - 1.0;
    (same.clamp(-1.0, 1.0) * 1000.0).round() / 1000.0
}

/// This PC's mice, and where what they were at is kept.
struct Mice {
    driver: PathBuf,
    kwin: Option<Connection>,
    file: PathBuf,
    /// The session this is for.
    session: u32,
}

impl Mice {
    fn here(kwin: Option<Connection>) -> Mice {
        Mice {
            driver: mouse::DRIVER.into(),
            kwin,
            file: dirs::state().join("mouse.json"),
            session: std::process::id(),
        }
    }

    /// One at a time: two games can hand the focus to each other.
    fn alone(&self) -> std::io::Result<std::fs::File> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let lock = std::fs::File::create(self.file.with_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn kept(&self) -> Option<Desktop> {
        serde_json::from_slice(&std::fs::read(&self.file).ok()?).ok()
    }

    fn keep(&self, desktop: &Desktop) -> std::io::Result<()> {
        let new = self.file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(desktop)?)?;
        std::fs::rename(&new, &self.file)
    }

    /// The game is in front: the mice are at this DPI.
    fn enter(&self, dpi: Dpi) -> Result<(), String> {
        let _alone = self.alone().map_err(|e| e.to_string())?;
        let here = mouse::mice(&self.driver);
        // changed already, by another game or by one that ended badly: what it kept is the desktop's
        let mice = match self.kept() {
            Some(kept) => kept.mice,
            None => here.iter().filter_map(|m| self.is_at(m)).collect(),
        };
        if mice.is_empty() {
            return Err(match here.is_empty() {
                true => "there is no mouse whose DPI can be set".into(),
                false => "the mouse doesn't tell its DPI".into(),
            });
        }
        // first of all: from here on it can be undone
        self.keep(&Desktop {
            session: self.session,
            mice: mice.clone(),
        })
        .map_err(|e| format!("{}: {e}", self.file.display()))?;
        let mut set = Err("the mouse isn't there any more".to_string());
        for was in &mice {
            for m in here.iter().filter(|m| is(m, was)) {
                match m.set(dpi) {
                    Ok(()) => {
                        if let Some(speed) = was.speed {
                            self.set_speed(was, as_fast(was.dpi, speed, dpi));
                        }
                        set = Ok(());
                    }
                    Err(e) if set.is_err() => set = Err(format!("the mouse: {e}")),
                    Err(_) => {}
                }
            }
        }
        if set.is_err() {
            self.back(&mice);
            let _ = std::fs::remove_file(&self.file);
        }
        set
    }

    /// Something else is in front. Another game that took over has the mice now, and is left alone.
    fn leave(&self) {
        let Ok(_alone) = self.alone() else {
            return;
        };
        if let Some(kept) = self.kept().filter(|k| k.session == self.session) {
            self.undo(&kept);
        }
    }

    /// What a session that ended badly left. `runs`: whether a session is still there.
    fn restore(&self, runs: impl Fn(u32) -> bool) -> bool {
        if !self.file.exists() {
            return false;
        }
        let Ok(_alone) = self.alone() else {
            return false;
        };
        self.kept()
            .filter(|k| !runs(k.session))
            .is_some_and(|k| self.undo(&k))
    }

    /// The file stays while a mouse couldn't be put back (it's unplugged): the next one does it.
    fn undo(&self, kept: &Desktop) -> bool {
        self.back(&kept.mice) && std::fs::remove_file(&self.file).is_ok()
    }

    fn back(&self, mice: &[Was]) -> bool {
        let here = mouse::mice(&self.driver);
        let mut all = true;
        for was in mice {
            let mut same = here.iter().filter(|m| is(m, was)).peekable();
            all &= same.peek().is_some() && same.all(|m| m.set(was.dpi).is_ok());
            if let Some(speed) = was.speed {
                self.set_speed(was, speed);
            }
        }
        all
    }

    fn is_at(&self, m: &Mouse) -> Option<Was> {
        let mut was = Was {
            vendor: m.vendor,
            product: m.product,
            dpi: m.dpi()?,
            speed: None,
        };
        was.speed = self
            .pointers(&was)
            .first()
            .and_then(|p| self.get::<f64>(p, DEVICE, "pointerAcceleration"));
        Some(was)
    }

    fn get<T: TryFrom<OwnedValue>>(&self, path: &str, of: &str, what: &str) -> Option<T> {
        let bus = self.kwin.as_ref()?;
        let reply = bus.call_method(Some(KWIN), path, Some(PROPERTIES), "Get", &(of, what));
        let value: OwnedValue = reply.ok()?.body().deserialize().ok()?;
        T::try_from(value).ok()
    }

    /// KWin's devices of this mouse that move the pointer, evenly: with the other profile the speed
    /// is no plain factor, and it's left alone.
    fn pointers(&self, mouse: &Was) -> Vec<String> {
        let manager = "org.kde.KWin.InputDeviceManager";
        let all = self.get::<Vec<String>>(DEVICES, manager, "devicesSysNames");
        let yes = |path: &str, what| self.get::<bool>(path, DEVICE, what) == Some(true);
        let of = |path: &str, what| self.get::<u32>(path, DEVICE, what);
        all.unwrap_or_default()
            .into_iter()
            .map(|name| format!("{DEVICES}/{name}"))
            .filter(|p| of(p, "vendor") == Some(mouse.vendor))
            .filter(|p| of(p, "product") == Some(mouse.product))
            .filter(|p| yes(p, "pointer") && yes(p, "pointerAccelerationProfileFlat"))
            .collect()
    }

    fn set_speed(&self, mouse: &Was, speed: f64) {
        let Some(bus) = &self.kwin else {
            return;
        };
        for path in self.pointers(mouse) {
            let to = (DEVICE, "pointerAcceleration", Value::from(speed));
            let _ = bus.call_method(Some(KWIN), path.as_str(), Some(PROPERTIES), "Set", &to);
        }
    }
}

fn is(m: &Mouse, was: &Was) -> bool {
    (m.vendor, m.product) == (was.vendor, was.product)
}

fn session_runs(pid: u32) -> bool {
    playing::sessions().iter().any(|s| s.pid == pid)
}

/// Puts the mouse back as it was before a game that ended without doing it. Gives whether there was
/// something to put back.
pub fn restore() -> bool {
    let mice = Mice::here(None);
    if !mice.file.exists() {
        return false;
    }
    let kwin = zbus::blocking::connection::Builder::session()
        .ok()
        .and_then(|b| b.method_timeout(LIMIT).build().ok());
    Mice { kwin, ..mice }.restore(session_runs)
}

/// The signal this process was asked to end with, while the mouse may have to be put back first.
static ASKED: AtomicI32 = AtomicI32::new(0);

extern "C" fn asked(signal: libc::c_int) {
    ASKED.store(signal, Ordering::SeqCst);
}

/// Holds the signals that end this process, until it's dropped.
struct Signals(Vec<libc::c_int>);

impl Signals {
    fn hold() -> Signals {
        let handler = asked as extern "C" fn(libc::c_int) as libc::sighandler_t;
        let ends = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];
        let held = ends.into_iter().filter(|s| {
            // SAFETY: the handler only stores a number; one that was ignored stays so
            unsafe {
                let before = libc::signal(*s, handler);
                if before != libc::SIG_DFL {
                    libc::signal(*s, before);
                }
                before == libc::SIG_DFL
            }
        });
        Signals(held.collect())
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for s in &self.0 {
            // SAFETY: back to what it was
            unsafe { libc::signal(*s, libc::SIG_DFL) };
        }
        let asked = ASKED.swap(0, Ordering::SeqCst);
        if asked != 0 {
            // SAFETY: what was asked for happens now
            unsafe { libc::raise(asked) };
        }
    }
}

/// The mouse is slower in a game. Dropped, it's as it was.
pub struct Slower {
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Slower {
    /// For the game of this process's session; `steam` is a Steam game's id (its Steam runs in the
    /// same session). `log` is the game's.
    pub fn start(dpi: u16, steam: Option<String>, log: &Path) -> Slower {
        let ends = Arc::new(AtomicBool::new(false));
        let (ended, log) = (ends.clone(), log.to_path_buf());
        let thread = std::thread::spawn(move || {
            let session = std::process::id();
            let kwin = zbus::blocking::connection::Builder::session()
                .ok()
                .and_then(|b| front::connect(b, LIMIT));
            let mice = Mice::here(kwin.as_ref().map(|(bus, _)| bus.clone()));
            mice.restore(session_runs);
            let Some(front) = Front::open(kwin, &dirs::runtime()) else {
                runs::note(
                    &log,
                    "The mouse keeps its DPI: the desktop doesn't tell which window is in front.",
                );
                return;
            };
            let ours = |pid| runs::size_in_game(pid, session, steam.as_deref()).is_some();
            let signals = Signals::hold();
            follow(front, &mice, Dpi(dpi, dpi), &ours, &ended, &|line| {
                runs::note(&log, line);
            });
            drop(signals);
        });
        Slower {
            ends,
            thread: Some(thread),
        }
    }
}

impl Drop for Slower {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Changes the mice with what is in front, until it's told to end. `ours`: a process is the game's.
fn follow(
    mut front: Front,
    mice: &Mice,
    dpi: Dpi,
    ours: &dyn Fn(i32) -> bool,
    ended: &AtomicBool,
    note: &dyn Fn(&str),
) {
    let mut inside = false;
    let mut told = false;
    while !ended.load(Ordering::SeqCst) && ASKED.load(Ordering::SeqCst) == 0 {
        let pid = match front.next(WAKE) {
            Ok(Some(pid)) => pid,
            Ok(None) => continue,
            Err(front::Unknown) => break,
        };
        let game = pid > 0 && ours(pid);
        if game == inside {
            continue;
        }
        if !game {
            mice.leave();
            inside = false;
            continue;
        }
        let line = match mice.enter(dpi) {
            Ok(()) => {
                inside = true;
                format!("The mouse is at {} DPI in the game.", dpi.0)
            }
            Err(e) => format!("The mouse keeps its DPI: {e}."),
        };
        if !std::mem::replace(&mut told, true) {
            note(&line);
        }
    }
    if inside {
        mice.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};

    /// The desktop's part: a device of KWin's.
    struct Device {
        product: u32,
        flat: bool,
        speed: Arc<Mutex<f64>>,
    }

    #[zbus::interface(name = "org.kde.KWin.InputDevice")]
    impl Device {
        #[zbus(property, name = "pointer")]
        fn pointer(&self) -> bool {
            true
        }
        #[zbus(property, name = "pointerAccelerationProfileFlat")]
        fn flat(&self) -> bool {
            self.flat
        }
        #[zbus(property, name = "pointerAcceleration")]
        fn speed(&self) -> f64 {
            *self.speed.lock().unwrap()
        }
        #[zbus(property, name = "pointerAcceleration")]
        fn set_speed(&mut self, to: f64) {
            *self.speed.lock().unwrap() = to;
        }
        #[zbus(property, name = "vendor")]
        fn vendor(&self) -> u32 {
            0x1532
        }
        #[zbus(property, name = "product")]
        fn product(&self) -> u32 {
            self.product
        }
    }

    struct Devices(Vec<String>);

    #[zbus::interface(name = "org.kde.KWin.InputDeviceManager")]
    impl Devices {
        #[zbus(property, name = "devicesSysNames")]
        fn names(&self) -> Vec<String> {
            self.0.clone()
        }
    }

    /// KWin's scripts. The first `deaf` loaded never run, as when their number was another's.
    struct Scripting {
        deaf: i32,
        count: i32,
        loaded: Arc<Mutex<Vec<String>>>,
    }

    #[zbus::interface(name = "org.kde.kwin.Scripting")]
    impl Scripting {
        #[zbus(name = "loadScript")]
        async fn load(
            &mut self,
            file: String,
            name: String,
            #[zbus(object_server)] server: &zbus::ObjectServer,
        ) -> i32 {
            let text = std::fs::read_to_string(file).unwrap();
            assert!(text.contains("\"/org/ludrift/Front\", \"org.ludrift.Front\", \"Front\""));
            self.loaded.lock().unwrap().push(name);
            self.count += 1;
            let runs = self.count > self.deaf;
            let path = format!("/Scripting/Script{}", self.count);
            server.at(path, Script(runs)).await.unwrap();
            self.count
        }
        #[zbus(name = "isScriptLoaded")]
        fn is_loaded(&self, name: String) -> bool {
            self.loaded.lock().unwrap().contains(&name)
        }
        #[zbus(name = "unloadScript")]
        fn unload(&self, name: String) -> bool {
            let mut all = self.loaded.lock().unwrap();
            let before = all.len();
            all.retain(|n| *n != name);
            all.len() < before
        }
    }

    struct Script(bool);

    #[zbus::interface(name = "org.kde.kwin.Script")]
    impl Script {
        #[zbus(name = "run")]
        async fn run(&self, #[zbus(connection)] bus: &zbus::Connection) {
            if self.0 {
                tell(bus, 5).await;
            }
        }
    }

    /// The script says whose window is in front.
    async fn tell(bus: &zbus::Connection, pid: i32) {
        let ear = Some("org.ludrift.Front");
        let pid = pid.to_string();
        bus.call_method(None::<&str>, "/org/ludrift/Front", ear, "Front", &pid)
            .await
            .unwrap();
    }

    struct Pc {
        folder: tempfile::TempDir,
        /// KWin's end.
        kwin: Connection,
        speeds: Vec<Arc<Mutex<f64>>>,
        scripts: Arc<Mutex<Vec<String>>>,
    }

    /// A PC with a Razer mouse at 9000 DPI, in a folder, and a KWin at the other end of a socket: no
    /// real mouse or desktop is touched. With it, Ludrift's end.
    fn pc(deaf: i32, flat: bool) -> (Pc, Connection, Receiver<i32>) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("driver/0003:1532:0099.0003")).unwrap();
        let speeds: Vec<_> = [-0.9, 0.0]
            .map(|s| Arc::new(Mutex::new(s)))
            .into_iter()
            .collect();
        let scripts = Arc::new(Mutex::new(Vec::new()));
        let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
        let (of, all) = (speeds.clone(), scripts.clone());
        let server = std::thread::spawn(move || {
            let device = |product, n: usize| Device {
                product,
                flat,
                speed: of[n].clone(),
            };
            zbus::blocking::connection::Builder::async_io_unix_stream(a)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p()
                .serve_at(DEVICES, Devices(vec!["event4".into(), "event9".into()]))
                .unwrap()
                // the mouse, and a keyboard of the same maker
                .serve_at(format!("{DEVICES}/event4"), device(0x99, 0))
                .unwrap()
                .serve_at(format!("{DEVICES}/event9"), device(0x24e, 1))
                .unwrap()
                .serve_at(
                    "/Scripting",
                    Scripting {
                        deaf,
                        count: 0,
                        loaded: all,
                    },
                )
                .unwrap()
                .build()
                .unwrap()
        });
        let client = zbus::blocking::connection::Builder::async_io_unix_stream(b).p2p();
        let (bus, told) = front::connect(client, LIMIT).unwrap();
        let pc = Pc {
            folder,
            kwin: server.join().unwrap(),
            speeds,
            scripts,
        };
        pc.at("9000:9000\n");
        (pc, bus, told)
    }

    impl Pc {
        fn dpi_file(&self) -> PathBuf {
            let driver = self.folder.path().join("driver");
            driver.join("0003:1532:0099.0003/dpi")
        }

        fn at(&self, dpi: &str) {
            std::fs::write(self.dpi_file(), dpi).unwrap();
        }

        /// What the mouse is at: the four bytes last written over what the file said, or that.
        fn dpi(&self) -> u16 {
            let now = std::fs::read(self.dpi_file()).unwrap();
            let said = std::str::from_utf8(&now)
                .ok()
                .and_then(|t| t.split_once(':'));
            said.and_then(|(x, _)| x.parse().ok())
                .unwrap_or_else(|| u16::from_be_bytes([now[0], now[1]]))
        }

        fn speed(&self) -> f64 {
            *self.speeds[0].lock().unwrap()
        }

        fn mice(&self, kwin: Option<Connection>, session: u32) -> Mice {
            Mice {
                driver: self.folder.path().join("driver"),
                kwin,
                file: self.folder.path().join("state/mouse.json"),
                session,
            }
        }

        fn front(&self, pid: i32) {
            zbus::block_on(tell(self.kwin.inner(), pid));
        }
    }

    fn until(what: &str, yes: impl Fn() -> bool) {
        for _ in 0..200 {
            if yes() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("not in ten seconds: {what}");
    }

    #[test]
    fn the_pointer_stays_as_fast() {
        let of = |was, speed, now| as_fast(Dpi(was, was), speed, Dpi(now, now));
        assert_eq!(of(9000, -0.9, 1800), -0.5);
        assert_eq!(of(1600, 0.0, 800), 1.0);
        assert_eq!(of(800, 0.0, 1600), -0.5);
        // as far as KWin goes
        assert_eq!(of(9000, 0.5, 400), 1.0);
    }

    #[test]
    fn the_mouse_is_slower_in_the_game_only() {
        let (pc, bus, told) = pc(0, true);
        let mice = pc.mice(Some(bus.clone()), 1);
        let front = Front::open(Some((bus, told)), pc.folder.path()).unwrap();
        let ended = AtomicBool::new(false);
        let (tx, notes) = channel();
        /// Ends the follower also when the test fails: it's waited for.
        struct End<'a>(&'a AtomicBool);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        std::thread::scope(|s| {
            let _end = End(&ended);
            s.spawn(|| {
                follow(
                    front,
                    &mice,
                    Dpi(1800, 1800),
                    &|pid| pid == 77,
                    &ended,
                    &|l| {
                        tx.send(l.to_string()).unwrap();
                    },
                );
            });
            // something else is in front at the start: nothing changes
            until("the script is there", || {
                pc.scripts.lock().unwrap().len() == 1
            });
            pc.front(5);
            assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
            for _ in 0..2 {
                pc.front(77);
                until("slower", || pc.dpi() == 1800 && pc.speed() == -0.5);
                assert!(mice.file.exists());
                pc.front(0);
                until("back", || !mice.file.exists());
                assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
                pc.at("9000:9000\n");
            }
            // the game ends while it's in front
            pc.front(77);
            until("slower again", || pc.dpi() == 1800);
        });
        assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
        assert!(!mice.file.exists());
        // the keyboard's own pointer was left alone, and no script stays in KWin
        assert_eq!(*pc.speeds[1].lock().unwrap(), 0.0);
        assert!(pc.scripts.lock().unwrap().is_empty());
        // said once
        drop(tx);
        let notes: Vec<_> = notes.iter().collect();
        assert_eq!(notes, ["The mouse is at 1800 DPI in the game."]);
    }

    #[test]
    fn a_script_that_never_runs_is_loaded_again() {
        let (pc, bus, told) = pc(1, true);
        let mut front = Front::open(Some((bus, told)), pc.folder.path()).unwrap();
        let from = std::time::Instant::now();
        let said = std::iter::from_fn(|| Some(front.next(WAKE).unwrap()))
            .take_while(|_| from.elapsed() < Duration::from_secs(10))
            .find_map(|told| told);
        assert_eq!(said, Some(5));
        assert_eq!(pc.scripts.lock().unwrap().len(), 2);
        drop(front);
        assert!(pc.scripts.lock().unwrap().is_empty());
    }

    #[test]
    fn a_pointer_that_speeds_up_by_itself_is_left_alone() {
        let (pc, bus, _told) = pc(0, false);
        let mice = pc.mice(Some(bus), 1);
        mice.enter(Dpi(1800, 1800)).unwrap();
        assert_eq!((pc.dpi(), pc.speed()), (1800, -0.9));
        mice.leave();
        assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
    }

    #[test]
    fn two_games_hand_the_mouse_over() {
        let (pc, bus, _told) = pc(0, true);
        let (a, b) = (pc.mice(Some(bus.clone()), 1), pc.mice(Some(bus), 2));
        a.enter(Dpi(1800, 1800)).unwrap();
        // the second game hears of its window first
        b.enter(Dpi(900, 900)).unwrap();
        a.leave();
        assert_eq!((pc.dpi(), pc.speed()), (900, 0.0));
        b.leave();
        assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
    }

    #[test]
    fn a_crash_is_undone_by_whoever_comes_next() {
        let (pc, bus, _told) = pc(0, true);
        pc.mice(Some(bus.clone()), 1)
            .enter(Dpi(1800, 1800))
            .unwrap();
        let next = pc.mice(Some(bus), 2);
        // it still plays
        assert!(!next.restore(|_| true));
        assert_eq!(pc.dpi(), 1800);
        // unplugged: kept for later
        let part = pc.dpi_file().parent().unwrap().to_path_buf();
        let away = pc.folder.path().join("away");
        std::fs::rename(&part, &away).unwrap();
        assert!(!next.restore(|_| false));
        assert!(next.file.exists());
        std::fs::rename(&away, &part).unwrap();
        assert!(next.restore(|_| false));
        assert_eq!((pc.dpi(), pc.speed()), (9000, -0.9));
        assert!(!next.restore(|_| false));
    }

    #[test]
    fn a_mouse_that_cant_be_set_is_told_and_left() {
        let (pc, _bus, _told) = pc(0, true);
        let mice = pc.mice(None, 1);
        // what it's at isn't known: it couldn't be put back
        pc.at("0:0\n");
        assert_eq!(
            mice.enter(Dpi(1800, 1800)).unwrap_err(),
            "the mouse doesn't tell its DPI"
        );
        std::fs::remove_file(pc.dpi_file()).unwrap();
        assert_eq!(
            mice.enter(Dpi(1800, 1800)).unwrap_err(),
            "there is no mouse whose DPI can be set"
        );
        assert!(!mice.file.exists());
    }

    /// A session that is asked to end while its game is in front.
    #[test]
    #[ignore = "started by the test below"]
    fn plays_until_it_is_asked_to_end() {
        let (pc, bus, told) = pc(0, true);
        let mice = pc.mice(Some(bus.clone()), 1);
        let front = Front::open(Some((bus, told)), pc.folder.path()).unwrap();
        pc.front(77);
        let signals = Signals::hold();
        let never = AtomicBool::new(false);
        follow(
            front,
            &mice,
            Dpi(1800, 1800),
            &|pid| pid == 77,
            &never,
            &|_| {},
        );
        assert_eq!(pc.speed(), -0.9);
        drop(signals);
        panic!("still here");
    }

    #[test]
    fn asked_to_end_it_puts_the_mouse_back_first() {
        use std::os::unix::process::ExitStatusExt as _;
        let d = tempfile::tempdir().unwrap();
        let mut session = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact"])
            .arg("mouse::tests::plays_until_it_is_asked_to_end")
            .env("TMPDIR", d.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // its PC is a folder in there
        let of = |file: &str| {
            let all = std::fs::read_dir(d.path()).unwrap().flatten();
            all.map(|e| e.path().join(file)).find(|f| f.exists())
        };
        let first = |bytes: [u8; 2]| {
            let dpi = of("driver/0003:1532:0099.0003/dpi");
            dpi.is_some_and(|f| std::fs::read(f).unwrap().starts_with(&bytes))
        };
        until("slower", || first(1800u16.to_be_bytes()));
        // SAFETY: the process started above
        unsafe { libc::kill(session.id() as i32, libc::SIGTERM) };
        // it ends as it was asked to, after that
        assert_eq!(session.wait().unwrap().signal(), Some(libc::SIGTERM));
        assert!(first(9000u16.to_be_bytes()));
        assert_eq!(of("state/mouse.json"), None);
    }
}
