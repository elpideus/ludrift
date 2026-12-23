//! Your own games from an installer: Ludrift makes the game's prefix, runs the installer in it, by
//! itself where that kind can ([`ludrift_installers`]) or with its own window, and finds what to
//! start. The game goes to `<library>/PC_Games/Custom/<Game>`; one whose installer has its own mind
//! stays where it was put, in the prefix.
//!
//! The game is in the library from the start, so its progress, Stop and the settings it runs with are
//! as any other's. When its first install fails, it leaves again, with what was written. One that was
//! uninstalled and is added again is the same game, with its playtime and settings.

use crate::care::{self, Hold, Work};
use crate::model::Copy;
use crate::screen::Screen;
use crate::sound::{self, Sound};
use crate::{db, folders, launch, prefix, queries, runs, umu};
use ludrift_core::{Context, Event, Question, STOPPED, files};
use ludrift_installers::programs::{self, Places, Program};
use ludrift_installers::{self as installers, Choices, Look};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The installer a game came in, and what was chosen in it: kept, to install it again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installer {
    pub file: PathBuf,
    #[serde(flatten)]
    pub choices: Choices,
    /// With its own window, even where it can install by itself.
    pub own_window: bool,
}

/// A game to install.
pub struct Ask {
    pub installer: Installer,
    /// None: the name the installer has.
    pub name: Option<String>,
    /// The library it goes to; none: the one offered first.
    pub to: Option<String>,
    /// The Proton build it's installed and played with; none: Ludrift's default.
    pub runtime: Option<String>,
}

/// What an installer put there.
#[derive(Debug, Serialize)]
pub struct Installed {
    /// The game, for commands: `#12`.
    pub id: i64,
    pub game: String,
    /// Where it is.
    pub folder: Option<PathBuf>,
    /// What starts it now: the likeliest of `programs`.
    pub program: Option<PathBuf>,
    /// The programs found, the likeliest first.
    pub programs: Vec<Program>,
}

/// The variable an installer's processes carry, with its game's id.
const MARK: &str = "LUDRIFT_INSTALLS";

/// The installers with their own window open now, by game, and whether the user said they're done
/// with it.
static OPEN: Mutex<BTreeMap<i64, bool>> = Mutex::new(BTreeMap::new());

fn open_windows() -> std::sync::MutexGuard<'static, BTreeMap<i64, bool>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The user is done with an installer's own window: what's still open of it is closed, and the
/// install goes on.
pub fn done(game: i64, name: &str) -> Result<(), String> {
    match open_windows().get_mut(&game) {
        Some(done) => {
            *done = true;
            Ok(())
        }
        None => Err(format!("No installer of {name} is open.")),
    }
}

/// Adds a game by its installer. It takes as long as the installer; its progress shows in Downloads.
pub fn install(cx: &Context, ask: Ask) -> Result<Installed, String> {
    let look = look(&ask.installer)?;
    if !look.kind.installs() {
        return Err(format!(
            "{} is the program itself, not an installer: add it as it is.",
            ask.installer.file.display()
        ));
    }
    let name = ask.name.as_deref().unwrap_or(&look.name).trim().to_string();
    if name.is_empty() {
        return Err("The game needs a name.".into());
    }
    let library = folders::choose(ask.to.as_deref())?;
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let known = queries::uninstalled_custom(&conn, &name)?;
    if let Some(game) = known {
        care::busy(game, &name)?;
    }
    let game = known.map_or_else(|| queries::new_custom(&conn, &name), Ok)?;
    // the installer it came in before
    let before = match known {
        Some(game) => {
            let copy = own_copy(&conn, game)?;
            queries::installer(&conn, &copy.store_id)?.map(|i| (copy.store_id, i))
        }
        None => None,
    };
    let forget = |why: String| {
        match (known, &before) {
            (None, _) => drop(queries::remove_custom(&conn, game)),
            (_, Some((id, i))) => drop(queries::set_installer(&conn, id, Some(i))),
            _ => {}
        }
        changed(cx, None);
        why
    };
    let copy = own_copy(&conn, game).map_err(forget)?;
    match &ask.runtime {
        Some(build) => pick_runtime(cx, &copy, &name, Some(build)).map_err(forget)?,
        // the one it had before was picked for the install that's gone
        None if known.is_some() => drop(pick_runtime(cx, &copy, &name, None)),
        None => {}
    }
    let kept = serde_json::to_string(&ask.installer).unwrap_or_default();
    queries::set_installer(&conn, &copy.store_id, Some(&kept)).map_err(forget)?;
    changed(cx, Some(game));
    work(cx, game, &name, &copy, &look, &ask.installer, &library).map_err(forget)
}

/// What the installer is. One that looks like any other program is an installer when its window is
/// asked for: the user knows.
fn look(installer: &Installer) -> Result<Look, String> {
    let mut look = installers::look(&installer.file)?;
    if look.kind == installers::Kind::Windows && installer.own_window {
        look.kind = installers::Kind::Installer;
    }
    Ok(look)
}

/// Installs one of your own games again, from the installer it came in, as it was chosen then.
pub fn again(
    cx: &Context,
    game: i64,
    name: &str,
    copy: &Copy,
    library: &Path,
) -> Result<Installed, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let installer: Installer = queries::installer(&conn, &copy.store_id)?
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| format!("{name} came in no installer."))?;
    if !installer.file.is_file() {
        return Err(format!(
            "Its installer isn't there any more: {}",
            installer.file.display()
        ));
    }
    let look = look(&installer)?;
    work(cx, game, name, copy, &look, &installer, library)
}

/// Sets the Proton build one of your own games runs with; none: Ludrift's default.
pub(crate) fn pick_runtime(
    cx: &Context,
    copy: &Copy,
    name: &str,
    build: Option<&str>,
) -> Result<(), String> {
    cx.call(
        "settings.set",
        serde_json::json!({ "store": copy.store, "store_id": copy.store_id, "name": name,
            "values": { "runtime": build } }),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub(crate) fn own_copy(conn: &rusqlite::Connection, game: i64) -> Result<Copy, String> {
    queries::info(conn, game)?
        .copies
        .into_iter()
        .find(|c| c.store == "custom")
        .ok_or_else(|| "it isn't one of your own games".into())
}

fn changed(cx: &Context, game: Option<i64>) {
    cx.emit(Event::new(
        "library.changed",
        serde_json::json!({ "game": game }),
    ));
}

/// One install, from the license to what starts the game.
fn work(
    cx: &Context,
    game: i64,
    name: &str,
    copy: &Copy,
    look: &Look,
    installer: &Installer,
    library: &Path,
) -> Result<Installed, String> {
    let hold = Hold::on(game, name, Work::Install)?.by_own_installer();
    let result = attempt(cx, game, name, copy, look, installer, library, &hold);
    cx.emit(Event::new(
        "downloads.progress",
        serde_json::json!({ "name": name, "what": Work::Install, "done": 1, "total": 1,
            "ok": result.is_ok() }),
    ));
    if result.is_ok() {
        folders::remember(library);
        changed(cx, Some(game));
    }
    if !hold.stopped() {
        let told = result.as_ref().map(|_| ()).map_err(String::clone);
        care::tell(cx, name, copy, Work::Install, &told);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn attempt(
    cx: &Context,
    game: i64,
    name: &str,
    copy: &Copy,
    look: &Look,
    installer: &Installer,
    library: &Path,
    hold: &Hold,
) -> Result<Installed, String> {
    let show = |what: &str, done: u64, total: u64| {
        cx.emit(Event::new(
            "downloads.progress",
            // "muted": whether its music is, for the button that does it
            serde_json::json!({ "name": name, "what": what, "done": done, "total": total,
                "muted": sound::muted() }),
        ));
    };
    let by_itself = look.by_itself && !installer.own_window;
    // its own window asks this itself
    if let Some(license) = look.license.as_ref().filter(|_| by_itself) {
        let asked = Question {
            game: name.to_string(),
            title: format!("{name}: license"),
            text: license.clone(),
            url: String::new(),
        };
        if !launch::ask(cx, &asked) {
            return Err("Its license wasn't accepted.".into());
        }
    }
    let custom = library.join("PC_Games/Custom");
    std::fs::create_dir_all(&custom).map_err(|e| format!("{}: {e}", custom.display()))?;
    if let (Some(size), Some((free, _))) = (look.size_bytes, files::space(&custom))
        && size > free
    {
        return Err(format!(
            "There isn't enough room in {}: it needs {:.1} GB, {:.1} GB is free.",
            library.display(),
            size as f64 / 1e9,
            free as f64 / 1e9
        ));
    }
    // what's left of an install that was cut short with Ludrift itself
    close(&format!("{MARK}={game}"));
    // a folder of its own, made now: what goes when the install fails is only what it wrote
    let folder = new_folder(&custom, name, game)?;
    let unfinished = unfinished(&folder);
    let _ = std::fs::write(&unfinished, game.to_string());
    // a prefix that's there already has saves: only one made for this install goes with it
    let prefix = umu::prefix_dir(name);
    let new_prefix = prefix.symlink_metadata().is_err();
    if !new_prefix {
        prefix::forget_gone(&prefix);
    }
    let started = Instant::now();
    let mut tries = 1;
    let ran = loop {
        let ran = in_prefix(cx, game, name, copy, look, installer, &folder, hold, &show);
        let again = ran.as_ref().err().is_some_and(|e| e == UNLUCKY)
            && by_itself
            && tries < TRIES
            && started.elapsed() < TRYING;
        if !again {
            break ran;
        }
        tries += 1;
        eprintln!("ludrift: {name}'s unpacker crashed: try {tries}");
        // from the start, as if it had never been there
        let _ = std::fs::remove_dir_all(&folder);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            break Err(format!("{}: {e}", folder.display()));
        }
        prefix::forget_gone(&prefix);
    };
    if ran.is_err() {
        let _ = std::fs::remove_dir_all(&folder);
        if new_prefix {
            let _ = std::fs::remove_dir_all(&prefix);
        }
    }
    let _ = std::fs::remove_file(&unfinished);
    let (prefix, programs) = ran?;
    let best = programs.first();
    // where the game ended up: its folder, or one in the prefix
    let filled = std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_some());
    let place = match filled {
        true => Some(folder.clone()),
        false => {
            let _ = std::fs::remove_dir(&folder);
            best.and_then(|p| folder_in_prefix(&prefix, &p.path))
        }
    };
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let id = &copy.store_id;
    if let Some(p) = best {
        queries::set_program(&conn, id, &p.path, &p.args, p.working_dir.as_deref())?;
    }
    if let Some(place) = &place {
        queries::set_folder(&conn, id, Some(place))?;
        queries::set_place(&conn, id, Some(place), Some(prefix::dir_size(place)))?;
    }
    Ok(Installed {
        id: game,
        game: name.to_string(),
        folder: place,
        program: best.map(|p| p.path.clone()),
        programs,
    })
}

/// Beside a game's folder while its installer fills it, with the game's id: one that's still there
/// later tells that the folder is half a game.
fn unfinished(folder: &Path) -> PathBuf {
    folder.with_file_name(format!(
        ".{}.installing",
        folder.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// A new folder for a game: its name, or with a number when that's taken. What an install of this
/// game that was cut short left there goes.
fn new_folder(custom: &Path, name: &str, game: i64) -> Result<PathBuf, String> {
    let plain = umu::folder_name(name);
    for n in 1..1000 {
        let folder = custom.join(match n {
            1 => plain.clone(),
            n => format!("{plain}_{n}"),
        });
        let told = |e: std::io::Error| format!("{}: {e}", folder.display());
        let half =
            std::fs::read_to_string(unfinished(&folder)).is_ok_and(|g| g == game.to_string());
        if half && folder.is_dir() && !folder.is_symlink() {
            std::fs::remove_dir_all(&folder).map_err(told)?;
        }
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            // an empty one is as good as new
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_none()) {
                    return Ok(folder);
                }
            }
            Err(e) => return Err(told(e)),
        }
    }
    Err(format!("{} is full of {plain}.", custom.display()))
}

/// Where a path is in a prefix's own drive for an installer that can't be given one with spaces:
/// a link there leads to it.
fn without_spaces(prefix: &Path, folder: &Path) -> Result<String, String> {
    let name = folder.file_name().unwrap_or_default();
    let link = prefix.join("drive_c/Games").join(name);
    let told = |e: std::io::Error| format!("{}: {e}", link.display());
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir).map_err(told)?;
    }
    if link.is_symlink() {
        std::fs::remove_file(&link).map_err(told)?;
    }
    std::os::unix::fs::symlink(folder, &link).map_err(told)?;
    Ok(format!("C:\\Games\\{}", name.to_string_lossy()))
}

/// Runs the installer in the game's prefix and looks for what it put there. Gives the prefix, and
/// the programs found.
#[allow(clippy::too_many_arguments)]
fn in_prefix(
    cx: &Context,
    game: i64,
    name: &str,
    copy: &Copy,
    look: &Look,
    installer: &Installer,
    folder: &Path,
    hold: &Hold,
    show: &dyn Fn(&str, u64, u64),
) -> Result<(PathBuf, Vec<Program>), String> {
    use std::io::Write as _;
    show("prepare", 0, 0);
    let stopped = || hold.stopped();
    let runtime = launch::chosen_runtime(cx, copy, name).map(|r| launch::fetched(cx, name, r));
    let env = umu::env_for(cx, name, runtime.as_deref());
    let prefix = umu::prefix_dir(name);
    let ready = umu::ready(cx, copy, name, &env, &stopped);
    if stopped() {
        return Err(STOPPED.into());
    }
    if let Err(e) = ready {
        eprintln!("ludrift: {name}'s prefix: {e}");
    }
    let umu = umu::umu(cx, env.get("PROTONPATH").map(String::as_str))?;
    let by_itself = look.by_itself && !installer.own_window;
    // NSIS takes no quotes around it, and Windows Installer loses them on the way through Proton
    let spaces = matches!(look.kind, installers::Kind::Nsis | installers::Kind::Msi)
        && folder.display().to_string().contains(' ');
    let to = match spaces {
        true => without_spaces(&prefix, folder)?,
        false => installers::windows_path(folder),
    };
    let command = installers::command(look, &installer.choices, &to, !by_itself);
    let before = programs::files(&prefix);
    let mark = format!("{MARK}={game}");

    let mut c = std::process::Command::new(&umu.program);
    c.arg(&command.program)
        .args(&command.args)
        .envs(&env)
        .envs(&umu.env)
        .env(MARK, game.to_string())
        .env(sound::NOT_KEPT.0, sound::NOT_KEPT.1)
        .env("PROTON_VERB", "waitforexitandrun")
        // Proton's helper for playing menus with a gamepad reads every window: slow, and not needed
        .env("PROTON_USE_XALIA", "0");
    if let Some(d) = look.file.parent() {
        c.current_dir(d);
    }
    let log_file = ludrift_core::dirs::state().join(format!("logs/{game}-install.log"));
    let _ = log_file.parent().map(std::fs::create_dir_all);
    let mut log = std::fs::File::create(&log_file).ok();

    if !by_itself && !spaces {
        // its window would ask whether to install into a folder that's already there
        let _ = std::fs::remove_dir(folder);
    }
    let _window = (!by_itself).then(|| Window::open(cx, game, name));
    let mut unseen = (by_itself && look.repack).then(|| Unseen::new(&prefix, &mark));
    // what goes wrong is in the log
    c.env("WINEDEBUG", "err+all,fixme-all");
    if let Some(u) = &unseen {
        match &u.screen {
            Some(s) => s.show(&mut c),
            None => eprintln!("ludrift: no screen to hide {name}'s installer on (Xvfb, Gamescope)"),
        }
    }
    let _sound = sound::muted().map(|_| Sound::of(&mark, || sound::muted() == Some(true)));
    let unlucky = Cell::new(false);
    let over = || {
        stopped()
            || unlucky.get()
            || open_windows().get(&game) == Some(&true)
            || unseen.as_ref().is_some_and(Unseen::over)
    };
    let total = look.size_bytes.filter(|_| by_itself).unwrap_or(0);
    let measured: Cell<Option<Instant>> = Cell::new(None);
    let measure = || {
        let due = measured
            .get()
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if due {
            let done = match total {
                0 => 0,
                // it's never all there before the installer says so
                t => prefix::dir_size(folder).min(t / 100 * 99),
            };
            if let Some(u) = &unseen {
                u.look(prefix::dir_size(folder));
            }
            // "installer": its own window is open, and the user goes through it
            show(if by_itself { "setup" } else { "installer" }, done, total);
            measured.set(Some(Instant::now()));
        }
    };
    let mut logged = 0;
    let mut counting = Counting::default();
    let status = ludrift_core::runner::follow(
        &mut c,
        &|| {
            measure();
            over()
        },
        |line| {
            if !unlucky.get() && counting.is_endless(line, Instant::now()) {
                unlucky.set(true);
                // at once: it would only go on crashing
                runs::end(&runs::marked(&mark), true);
            }
            let crash = is_crash(line);
            if let Some(u) = unseen.as_ref().filter(|_| crash) {
                u.crashed.set(true);
            }
            // one that goes wrong can say the same thing for ever
            if let Some(f) = log.as_mut().filter(|_| crash || logged < LOGGED) {
                logged += line.len();
                let _ = writeln!(f, "{line}");
            }
        },
    )
    .map_err(|e| format!("{}: {e}", umu.program.display()))?;
    // an installer can hand over to another program and end: its window is still there
    while !by_itself && !over() && runs::marked(&mark).into_iter().any(is_a_program) {
        measure();
        std::thread::sleep(Duration::from_millis(500));
    }
    // the user went on before it ended by itself
    let cut = over();
    let stuck = unseen.as_ref().is_some_and(|u| u.stuck.get());
    let crashed = unseen.as_ref().is_some_and(|u| u.crashed.get());
    if !stopped() {
        // its window is done with: what's left is Ludrift's
        show("setup", 0, 0);
    }
    close(&mark);
    let said = unseen.take().map(|u| u.end(log.as_mut()));
    if stopped() {
        return Err(STOPPED.into());
    }
    if let Some(f) = &mut log {
        let _ = writeln!(f, "ludrift: the installer ended: {status}");
    }
    if unlucky.get() {
        return Err(UNLUCKY.into());
    }
    let said = said
        .flatten()
        .map_or(String::new(), |s| format!(" It said: {s}"));
    // one that waits with the whole game there only offers something
    let whole = || installers::repack::missing(folder).is_some_and(|(gone, _)| gone == 0);
    if stuck && !whole() {
        return Err(match crashed {
            true => format!("Its installer crashed.{said} Try again, or try its own window."),
            false => format!(
                "Its installer stopped going on: it may be asking something.{said} Try its own window."
            ),
        });
    }
    let found = programs::find(
        name,
        &Places {
            folder,
            prefix: &prefix,
            before: &before,
            starts: &look.starts,
        },
    );
    let filled = std::fs::read_dir(folder).is_ok_and(|mut d| d.next().is_some());
    match (found.is_empty() && !filled, by_itself) {
        (true, true) => Err(match status.code().filter(|c| *c != 0) {
            Some(c) => format!(
                "Its installer ended with error {c} and installed nothing. Try its own window."
            ),
            None => "Its installer installed nothing by itself. Try its own window.".into(),
        }),
        (true, false) => Err("Nothing was installed.".into()),
        _ => match unfinished_game(look, &found, folder, by_itself, cut, status.code()) {
            Some(why) => Err(why + &said),
            None => Ok((prefix, found)),
        },
    }
}

/// Why what an installer left is only part of the game, when it is: it says itself what starts the
/// game, and a repack lists its files. `cut`: it was closed before it ended.
fn unfinished_game(
    look: &Look,
    found: &[Program],
    folder: &Path,
    by_itself: bool,
    cut: bool,
    code: Option<i32>,
) -> Option<String> {
    let error = code.filter(|c| *c != 0 && !cut);
    let ended = match error {
        Some(c) => format!("Its installer stopped with error {c}"),
        None => "Its installer ended".to_string(),
    };
    let then = match (by_itself, look.repack) {
        (true, _) => " Try its own window.",
        (_, true) => " If its window offers to use less memory, turn that on.",
        _ => "",
    };
    let starts = &look.starts;
    if !starts.is_empty() && !found.iter().any(|p| programs::is_one_of(&p.path, starts)) {
        return Some(format!(
            "{ended} before the game was there: {} is missing.{then}",
            starts[0].replace('\\', "/")
        ));
    }
    // Inno Setup ends with 0 when all went well. A window's error may come from closing it.
    if by_itself && look.kind == installers::Kind::Inno && error.is_some() {
        return Some(format!("{ended} before it was done.{then}"));
    }
    if look.repack && (cut || code != Some(0)) {
        let (gone, all) = installers::repack::missing(folder).filter(|(gone, _)| *gone > 0)?;
        return Some(format!(
            "{ended} before it was done: {gone} of the game's {all} files are missing.{then}"
        ));
    }
    None
}

/// A repack's installer at work on a screen nobody sees. Once the game is there it would open what
/// waits for someone (a check of the files, a website): it's over then.
struct Unseen {
    screen: Option<Screen>,
    mark: String,
    prefix: PathBuf,
    done: Cell<bool>,
    stuck: Cell<bool>,
    /// A program of its crashed. What crashed can go on playing its music.
    crashed: Cell<bool>,
    seen: RefCell<Seen>,
}

/// What an installer had done when it was last looked at.
struct Seen {
    at: Instant,
    worked: HashMap<i32, u64>,
    moved: HashMap<i32, u64>,
    bytes: u64,
    /// When it last did something.
    busy: Instant,
}

impl Unseen {
    fn new(prefix: &Path, mark: &str) -> Unseen {
        let _ = std::fs::remove_file(setup_log(prefix));
        Unseen {
            screen: Screen::new(),
            mark: mark.to_string(),
            prefix: prefix.to_path_buf(),
            done: Cell::new(false),
            stuck: Cell::new(false),
            crashed: Cell::new(false),
            seen: RefCell::new(Seen {
                at: Instant::now(),
                worked: HashMap::new(),
                moved: HashMap::new(),
                bytes: 0,
                busy: Instant::now(),
            }),
        }
    }

    fn over(&self) -> bool {
        self.done.get() || self.stuck.get()
    }

    /// Looks at how far it is; `bytes`: what's in the game's folder.
    fn look(&self, bytes: u64) {
        self.done
            .set(self.done.get() || installers::repack::is_done(&read(&setup_log(&self.prefix))));
        let mut seen = self.seen.borrow_mut();
        if seen.at.elapsed() < Duration::from_secs(20) {
            return;
        }
        let all = runs::marked(&self.mark);
        let (worked, moved) = (runs::worked(&all), runs::moved(&all));
        if !seen.is_idle(&worked, &moved, bytes, seen.at.elapsed()) {
            seen.busy = Instant::now();
        }
        // unpacking keeps the processor and the disk busy: nothing for minutes is a question nobody
        // sees. After a crash there's no need to wait so long; a helper's needn't stop the rest.
        let patience = if self.crashed.get() { 30 } else { 180 };
        self.stuck
            .set(seen.busy.elapsed() > Duration::from_secs(patience));
        (seen.at, seen.bytes) = (Instant::now(), bytes);
        (seen.worked, seen.moved) = (worked, moved);
    }

    /// It has ended: its log goes to Ludrift's, and what it left in the prefix's temporary folder
    /// goes (it was closed before it could). Gives the last thing it would have told.
    fn end(self, log: Option<&mut std::fs::File>) -> Option<String> {
        use std::io::Write as _;
        let text = read(&setup_log(&self.prefix));
        if let Some(f) = log {
            let from = text.len().saturating_sub(100_000);
            let from = (from..=text.len()).find(|i| text.is_char_boundary(*i));
            let _ = writeln!(
                f,
                "ludrift: Setup's own log:\n{}",
                &text[from.unwrap_or(0)..]
            );
        }
        let _ = std::fs::remove_file(setup_log(&self.prefix));
        let users = std::fs::read_dir(self.prefix.join("drive_c/users"));
        for user in users.into_iter().flatten().flatten() {
            let temp = std::fs::read_dir(user.path().join("AppData/Local/Temp"));
            for e in temp.into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let setups = name.starts_with("is-") && name.ends_with(".tmp");
                if setups && e.file_type().is_ok_and(|t| t.is_dir()) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        installers::repack::message(&text)
    }
}

impl Seen {
    /// Whether next to nothing was done since, in `time`: under a tenth of one processor (its music
    /// takes some), under 50 kB read and written a second, and nothing new in the game's folder.
    fn is_idle(
        &self,
        worked: &HashMap<i32, u64>,
        moved: &HashMap<i32, u64>,
        bytes: u64,
        time: Duration,
    ) -> bool {
        let more = |now: &HashMap<i32, u64>, was: &HashMap<i32, u64>| -> u64 {
            now.iter()
                .map(|(pid, n)| n.saturating_sub(was.get(pid).copied().unwrap_or(0)))
                .sum()
        };
        let time = time.as_millis() as u64;
        bytes == self.bytes
            && more(worked, &self.worked) * 10 < time / 10
            && more(moved, &self.moved) < time * 50
    }
}

/// How often an installer is started again after its unpacker failed by chance ([`Counting`]), and
/// for how long: one that got far before may not get there again.
const TRIES: u32 = 12;
const TRYING: Duration = Duration::from_secs(20 * 60);

/// Why an install failed whose unpacker never got to unpack.
const UNLUCKY: &str = "Its unpacker crashed, as it does at times with Proton. Try again.";

/// Notices an unpacker that counts the memory without end. Many repacks' (FreeArc's) takes the
/// biggest piece of memory that's left, then the next, until there's none. Proton can refuse a piece
/// it gave a moment before, depending on where things are in memory, which is by chance at each
/// start: it's then asked for again and again, until the unpacker crashes ("stack overflow").
#[derive(Default)]
struct Counting {
    refused: u32,
    last: Option<Instant>,
}

impl Counting {
    /// Whether this line of Wine's makes it one. A count that ends has some 200 refused pieces, and
    /// there are a few for each archive.
    fn is_endless(&mut self, line: &str, now: Instant) -> bool {
        if line.contains("err:virtual:allocate_virtual_memory out of memory") {
            let before = self.last.replace(now);
            if before.is_none_or(|b| now.duration_since(b) > Duration::from_secs(2)) {
                self.refused = 0;
            }
            self.refused += 1;
        }
        self.refused > 10_000 || line.contains("wine: Unhandled stack overflow")
    }
}

/// How much of what an installer prints is kept, in bytes; its crashes are, whatever came before.
const LOGGED: usize = 4_000_000;

/// Whether a line is Wine telling that a program crashed.
fn is_crash(line: &str) -> bool {
    line.contains("wine: Unhandled ")
}

fn setup_log(prefix: &Path) -> PathBuf {
    prefix.join("drive_c").join(installers::SETUP_LOG)
}

/// A file's text, whatever it's written in; nothing when it isn't there.
fn read(file: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()).into_owned()
}

/// An installer's own window, from when it opens until the install goes on.
struct Window(i64);

impl Window {
    fn open(cx: &Context, game: i64, name: &str) -> Window {
        open_windows().insert(game, false);
        cx.emit(Event::new(
            "installer.window",
            serde_json::json!({ "game": game, "name": name }),
        ));
        Window(game)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        open_windows().remove(&self.0);
    }
}

/// Whether a process is a program of the installer's, not Wine's or the Linux runtime's own.
fn is_a_program(pid: i32) -> bool {
    const WINES: [&str; 16] = [
        "wineserver",
        "wine",
        "wine64",
        "wine-preloader",
        "wine64-preloade",
        "services.exe",
        "winedevice.exe",
        "plugplay.exe",
        "svchost.exe",
        "explorer.exe",
        "rpcss.exe",
        "tabtip.exe",
        "conhost.exe",
        "steam.exe",
        "wineboot.exe",
        "xalia.exe",
    ];
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    let name = name.trim().to_lowercase();
    // the programs of Windows end so, or are cut at 15 letters
    (name.ends_with(".exe") || name.len() == 15) && !WINES.contains(&name.as_str())
}

/// Ends what's left of an installer: it's waited for a little, then asked to close, then ended.
/// Nothing of it is left running in the prefix the game starts in.
fn close(mark: &str) {
    let started = Instant::now();
    loop {
        let left = runs::marked(mark);
        if left.is_empty() {
            return;
        }
        let waited = started.elapsed();
        if waited > Duration::from_secs(20) {
            return;
        } else if waited > Duration::from_secs(12) {
            runs::end(&left, true);
        } else if waited > Duration::from_secs(4) {
            runs::end(&left, false);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The folder of a game in its prefix, from its program: `Program Files/<Game>`, or the first one
/// on the drive. `None`: it's among things that aren't the game's.
fn folder_in_prefix(prefix: &Path, program: &Path) -> Option<PathBuf> {
    let drive = prefix.join("drive_c");
    let inside: Vec<_> = program
        .parent()?
        .strip_prefix(&drive)
        .ok()?
        .components()
        .collect();
    let first = inside.first()?.as_os_str().to_string_lossy().to_lowercase();
    let deep = match first.as_str() {
        "windows" => return None,
        // …/AppData/Local/Programs/<Game>: the folder the program is in
        "users" | "programdata" => inside.len().max(4),
        f if f.starts_with("program files") => 2,
        _ => 1,
    };
    (inside.len() >= deep).then(|| drive.join(inside[..deep].iter().collect::<PathBuf>()))
}

/// Uninstalls one of your own games: the folder its installer filled is deleted. Its prefix, with
/// its saves, stays; so does the game in the library.
pub fn uninstall(cx: &Context, game: i64, name: &str, copy: &Copy) -> Result<(), String> {
    let _hold = Hold::on(game, name, Work::Uninstall)?;
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let folder = queries::own(&conn, game)?
        .and_then(|o| o.folder)
        .ok_or_else(|| format!("Ludrift didn't install {name}."))?;
    let prefix = umu::prefix_dir(name);
    if folder.exists() {
        if !may_delete(
            &folder,
            &prefix,
            &ludrift_core::prefs::Prefs::load().library_folders(),
        ) {
            return Err(format!(
                "{} isn't a folder Ludrift made: nothing was deleted.",
                folder.display()
            ));
        }
        std::fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    queries::set_folder(&conn, &copy.store_id, None)?;
    changed(cx, Some(game));
    cx.emit(Event::new(
        "downloads.progress",
        serde_json::json!({ "name": name, "what": Work::Uninstall, "done": 1, "total": 1,
            "ok": true }),
    ));
    Ok(())
}

/// Measures one of your own games again, once it was played: many update themselves. Only one in a
/// folder its installer filled: beside a program added as it is, there may be more than the game.
/// Gives whether its size changed.
pub fn measure_again(game: i64) -> Result<bool, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let Some(own) = queries::own(&conn, game)? else {
        return Ok(false);
    };
    let Some(folder) = own.folder else {
        return Ok(false);
    };
    let size = prefix::dir_size(&folder);
    // nothing: its drive isn't there now
    Ok(size > 0 && queries::set_size(&conn, &own.store_id, &folder, size)?)
}

/// Only a game's own folder: right in a library's `PC_Games/Custom`, or inside its prefix's drive.
fn may_delete(folder: &Path, prefix: &Path, libraries: &[PathBuf]) -> bool {
    let plain = folder
        .components()
        .all(|c| !matches!(c, std::path::Component::ParentDir));
    let in_custom = libraries
        .iter()
        .any(|l| folder.parent() == Some(l.join("PC_Games/Custom").as_path()));
    let drive = prefix.join("drive_c");
    let in_drive = folder.strip_prefix(&drive).is_ok_and(|r| {
        let first = r
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase());
        first.is_some_and(|f| match f.as_str() {
            "windows" => false,
            "users" | "programdata" => r.components().count() > 3,
            f if f.starts_with("program files") => r.components().count() > 1,
            _ => true,
        })
    });
    plain && !folder.is_symlink() && (in_custom || in_drive)
}

/// The programs that may start one of your own games, the likeliest first.
pub fn programs_of(conn: &rusqlite::Connection, game: i64) -> Result<Vec<Program>, String> {
    let info = queries::info(conn, game)?;
    let own = info
        .own
        .ok_or_else(|| format!("{} is a store's game.", info.summary.name))?;
    let folder = own
        .folder
        .or_else(|| {
            info.copies
                .iter()
                .find_map(|c| (c.store == "custom").then(|| c.install_dir.clone())?)
        })
        .unwrap_or_default();
    let starts = own
        .installer
        .and_then(|i| installers::look(&i).ok())
        .map(|l| l.starts)
        .unwrap_or_default();
    Ok(programs::find(
        &info.summary.name,
        &Places {
            folder: &folder,
            prefix: &umu::prefix_dir(&info.summary.name),
            before: &BTreeSet::new(),
            starts: &starts,
        },
    ))
}

/// Sets what starts one of your own games: one of [`programs_of`] with its arguments, or any other.
pub fn set_program(
    conn: &rusqlite::Connection,
    game: i64,
    program: &Path,
    args: Option<Vec<String>>,
) -> Result<(), String> {
    let info = queries::info(conn, game)?;
    let own = info
        .own
        .ok_or_else(|| format!("{} is a store's game.", info.summary.name))?;
    if !program.is_file() {
        return Err(format!("{} isn't there.", program.display()));
    }
    let known = programs_of(conn, game)?
        .into_iter()
        .find(|p| p.path == program);
    let (args, dir) = match (args, known) {
        (Some(a), k) => (a, k.and_then(|k| k.working_dir)),
        (None, Some(k)) => (k.args, k.working_dir),
        (None, None) => (Vec::new(), None),
    };
    queries::set_program(conn, &own.store_id, program, &args, dir.as_deref())?;
    // a game in its prefix is where its program is
    let prefix = umu::prefix_dir(&info.summary.name);
    if own.folder.is_none()
        && own.installer.is_some()
        && let Some(place) = folder_in_prefix(&prefix, program)
    {
        queries::set_folder(conn, &own.store_id, Some(&place))?;
        let size = prefix::dir_size(&place);
        queries::set_place(conn, &own.store_id, Some(&place), Some(size))?;
    }
    Ok(())
}

/// Lets a Linux program the user adds be run: an AppImage comes without that right.
pub fn allow_to_run(program: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    let Ok(look) = installers::look(program) else {
        return Ok(());
    };
    let told = |e: std::io::Error| format!("{}: {e}", program.display());
    let mode = std::fs::metadata(program)
        .map_err(told)?
        .permissions()
        .mode();
    if look.kind != installers::Kind::Linux || mode & 0o100 != 0 {
        return Ok(());
    }
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(mode | 0o100)).map_err(told)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_games_own_folder_is_deleted() {
        let libs = [PathBuf::from("/g/Ludrift")];
        let prefix = Path::new("/g/Ludrift/Prefixes/Doom");
        let may = |p: &str| may_delete(Path::new(p), prefix, &libs);
        for yes in [
            "/g/Ludrift/PC_Games/Custom/Doom",
            "/g/Ludrift/Prefixes/Doom/drive_c/Program Files (x86)/Doom",
            "/g/Ludrift/Prefixes/Doom/drive_c/GOG Games",
            "/g/Ludrift/Prefixes/Doom/drive_c/users/me/AppData/Local/Doom",
        ] {
            assert!(may(yes), "{yes}");
        }
        for no in [
            "/g/Ludrift/PC_Games/Custom",
            "/g/Ludrift/PC_Games/Custom/../Epic",
            "/g/Ludrift/PC_Games/Custom/Doom/bin",
            "/g/Ludrift/PC_Games/Epic/Doom",
            "/g/Ludrift/Prefixes/Doom/drive_c",
            "/g/Ludrift/Prefixes/Doom/drive_c/windows/system32",
            "/g/Ludrift/Prefixes/Doom/drive_c/Program Files",
            "/g/Ludrift/Prefixes/Doom/drive_c/users/me",
            "/g/Ludrift/Prefixes/Other/drive_c/Doom",
            "/home/me",
        ] {
            assert!(!may(no), "{no}");
        }
    }

    #[test]
    fn a_game_in_its_prefix_has_a_folder_there() {
        let p = Path::new("/p");
        let of = |program: &str| {
            folder_in_prefix(p, &p.join("drive_c").join(program))
                .map(|f| f.strip_prefix("/p/drive_c").unwrap().display().to_string())
        };
        assert_eq!(
            of("Program Files (x86)/Doom/bin/doom.exe").as_deref(),
            Some("Program Files (x86)/Doom")
        );
        assert_eq!(of("Doom/bin/doom.exe").as_deref(), Some("Doom"));
        assert_eq!(
            of("users/me/AppData/Local/Programs/Doom/doom.exe").as_deref(),
            Some("users/me/AppData/Local/Programs/Doom")
        );
        assert_eq!(of("windows/doom.exe"), None);
        assert_eq!(of("doom.exe"), None);
        assert_eq!(of("Program Files/doom.exe"), None);
    }

    #[test]
    fn a_games_folder_is_new() {
        let d = tempfile::tempdir().unwrap();
        let name = |r: Result<PathBuf, String>| {
            r.unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        };
        let new = |game| name(new_folder(d.path(), "Cave Story", game));
        assert_eq!(new(1), "Cave_Story");
        // an empty one is used, one with something in it isn't
        assert_eq!(new(1), "Cave_Story");
        let save = d.path().join("Cave_Story/save");
        std::fs::write(&save, b"x").unwrap();
        assert_eq!(new(1), "Cave_Story_2");
        assert!(save.exists());
        // half of this game's install goes, another's doesn't
        std::fs::write(unfinished(&d.path().join("Cave_Story")), b"7").unwrap();
        assert_eq!(new(1), "Cave_Story_2");
        assert!(save.exists());
        assert_eq!(new(7), "Cave_Story");
        assert!(!save.exists());
    }

    #[test]
    fn an_unseen_installer_is_over_once_the_game_is_there() {
        let d = tempfile::tempdir().unwrap();
        let temp = d.path().join("drive_c/users/me/AppData/Local/Temp");
        std::fs::create_dir_all(temp.join("is-ABC12.tmp")).unwrap();
        std::fs::create_dir_all(temp.join("other")).unwrap();
        let log = setup_log(d.path());
        let start = Instant::now();
        let unseen = Unseen {
            screen: None,
            mark: "LUDRIFT_NOTHING=1".into(),
            prefix: d.path().to_path_buf(),
            done: Cell::new(false),
            stuck: Cell::new(false),
            crashed: Cell::new(false),
            seen: RefCell::new(Seen {
                at: start,
                worked: HashMap::new(),
                moved: HashMap::new(),
                bytes: 0,
                busy: start,
            }),
        };
        unseen.look(5);
        assert!(!unseen.over());
        std::fs::write(
            &log,
            "2026-12-23 12:44:01.123   Installation process succeeded.",
        )
        .unwrap();
        unseen.look(5);
        assert!(!unseen.over());
        std::fs::write(
            &log,
            "2026-12-23 12:44:01.123   Need to restart Windows? No",
        )
        .unwrap();
        unseen.look(5);
        assert!(unseen.over() && !unseen.stuck.get());
        assert_eq!(unseen.end(None), None);
        assert!(!log.exists() && !temp.join("is-ABC12.tmp").exists());
        assert!(temp.join("other").exists());
    }

    #[test]
    fn an_installer_that_waits_is_told_from_one_at_work() {
        let minute = Duration::from_secs(60);
        let seen = Seen {
            at: Instant::now(),
            worked: HashMap::from([(1, 1000), (2, 50)]),
            moved: HashMap::from([(1, 9_000_000)]),
            bytes: 7,
            busy: Instant::now(),
        };
        let idle = |worked: &[(i32, u64)], moved, bytes| {
            let worked = worked.iter().copied().collect();
            seen.is_idle(&worked, &HashMap::from([(1, moved)]), bytes, minute)
        };
        // Wine's own programs always do a little, and its music plays on
        assert!(idle(&[(1, 1200), (2, 200)], 9_100_000, 7));
        assert!(idle(&[(2, 50)], 0, 7));
        assert!(!idle(&[(1, 1020), (2, 60)], 9_100_000, 8));
        assert!(!idle(&[(1, 1800), (2, 50)], 9_100_000, 7));
        // it waits for a slow disk
        assert!(!idle(&[(1, 1020), (2, 60)], 40_000_000, 7));
        // a decoder that wasn't there before
        assert!(!idle(&[(1, 1000), (2, 50), (3, 900)], 9_100_000, 7));
        let own = std::process::id() as i32;
        assert!(runs::worked(&[own, -1]).contains_key(&own));
        assert!(runs::moved(&[own, -1])[&own] > 0);
    }

    #[test]
    fn a_crash_ends_an_installer_that_does_nothing_more() {
        assert!(is_crash(
            "wine: Unhandled stack overflow at address 7BC3083A (thread 01d0), starting debugger..."
        ));
        assert!(!is_crash("0024:err:module:open_dll_file not found"));
        let d = tempfile::tempdir().unwrap();
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
        let after = |crashed, idle| {
            let unseen = Unseen {
                screen: None,
                mark: "LUDRIFT_NOTHING=1".into(),
                prefix: d.path().to_path_buf(),
                done: Cell::new(false),
                stuck: Cell::new(false),
                crashed: Cell::new(crashed),
                seen: RefCell::new(Seen {
                    at: ago(21),
                    worked: HashMap::new(),
                    moved: HashMap::new(),
                    bytes: 5,
                    busy: ago(idle),
                }),
            };
            unseen.look(5);
            unseen.stuck.get()
        };
        assert!(!after(false, 40) && after(false, 200));
        // a helper's crash needn't be the end: it's given a moment
        assert!(!after(true, 21) && after(true, 40));
    }

    #[test]
    fn a_count_of_the_memory_without_end_is_noticed() {
        let refused = "01d0:err:virtual:allocate_virtual_memory out of memory for allocation, \
                       base (nil) size 06c2b000";
        let start = Instant::now();
        let mut counting = Counting::default();
        let mut lines = |n, at| {
            let at = start + Duration::from_secs(at);
            (0..n).any(|_| counting.is_endless(refused, at))
        };
        // an archive after another, each with its counts
        assert!((0..100).all(|archive| !lines(800, archive * 5)));
        assert!(lines(10_001, 900));
        let mut counting = Counting::default();
        assert!(!counting.is_endless("0024:err:ole:something", start));
        assert!(counting.is_endless(
            "wine: Unhandled stack overflow at address 7BC3083A (thread 01d0), starting debugger...",
            start
        ));
    }

    #[test]
    fn part_of_a_game_isnt_installed() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("Battlefield_1");
        std::fs::create_dir_all(folder.join("_Redist")).unwrap();
        let file = d.path().join("setup.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let mut look = installers::look(&file).unwrap();
        look.kind = installers::Kind::Inno;
        look.starts = vec!["bf1.exe".into()];
        let why = |look: &Look, by_itself, cut, code| {
            let places = Places {
                folder: &folder,
                prefix: d.path(),
                before: &BTreeSet::new(),
                starts: &look.starts,
            };
            let found = programs::find("Battlefield 1", &places);
            unfinished_game(look, &found, &folder, by_itself, cut, Some(code))
        };
        // only the tools that come with it were unpacked
        std::fs::write(folder.join("_Redist/QuickSFV.EXE"), b"MZ").unwrap();
        assert_eq!(
            why(&look, true, false, 253).unwrap(),
            "Its installer stopped with error 253 before the game was there: bf1.exe is missing. \
             Try its own window."
        );
        assert!(why(&look, false, false, 0).is_some());
        std::fs::write(folder.join("bf1.exe"), b"MZ").unwrap();
        assert_eq!(why(&look, true, false, 0), None);
        assert!(why(&look, true, false, 253).is_some());
        // an error that comes from closing the window
        assert_eq!(why(&look, false, false, 253), None);
        // a repack lists its files; it tells itself when it's done
        look.repack = true;
        assert_eq!(why(&look, false, true, 0), None);
        let sum = "411caa8ac82f3255382c06fb5d9cf32e";
        let list = format!("{sum} *..\\bf1.exe\r\n{sum} *..\\data.cas\r\n");
        std::fs::write(folder.join("_Redist/game.md5"), list).unwrap();
        assert_eq!(why(&look, false, false, 0), None);
        assert_eq!(
            why(&look, false, true, 0).unwrap(),
            "Its installer ended before it was done: 1 of the game's 2 files are missing. If its \
             window offers to use less memory, turn that on."
        );
        assert!(why(&look, false, false, 253).is_some());
        std::fs::write(folder.join("data.cas"), b"x").unwrap();
        assert_eq!(why(&look, false, false, 253), None);
        // an installer that doesn't say what it starts is taken at its word
        look.repack = false;
        look.starts.clear();
        assert_eq!(why(&look, false, false, 0), None);
    }

    #[test]
    fn a_folder_with_spaces_is_reached_without_them() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("My Drive/Doom");
        std::fs::create_dir_all(&folder).unwrap();
        for _ in 0..2 {
            assert_eq!(
                without_spaces(&d.path().join("pfx"), &folder).unwrap(),
                "C:\\Games\\Doom"
            );
        }
        std::fs::write(d.path().join("pfx/drive_c/Games/Doom/x"), b"").unwrap();
        assert!(folder.join("x").is_file());
    }

    #[test]
    fn an_appimage_may_run_once_added() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = tempfile::tempdir().unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let app = d.path().join("Game.AppImage");
        std::fs::write(&app, b"\x7fELF").unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o644)).unwrap();
        allow_to_run(&app).unwrap();
        assert_eq!(mode(&app), 0o744);
        // a Windows program stays as it is
        let exe = d.path().join("game.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
        allow_to_run(&exe).unwrap();
        assert_eq!(mode(&exe), 0o644);
    }
}
