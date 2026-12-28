//! What a running game's window does: minimised, not answering, or gone while the game still runs. A
//! game that hangs while it closes minimises its window and stays, and looks closed.
//!
//! Whether a window answers is asked as desktops do (`_NET_WM_PING`): the thread that draws the
//! window sends the question back, or doesn't when it hangs. Games run by Proton have such windows
//! (X11 ones). Of a game's own Wayland window, or one inside Gamescope, nothing is known: nothing is
//! said then.

use crate::runs;
use ludrift_core::playing::Look;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt, EventMask, Window,
};
use x11rb::rust_connection::RustConnection;

/// How often the window is looked at.
const EVERY: Duration = Duration::from_secs(2);

/// Without an answer for this long, the window is stuck. Games load without answering too, seldom
/// this long.
const STUCK: Duration = Duration::from_secs(15);

/// Without a window for this long, it's gone: a game can close one to open another.
const GONE: Duration = Duration::from_secs(30);

/// Stuck or gone for this long more, with something else in front, whoever plays is told.
const TELL: Duration = Duration::from_secs(15);

/// The game's window as it is at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    minimised: bool,
    /// It's the one in front.
    active: bool,
    /// How long it has owed an answer.
    silent: Duration,
}

/// Something changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct News {
    pub look: Look,
    /// The game may look closed to whoever plays, and isn't.
    pub unseen: bool,
}

impl News {
    /// What to tell them.
    pub fn why(&self) -> &'static str {
        match self.look {
            Look::Gone => "It has no window any more.",
            Look::Stuck => "Its window isn't responding.",
            Look::Minimised => "Its window is minimised.",
            Look::Fine => "Its window is open.",
        }
    }
}

/// Makes news of what is seen.
#[derive(Default)]
struct Judge {
    look: Look,
    /// Since when it's at that.
    since: Option<Instant>,
    /// When its window was last seen.
    seen: Option<Instant>,
    /// Told already, this time.
    told: bool,
}

impl Judge {
    fn judge(&mut self, seen: Option<Seen>, now: Instant) -> Option<News> {
        let look = match seen {
            Some(s) if s.silent >= STUCK => Look::Stuck,
            Some(s) if s.minimised => Look::Minimised,
            Some(_) => Look::Fine,
            None => match self.seen {
                Some(at) if now.duration_since(at) >= GONE => Look::Gone,
                // a moment without one, or never one: nothing to say
                _ => self.look,
            },
        };
        if seen.is_some() {
            self.seen = Some(now);
        }
        let changed = look != self.look;
        if changed {
            (self.look, self.since, self.told) = (look, Some(now), false);
        }
        let long = self.since.is_some_and(|t| now.duration_since(t) >= TELL);
        let away = !seen.is_some_and(|s| s.active);
        let unseen = matches!(look, Look::Stuck | Look::Gone) && long && away && !self.told;
        self.told |= unseen;
        (changed || unseen).then_some(News { look, unseen })
    }
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_PING,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
    }
}

/// Looks at the desktop's X11 windows.
pub struct Eyes {
    x: RustConnection,
    root: Window,
    atoms: Atoms,
    /// The windows that were asked, and since when they owe an answer.
    asked: HashMap<Window, Instant>,
    /// Goes with each question, never 0 (the desktop's own have the time there).
    count: u32,
}

pub type Failed = Box<dyn std::error::Error>;

impl Eyes {
    /// `None` without an X11 desktop.
    pub fn open(display: Option<&str>) -> Option<Eyes> {
        let (x, screen) = x11rb::connect(display).ok()?;
        let root = x.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&x).ok()?.reply().ok()?;
        // the answers go to the root window
        let hear = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        x.change_window_attributes(root, &hear).ok()?.check().ok()?;
        Some(Eyes {
            x,
            root,
            atoms,
            asked: HashMap::new(),
            count: 0,
        })
    }

    /// A property's numbers; none when the window has no such property, or is gone.
    fn numbers(&self, of: Window, property: u32) -> Result<Vec<u32>, Failed> {
        let any = AtomEnum::ANY;
        let asked = self.x.get_property(false, of, property, any, 0, 4096)?;
        match asked.reply() {
            Ok(r) => Ok(r.value32().map(Iterator::collect).unwrap_or_default()),
            Err(x11rb::errors::ReplyError::X11Error(_)) => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// The process whose window is in front; 0 when it's no X11 window, or doesn't say.
    pub fn active(&self) -> Result<i32, Failed> {
        // the answers other windows give aren't for this
        while self.x.poll_for_event()?.is_some() {}
        let front = self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)?;
        let Some(w) = front.first().filter(|w| **w != 0) else {
            return Ok(0);
        };
        let pid = self.numbers(*w, self.atoms._NET_WM_PID)?;
        Ok(pid
            .first()
            .and_then(|p| i32::try_from(*p).ok())
            .unwrap_or(0))
    }

    fn area(&self, of: Window) -> Result<u32, Failed> {
        match self.x.get_geometry(of)?.reply() {
            Ok(g) => Ok(u32::from(g.width) * u32::from(g.height)),
            Err(x11rb::errors::ReplyError::X11Error(_)) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    /// The game's window: the largest of its biggest process. `size` is a process's memory when it's
    /// the game's.
    fn look(&mut self, size: &dyn Fn(i32) -> Option<u64>) -> Result<Option<Seen>, Failed> {
        while let Some(e) = self.x.poll_for_event()? {
            if let Event::ClientMessage(m) = e
                && m.type_ == self.atoms.WM_PROTOCOLS
                && m.format == 32
                && m.data.as_data32()[0] == self.atoms._NET_WM_PING
            {
                self.asked.remove(&m.data.as_data32()[2]);
            }
        }
        let all = self.numbers(self.root, self.atoms._NET_CLIENT_LIST)?;
        self.asked.retain(|w, _| all.contains(w));
        let mut game: Option<((u64, u32), Window)> = None;
        for w in all {
            let pid = self.numbers(w, self.atoms._NET_WM_PID)?.first().copied();
            let Some(size) = pid.and_then(|p| size(i32::try_from(p).ok()?)) else {
                continue;
            };
            let rank = (size, self.area(w)?);
            if game.is_none_or(|(best, _)| rank > best) {
                game = Some((rank, w));
            }
        }
        let Some((_, w)) = game else {
            return Ok(None);
        };
        let now = Instant::now();
        let silent = self.asked.get(&w).map_or(Duration::ZERO, |t| now - *t);
        if !self.asked.contains_key(&w)
            && self
                .numbers(w, self.atoms.WM_PROTOCOLS)?
                .contains(&self.atoms._NET_WM_PING)
        {
            self.count = self.count.wrapping_add(1).max(1);
            let ping = [self.atoms._NET_WM_PING, self.count, w, 0, 0];
            let ask = ClientMessageEvent::new(32, w, self.atoms.WM_PROTOCOLS, ping);
            self.x
                .send_event(false, w, EventMask::NO_EVENT, ask)?
                .ignore_error();
            self.x.flush()?;
            self.asked.insert(w, now);
        }
        let state = self.numbers(w, self.atoms._NET_WM_STATE)?;
        let active = self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)?;
        Ok(Some(Seen {
            minimised: state.contains(&self.atoms._NET_WM_STATE_HIDDEN),
            active: active.first() == Some(&w),
            silent,
        }))
    }
}

/// Looks at a play session's window until this is dropped.
pub struct Watch {
    news: Receiver<News>,
    /// Dropped with this: the thread ends.
    _ends: Sender<()>,
}

impl Watch {
    /// `steam` is a Steam game's id (its Steam runs in the same session).
    pub fn start(session: u32, steam: Option<String>) -> Watch {
        let (tx, news) = channel();
        let (ends, ended) = channel::<()>();
        std::thread::spawn(move || {
            let Some(mut eyes) = Eyes::open(None) else {
                return;
            };
            let mut judge = Judge::default();
            let size = |pid| runs::size_in_game(pid, session, steam.as_deref());
            while ended.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
                // the desktop is gone: nothing is known from here on
                let Ok(seen) = eyes.look(&size) else {
                    let _ = tx.send(News {
                        look: Look::Fine,
                        unseen: false,
                    });
                    return;
                };
                if let Some(n) = judge.judge(seen, Instant::now())
                    && tx.send(n).is_err()
                {
                    return;
                }
            }
        });
        Watch { news, _ends: ends }
    }

    /// What changed since the last time.
    pub fn news(&self) -> Vec<News> {
        self.news.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use x11rb::protocol::xproto::{CreateWindowAux, PropMode, WindowClass};
    use x11rb::wrapper::ConnectionExt as _;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn seen(minimised: bool, active: bool, silent: u64) -> Option<Seen> {
        Some(Seen {
            minimised,
            active,
            silent: S(silent),
        })
    }

    fn news(look: Look, unseen: bool) -> Option<News> {
        Some(News { look, unseen })
    }

    #[test]
    fn a_game_that_hangs_while_it_closes_is_told_once() {
        let (mut j, t) = (Judge::default(), Instant::now());
        assert_eq!(j.judge(seen(false, true, 0), t), None);
        assert_eq!(
            j.judge(seen(true, false, 2), t + S(2)),
            news(Look::Minimised, false)
        );
        assert_eq!(j.judge(seen(true, false, 14), t + S(14)), None);
        assert_eq!(
            j.judge(seen(true, false, 16), t + S(16)),
            news(Look::Stuck, false)
        );
        assert_eq!(j.judge(seen(true, false, 28), t + S(28)), None);
        assert_eq!(
            j.judge(seen(true, false, 32), t + S(32)),
            news(Look::Stuck, true)
        );
        assert_eq!(j.judge(seen(true, false, 60), t + S(60)), None);
        // it answers again
        assert_eq!(
            j.judge(seen(false, true, 0), t + S(62)),
            news(Look::Fine, false)
        );
    }

    #[test]
    fn a_long_load_in_front_is_not_told() {
        let (mut j, t) = (Judge::default(), Instant::now());
        assert_eq!(j.judge(seen(false, true, 20), t), news(Look::Stuck, false));
        assert_eq!(j.judge(seen(false, true, 80), t + S(60)), None);
        // left for something else, still stuck
        assert_eq!(
            j.judge(seen(false, false, 82), t + S(62)),
            news(Look::Stuck, true)
        );
    }

    #[test]
    fn a_window_that_goes_is_told_after_a_while() {
        // never one (Wayland, Gamescope): nothing is known
        let (mut j, t) = (Judge::default(), Instant::now());
        assert_eq!(j.judge(None, t + S(600)), None);
        j.judge(seen(false, true, 0), t);
        assert_eq!(j.judge(None, t + S(20)), None);
        assert_eq!(j.judge(None, t + S(30)), news(Look::Gone, false));
        assert_eq!(j.judge(None, t + S(46)), news(Look::Gone, true));
        assert_eq!(j.judge(None, t + S(90)), None);
        // a launcher closing before the game opens
        let mut j = Judge::default();
        j.judge(seen(false, true, 0), t);
        j.judge(None, t + S(20));
        assert_eq!(j.judge(seen(false, true, 0), t + S(25)), None);
    }

    /// An X server nobody sees; ended when dropped.
    struct Server(Child);

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// `None` where Xvfb isn't installed.
    fn server() -> Option<(Server, String)> {
        use std::io::BufRead;
        // it picks a free display by itself and prints it
        let mut child = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "640x480x24"])
            .args(["-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let out = child.stdout.take();
        let server = Server(child);
        let mut line = String::new();
        std::io::BufReader::new(out?).read_line(&mut line).ok()?;
        let n: u32 = line.trim().parse().ok()?;
        Some((server, format!(":{n}")))
    }

    /// A game's window, and the desktop's part of it (its list of windows, their states).
    struct Game {
        x: RustConnection,
        root: Window,
        atoms: Atoms,
        window: Window,
    }

    impl Game {
        fn open(display: &str, pid: u32) -> Game {
            let (x, screen) = x11rb::connect(Some(display)).unwrap();
            let root = x.setup().roots[screen].root;
            let atoms = Atoms::new(&x).unwrap().reply().unwrap();
            let window = x.generate_id().unwrap();
            let aux = CreateWindowAux::new();
            let kind = WindowClass::INPUT_OUTPUT;
            x.create_window(0, window, root, 0, 0, 300, 200, 0, kind, 0, &aux)
                .unwrap();
            let g = Game {
                x,
                root,
                atoms,
                window,
            };
            let a = g.atoms;
            g.set(window, a._NET_WM_PID, AtomEnum::CARDINAL, &[pid]);
            g.set(window, a.WM_PROTOCOLS, AtomEnum::ATOM, &[a._NET_WM_PING]);
            g.set(root, a._NET_CLIENT_LIST, AtomEnum::WINDOW, &[window]);
            g.set(root, a._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[window]);
            g
        }

        fn set(&self, of: Window, what: u32, kind: AtomEnum, to: &[u32]) {
            let how = PropMode::REPLACE;
            self.x
                .change_property32(how, of, what, kind, to)
                .unwrap()
                .check()
                .unwrap();
        }

        /// Sends the questions back, as Wine does. Gives how many there were.
        fn answer(&self) -> usize {
            // whatever was sent before this has arrived
            self.x.sync().unwrap();
            let mut n = 0;
            while let Some(e) = self.x.poll_for_event().unwrap() {
                if let Event::ClientMessage(mut m) = e {
                    m.window = self.root;
                    let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                    self.x.send_event(false, self.root, to, m).unwrap();
                    n += 1;
                }
            }
            self.x.sync().unwrap();
            n
        }
    }

    /// What is seen of a real program's window: `LUDRIFT_DEV_PID`, for `LUDRIFT_DEV_SECONDS`.
    #[test]
    #[ignore = "for looking at a real window"]
    fn dev_look() {
        let of = |k: &str| std::env::var(k).ok()?.parse::<i32>().ok();
        let (pid, seconds) = (of("LUDRIFT_DEV_PID").unwrap(), of("LUDRIFT_DEV_SECONDS"));
        let mut eyes = Eyes::open(None).expect("no X11 desktop");
        let mut judge = Judge::default();
        for s in 0..seconds.unwrap_or(10) {
            let seen = eyes.look(&|p| (p == pid).then_some(1)).unwrap();
            println!("{s:>3} s {seen:?} {:?}", judge.judge(seen, Instant::now()));
            std::thread::sleep(S(1));
        }
    }

    #[test]
    fn a_window_that_answers_and_one_that_does_not() {
        let Some((_server, display)) = server() else {
            eprintln!("no Xvfb here: not tested");
            return;
        };
        let mut eyes = Eyes::open(Some(&display)).unwrap();
        let ours = |pid| (pid == 77).then_some(5);
        assert_eq!(eyes.look(&ours).unwrap(), None);
        let game = Game::open(&display, 77);

        let first = eyes.look(&ours).unwrap().unwrap();
        assert_eq!(first, seen(false, true, 0).unwrap());
        assert_eq!(game.answer(), 1);
        std::thread::sleep(Duration::from_millis(60));
        // answered: nothing owed, and asked again
        assert_eq!(eyes.look(&ours).unwrap().unwrap().silent, Duration::ZERO);
        std::thread::sleep(Duration::from_millis(60));
        // not answered: owed since then, and not asked twice
        let owed = eyes.look(&ours).unwrap().unwrap().silent;
        assert!(owed >= Duration::from_millis(60), "{owed:?}");
        std::thread::sleep(Duration::from_millis(60));
        assert!(eyes.look(&ours).unwrap().unwrap().silent > owed);
        assert_eq!(game.answer(), 1);
        assert_eq!(eyes.look(&ours).unwrap().unwrap().silent, Duration::ZERO);

        let a = game.atoms;
        let hidden = [a._NET_WM_STATE_HIDDEN];
        game.set(game.window, a._NET_WM_STATE, AtomEnum::ATOM, &hidden);
        game.set(game.root, a._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[0]);
        let s = eyes.look(&ours).unwrap().unwrap();
        assert_eq!((s.minimised, s.active), (true, false));

        assert_eq!(eyes.active().unwrap(), 0);
        let front = [game.window];
        game.set(game.root, a._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &front);
        assert_eq!(eyes.active().unwrap(), 77);

        // another program's windows aren't the game's
        assert_eq!(eyes.look(&|_| None).unwrap(), None);
        // listed, and gone meanwhile
        game.x.destroy_window(game.window).unwrap().check().unwrap();
        assert_eq!(eyes.look(&ours).unwrap(), None);
    }
}
