//! ludrift-run: the launcher Steam runs. In a game's Steam launch options:
//!
//!     /home/you/.local/bin/ludrift-run %command%
//!
//! It finds the game, takes the preset picked in its settings (or the one asked for), builds the
//! command from the game's settings and replaces itself with it: nothing of Ludrift keeps running
//! while you play.

use ludrift_settings::config::{self, AppConfig, GameConfig};
use ludrift_settings::fixes::{self, FixContext};
use ludrift_settings::plan::{self, Host, Plan};
use ludrift_settings::resolve::{self, PresetWhy};
use ludrift_settings::runner::Runner;
use ludrift_settings::schema::Schema;
use ludrift_settings::{Paths, Profiles, profile, screen};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

mod tell;
mod twintail;

const HELP: &str = "\
ludrift-run: game launch settings

  ludrift-run [options] COMMAND…           start a game; in Steam's launch options: ludrift-run %command%
      --game=NAME                   use the game file NAME (games Ludrift starts itself)
      --preset=NAME                 use this preset (--preset=none: no preset)
      --dry-run                     print what would run, and change nothing

  ludrift-run --list                       the games Ludrift knows
  ludrift-run --check-profiles=DIR         check a folder of game profiles as the profiles repository does
  ludrift-run --bundle-profiles=DIR        print the bundle of a folder of profiles (JSON), as Ludrift downloads it
  ludrift-run --sign=FILE                  sign FILE (the bundle) into FILE.sig, with the key in LUDRIFT_PROFILES_KEY
  ludrift-run --new-profiles-key=DIR       make a key to sign bundles with: DIR/profiles.key (secret) and .pub
  ludrift-run --version

Settings: ~/.config/ludrift/ (settings.toml, games/*.toml). Log: ~/.local/state/ludrift/launch.log
";

#[derive(Default)]
struct Opts {
    game: Option<String>,
    preset: Option<String>,
    dry_run: bool,
    list: bool,
    check_profiles: Option<String>,
    bundle_profiles: Option<String>,
    sign: Option<String>,
    new_key: Option<String>,
    help: bool,
    version: bool,
}

/// The program and arguments of one of the user's own ways to start a game (Ludrift's library gives
/// them along, see its `ways`): in a Steam game's command, as Steam starts those itself. Read once:
/// what the game starts doesn't get them.
fn own_way() -> (Option<String>, Vec<String>) {
    let take = |key: &str| {
        let v = std::env::var(key).ok().filter(|v| !v.is_empty());
        // SAFETY: at the very start of main, before any thread exists
        unsafe { std::env::remove_var(key) };
        v
    };
    let program = take("LUDRIFT_PLAY_PROGRAM");
    let args = take("LUDRIFT_PLAY_ARGS")
        .and_then(|a| plan::words(&a).ok())
        .unwrap_or_default();
    (program, args)
}

/// Puts them in: the program where the game's is (Proton's words stay in front of it, the game's
/// own arguments go), the arguments at the end.
fn with_own_way(args: &mut Vec<String>, (program, more): (Option<String>, Vec<String>)) {
    if let Some(p) = program
        && let (Some(old), _) = ludrift_steam::game_program(args)
        && let Some(i) = args.iter().position(|a| *a == old)
    {
        args.truncate(i);
        if let Some(dir) = Path::new(&p).parent() {
            let _ = std::env::set_current_dir(dir);
        }
        args.push(p);
    }
    args.extend(more);
}

/// Started by Ludrift's own Steam: the game keeps Steam's private home (Steamworks finds its
/// client library through `$HOME/.steam`; with the user's own home it would load another Steam's
/// and the game quits). Only the desktop's message bus goes back (Ludrift's Steam runs on a private
/// one, so it has no tray icon). Ludrift's own folders come through LUDRIFT_CONFIG_DIR and the
/// others, which Paths reads.
fn desktop_bus_back() {
    let Ok(real) = std::env::var("LUDRIFT_REAL_DBUS_SESSION_BUS_ADDRESS") else {
        return;
    };
    // SAFETY: at the very start of main, before any thread exists
    unsafe {
        if real.is_empty() {
            std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
        } else {
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", real);
        }
    }
}

fn main() -> ExitCode {
    desktop_bus_back();
    let way = own_way();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Opts::default();
    // our options come first; the game's command starts at the first word that isn't one
    while let Some(a) = args.first().cloned() {
        match a.as_str() {
            "--" => {
                args.remove(0);
                break;
            }
            "--dry-run" => o.dry_run = true,
            "--list" => o.list = true,
            "--help" | "-h" => o.help = true,
            "--version" | "-V" => o.version = true,
            _ if a.starts_with("--game=") => {
                o.game = Some(a["--game=".len()..].trim_end_matches(".toml").to_string())
            }
            _ if a.starts_with("--preset=") => o.preset = Some(a["--preset=".len()..].to_string()),
            _ if a.starts_with("--check-profiles=") => {
                o.check_profiles = Some(a["--check-profiles=".len()..].to_string())
            }
            _ if a.starts_with("--bundle-profiles=") => {
                o.bundle_profiles = Some(a["--bundle-profiles=".len()..].to_string())
            }
            _ if a.starts_with("--sign=") => o.sign = Some(a["--sign=".len()..].to_string()),
            _ if a.starts_with("--new-profiles-key=") => {
                o.new_key = Some(a["--new-profiles-key=".len()..].to_string())
            }
            _ => break,
        }
        args.remove(0);
    }
    let paths = Paths::new();
    if o.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if o.version {
        println!("ludrift-run {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if o.list {
        return list(&paths);
    }
    if let Some(dir) = &o.check_profiles {
        let (ok, problems) = ludrift_settings::profile::check_dir(&paths.expand(dir));
        for p in &problems {
            eprintln!("{p}");
        }
        if problems.is_empty() {
            let n = ok.len();
            println!("{n} profile{}, all good.", if n == 1 { "" } else { "s" });
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "{} problems in {} profiles.",
            problems.len(),
            ok.len() + problems.len()
        );
        return ExitCode::from(1);
    }
    if let Some(dir) = &o.bundle_profiles {
        return match ludrift_settings::profile::make_bundle(&paths.expand(dir)) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(problems) => {
                for p in problems {
                    eprintln!("{p}");
                }
                ExitCode::from(1)
            }
        };
    }
    if let Some(file) = &o.sign {
        return match sign(&paths.expand(file)) {
            Ok(sig) => {
                println!("{}", sig.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(1)
            }
        };
    }
    if let Some(dir) = &o.new_key {
        return match new_key(&paths.expand(dir)) {
            Ok(public) => {
                println!("{public}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(1)
            }
        };
    }
    with_own_way(&mut args, way);
    launch(&paths, &o, args)
}

// ------------------------------------------------------------------------------------------ signing

/// Signs a file (the profile bundle) with the secret key in LUDRIFT_PROFILES_KEY (the text of a
/// profiles.key): the signature goes beside it, FILE.sig. Gives the signature's path.
fn sign(file: &std::path::Path) -> Result<std::path::PathBuf, String> {
    // GitHub passes a secret that doesn't exist as an empty variable
    let key = std::env::var("LUDRIFT_PROFILES_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .ok_or("LUDRIFT_PROFILES_KEY isn't set (the text of profiles.key)")?;
    let sk = minisign::SecretKeyBox::from_string(key.trim())
        .and_then(|b| b.into_unencrypted_secret_key())
        .map_err(|e| format!("LUDRIFT_PROFILES_KEY: {e}"))?;
    let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("bundle");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let sig = minisign::sign(
        None,
        &sk,
        std::io::Cursor::new(data),
        Some(&format!("timestamp:{now}\tfile:{name}")),
        Some("signed by the Ludrift profiles repository"),
    )
    .map_err(|e| e.to_string())?;
    let out = std::path::PathBuf::from(format!("{}.sig", file.display()));
    std::fs::write(&out, sig.into_string()).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out)
}

/// Makes the key pair bundles are signed with: DIR/profiles.key, secret (only you can read it), and
/// DIR/profiles.pub. Gives the public key as Ludrift's code holds it. Never replaces a key.
fn new_key(dir: &std::path::Path) -> Result<String, String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let secret = dir.join("profiles.key");
    if secret.exists() {
        return Err(format!("{} is already there", secret.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
        .map_err(|e| e.to_string())?;
    let sk = pair
        .sk
        .to_box(Some("Ludrift profiles: secret key"))
        .map_err(|e| e.to_string())?
        .into_string();
    let pk = pair.pk.to_box().map_err(|e| e.to_string())?.into_string();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&secret)
        .and_then(|mut f| f.write_all(sk.as_bytes()))
        .map_err(|e| format!("{}: {e}", secret.display()))?;
    std::fs::write(dir.join("profiles.pub"), &pk).map_err(|e| e.to_string())?;
    Ok(pair.pk.to_base64())
}

// ------------------------------------------------------------------------------------------ launch

fn launch(paths: &Paths, o: &Opts, mut args: Vec<String>) -> ExitCode {
    // "%command%" as text: the line is in a non-Steam shortcut's Target, where Steam doesn't fill it
    // in (it does only in Launch Options). Dropped: a game with a script of its own still starts.
    let pasted = args.iter().any(|a| a == "%command%");
    args.retain(|a| a != "%command%");
    // a shortcut whose Target is ludrift-run itself passes nothing: Steam's ids say which game it is
    let from_steam = ["SteamAppId", "SteamGameId"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty() && v != "0"));
    if args.is_empty() && o.game.is_none() && !pasted && !from_steam {
        eprint!("{HELP}");
        return ExitCode::from(2);
    }
    let app = match AppConfig::load(paths) {
        Ok(a) => a,
        Err(e) => {
            return start_as_is(
                paths,
                o,
                &args,
                &format!("Ludrift's settings can't be read ({e}): starting the game without them."),
            );
        }
    };
    let profiles = Profiles::load(&profile::dirs(paths));
    let found = match ludrift_settings::find_or_create(
        paths,
        &app,
        &profiles,
        &args,
        |k| std::env::var(k).ok(),
        o.game.as_deref(),
        o.dry_run,
    ) {
        Ok(Some(f)) => f,
        Ok(None) => {
            return start_as_is(
                paths,
                o,
                &args,
                "Steam didn't say which game this is: starting it without settings.",
            );
        }
        Err(e) => {
            return start_as_is(
                paths,
                o,
                &args,
                &format!("{e}: starting the game without its settings."),
            );
        }
    };
    for w in &found.warnings {
        warn(paths, o.dry_run, "Ludrift", w);
    }
    let game = found.game;
    let wrong_field = "“ludrift-run %command%” is in the shortcut’s Target. Put the game’s program there, and “ludrift-run %command%” in its Launch Options.";

    // a game that a script of yours starts: the script runs instead, as before
    if let Some(script) = &game.info.script {
        let script = paths.expand(script);
        if !is_executable(&script) {
            return start_as_is(
                paths,
                o,
                &args,
                &format!(
                    "{} (the script of {}) isn't there or can't run: starting the game without its settings.",
                    script.display(),
                    game.info.name
                ),
            );
        }
        // Steam may start the script already (it's the shortcut's Target, with ludrift-run in the Launch
        // Options): then the command runs as it came. Otherwise the script runs, in front of it.
        let argv = if args.iter().any(|a| same_file(a, &script)) {
            args.clone()
        } else {
            let mut v = vec![script.display().to_string()];
            v.extend(args.iter().cloned());
            v
        };
        let p = Plan {
            argv,
            ..Default::default()
        };
        log_launch(paths, o.dry_run, &game, &found.how, "its own script", &p);
        if pasted && !o.dry_run {
            append_log(paths, &format!("  note: {wrong_field}"));
        }
        return run(&p, o.dry_run);
    }
    let runner = Runner::of(&game.info);
    if args.is_empty() && runner == Runner::Command {
        let why = if pasted {
            format!("Nothing to start for {}: {wrong_field}", game.info.name)
        } else {
            format!(
                "Nothing to start for {}. Steam's launch option is: ludrift-run %command%",
                game.info.name
            )
        };
        return start_as_is(paths, o, &args, &why);
    }

    let profile = game
        .info
        .profile
        .as_deref()
        .and_then(|id| profiles.get(id))
        .or_else(|| match (&game.info.store, &game.info.store_id) {
            (Some(store), Some(id)) => profiles.for_store(store, id),
            _ => None,
        });
    let schema = Schema::of(profile, runner);
    let screens = screen::screens();
    let (preset, why) = resolve::pick_preset(&game, profile, o.preset.as_deref());
    let values = resolve::resolve(&schema, &app, &game, profile, preset.as_deref());
    let host = Host::detect(paths);
    let p = plan::build(&schema, &values, &game.info, &args, &screens, &host);
    let name = |id: &str| {
        game.preset(id)
            .map(|p| p.name.clone())
            .or_else(|| {
                profile
                    .and_then(|p| p.presets.get(id))
                    .map(|p| p.name.clone())
            })
            .unwrap_or_else(|| id.into())
    };
    let preset_text = match (&preset, &why) {
        (Some(id), PresetWhy::Asked) => format!("preset {} (asked for)", name(id)),
        (Some(id), _) => format!("preset {}", name(id)),
        (None, _) => "no preset".into(),
    };

    if o.dry_run {
        println!(
            "game:    {} ({}, {})",
            game.info.name,
            game.path.display(),
            found.how
        );
        if found.created {
            println!("         new: its file would be made now");
        }
        println!("preset:  {preset_text}");
        if !screens.is_empty() {
            let s: Vec<String> = screens
                .iter()
                .map(|s| format!("{} {}@{}", s.name, s.mode(), s.refresh))
                .collect();
            println!("screens: {}", s.join(", "));
        }
        if let Some(v) = p.gpu_check {
            println!("check:   the NVIDIA card first, warn below {v} MiB free");
        }
        if let Some(m) = &p.mouse {
            println!(
                "mouse:   game-mouse [{}] {}",
                m.section,
                if m.start_service {
                    "lowers the DPI while the game is focused"
                } else {
                    "leaves it alone"
                }
            );
        }
        for f in &p.fixes {
            println!("fix:     {f}");
        }
        for (k, v) in &p.env {
            println!("env:     {k}={v}");
        }
        for n in &p.notes {
            println!("note:    {n}");
        }
        if p.desktop_env {
            println!(
                "env:     the desktop's, not Steam's runtime{}",
                if p.drop_steam_ids {
                    ", without Steam's ids"
                } else {
                    ""
                }
            );
        }
        if let Some(d) = &p.cwd {
            println!("in:      {d}");
        }
        if let Some(t) = &p.twintail {
            println!(
                "twintail: install {}, update check {}, runtime update {}, MangoHud hidden {}, \
                 game wait {}s, quit {}s after it closes, kept open below {}s",
                t.install,
                yes(t.update_check),
                yes(t.runtime_update),
                yes(t.mangohud_hidden),
                t.game_wait,
                t.exit_grace,
                t.short_run
            );
        }
        println!("run:     {}", plan::quote(&p.argv));
        return ExitCode::SUCCESS;
    }

    for n in &p.notes {
        eprintln!("ludrift-run: {}: {n}", game.info.name);
    }
    // before the game: the fixes, the mouse, the GPU
    let compat = std::env::var_os("STEAM_COMPAT_DATA_PATH").map(PathBuf::from);
    for f in &p.fixes {
        match fixes::apply(
            f,
            &FixContext {
                compat_data: compat.as_deref(),
                dry_run: false,
            },
        ) {
            Ok(Some(done)) => append_log(paths, &format!("  fix: {done}")),
            Ok(None) => {}
            Err(e) => warn(paths, false, &game.info.name, &format!("fix {f}: {e}")),
        }
    }
    if let Some(m) = &p.mouse {
        game_mouse(paths, m);
    }
    if let Some(min) = p.gpu_check
        && !gpu_check(paths, &game.info.name, min)
    {
        append_log(
            paths,
            &format!(
                "{} {}: not started, the NVIDIA GPU check failed",
                ludrift_settings::clock::now_text(),
                game.info.name
            ),
        );
        return ExitCode::from(1);
    }
    // umu-run: a missing program is a game that isn't installed (or a wrong path)
    if let Some(i) = p.argv.iter().position(|a| a == "umu-run")
        && let Some(prog) = p.argv.get(i + 1)
        && !Path::new(prog).is_file()
    {
        let text = format!("{prog} is missing (How it starts → Program).");
        tell::cant_start(&format!("{} isn't installed", game.info.name), &text);
        append_log(
            paths,
            &format!("{} {text}", ludrift_settings::clock::now_text()),
        );
        return ExitCode::from(1);
    }
    log_launch(paths, false, &game, &found.how, &preset_text, &p);
    if let Some(t) = &p.twintail {
        let name = game.info.name.clone();
        let log = |m: &str| {
            append_log(
                paths,
                &format!("{} {name}: {m}", ludrift_settings::clock::now_text()),
            )
        };
        return twintail::run(
            &twintail::Ctx {
                state: &paths.state,
                game: &game.info.name,
                log: &log,
            },
            t,
            &p.argv,
        );
    }
    run(&p, false)
}

/// Started from Steam: back to the desktop's environment, which steam.sh keeps in SYSTEM_*, so
/// Steam's runtime PATH and libraries don't reach flatpak or umu-run. With `drop_ids`, Steam's ids
/// and its overlay go too.
fn desktop_env(cmd: &mut Command, drop_ids: bool) {
    if let Ok(path) = std::env::var("SYSTEM_PATH") {
        cmd.env("PATH", path);
        cmd.env_remove("LD_PRELOAD");
        cmd.env_remove("LD_LIBRARY_PATH");
        if let Ok(lib) = std::env::var("SYSTEM_LD_LIBRARY_PATH")
            && !lib.is_empty()
        {
            cmd.env("LD_LIBRARY_PATH", lib);
        }
        if drop_ids {
            for (k, _) in std::env::vars_os() {
                let k = k.to_string_lossy();
                if k.starts_with("Steam") && k[5..].chars().all(|c| c.is_ascii_alphabetic())
                    || k.starts_with("STEAM")
                        && k.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                    || k.starts_with("ENABLE_VK_LAYER_VALVE_")
                {
                    cmd.env_remove(&*k);
                }
            }
        }
    }
}

fn yes(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

/// Whether a word of the command is this file (a path to it, links followed).
fn same_file(word: &str, file: &Path) -> bool {
    word.contains('/')
        && match (std::fs::canonicalize(word), std::fs::canonicalize(file)) {
            (Ok(a), Ok(b)) => a == b,
            _ => Path::new(word) == file,
        }
}

/// Starts the command as it came, after telling why.
fn start_as_is(paths: &Paths, o: &Opts, args: &[String], why: &str) -> ExitCode {
    warn(paths, o.dry_run, "Ludrift", why);
    if args.is_empty() {
        return ExitCode::from(1);
    }
    run(
        &Plan {
            argv: args.to_vec(),
            ..Default::default()
        },
        o.dry_run,
    )
}

fn run(p: &Plan, dry_run: bool) -> ExitCode {
    if dry_run {
        println!("run:     {}", plan::quote(&p.argv));
        return ExitCode::SUCCESS;
    }
    let Some((prog, rest)) = p.argv.split_first() else {
        return ExitCode::from(1);
    };
    let mut cmd = Command::new(prog);
    cmd.args(rest);
    if p.desktop_env {
        desktop_env(&mut cmd, p.drop_steam_ids);
    }
    if let Some(d) = &p.cwd {
        cmd.current_dir(d);
    }
    for (k, v) in &p.env {
        // what Ludrift told Wine already stands beside the settings' own
        let before = std::env::var(k).ok().filter(|b| !b.is_empty());
        match before {
            Some(b) if k == "WINEDLLOVERRIDES" => cmd.env(k, format!("{v};{b}")),
            _ => cmd.env(k, v),
        };
    }
    let err = cmd.exec();
    // exec only returns when it failed
    tell::cant_start("The game didn't start", &format!("{prog}: {err}"));
    ExitCode::from(127)
}

// ------------------------------------------------------------------------------------------ before the game

/// game-mouse: the skip list says which games it leaves alone; the service lowers the DPI while a
/// game is focused, and exits by itself after the game.
fn game_mouse(paths: &Paths, m: &plan::MouseAction) {
    let file = paths.home.join(".local/state/game-mouse/skip");
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")));
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().filter(|l| *l != m.section).collect();
    if m.skip {
        lines.push(&m.section);
    }
    let text = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    let tmp = file.with_extension("ludrift-tmp");
    if std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &file))
        .is_err()
    {
        eprintln!("ludrift-run: can't write {}", file.display());
    }
    if m.start_service {
        let _ = Command::new("systemctl")
            .args(["--user", "start", "--no-block", "game-mouse.service"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// When the NVIDIA driver refuses new GPU programs (until Discord is quit, for one), games quietly
/// start on the iGPU or crash. vulkaninfo makes a real device on the NVIDIA card first, with only
/// its driver and the system's libraries; if that fails, the game would fail too.
fn gpu_check(paths: &Paths, game: &str, vram_min: i64) -> bool {
    let icd = Path::new("/usr/share/vulkan/icd.d/nvidia_icd.json");
    if !icd.is_file() || which("vulkaninfo").is_none() {
        return true;
    }
    let mut cmd = Command::new("vulkaninfo");
    cmd.arg("--summary")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("VK_INSTANCE_LAYERS")
        .env("VK_DRIVER_FILES", icd)
        .env("VK_ICD_FILENAMES", icd)
        .env("VK_LOADER_LAYERS_DISABLE", "~implicit~")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let ok = output_within(cmd, Duration::from_secs(15)).is_some_and(|out| {
        out.lines().any(|l| {
            l.trim_start().strip_prefix("deviceName").is_some_and(|r| {
                r.trim_start()
                    .trim_start_matches('=')
                    .trim_start()
                    .starts_with("NVIDIA")
            })
        })
    });
    if !ok {
        tell::cant_start(
            "NVIDIA GPU not available",
            &format!(
                "The NVIDIA driver refused a new Vulkan device, so {game} would start on another GPU or not at all. Quit Discord completely (tray icon → Quit) and launch again; if that doesn't help, close other GPU programs or restart."
            ),
        );
        return false;
    }
    if vram_min > 0 {
        let mut q = Command::new("nvidia-smi");
        q.args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(free) = output_within(q, Duration::from_secs(5))
            .and_then(|o| o.lines().next().and_then(|l| l.trim().parse::<i64>().ok()))
            && free < vram_min
        {
            tell::tell(
                "Low video memory",
                &format!(
                    "Only {free} MiB of video memory is free. If {game} fails or stutters, close GPU-heavy programs first."
                ),
            );
            append_log(paths, &format!("  low video memory: {free} MiB free"));
        }
    }
    true
}

fn output_within(mut cmd: Command, limit: Duration) -> Option<String> {
    let mut child = cmd.spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut s = String::new();
    child.stdout.take()?.read_to_string(&mut s).ok()?;
    Some(s)
}

// ------------------------------------------------------------------------------------------ messages

fn warn(paths: &Paths, dry_run: bool, title: &str, text: &str) {
    eprintln!("ludrift-run: {text}");
    if dry_run {
        return;
    }
    tell::tell(title, text);
    append_log(
        paths,
        &format!("{} {text}", ludrift_settings::clock::now_text()),
    );
}

fn log_launch(paths: &Paths, dry_run: bool, game: &GameConfig, how: &str, preset: &str, p: &Plan) {
    if dry_run {
        return;
    }
    let mut s = format!(
        "{} {} ({}.toml): {how}, {preset}\n",
        ludrift_settings::clock::now_text(),
        game.info.name,
        game.key
    );
    if !p.env.is_empty() {
        let env: Vec<String> = p.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        s.push_str(&format!("  env: {}\n", env.join(" ")));
    }
    let shown: Vec<String> = p.argv.iter().map(|a| plan::redact(a)).collect();
    s.push_str(&format!("  run: {}", plan::quote(&shown)));
    append_log(paths, &s);
}

fn append_log(paths: &Paths, line: &str) {
    let file = paths.log_file();
    let _ = std::fs::create_dir_all(&paths.state);
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&file, file.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(name))
            .find(|f| is_executable(f))
    })
}

// ------------------------------------------------------------------------------------------ the other commands

fn list(paths: &Paths) -> ExitCode {
    let (games, problems) = config::all_games(paths);
    for g in &games {
        let id = g
            .info
            .steam
            .map(|i| i.to_string())
            .unwrap_or_else(|| "-".into());
        let how = if g.info.script.is_some() {
            "own script"
        } else {
            "Ludrift"
        };
        println!("{:<16} {:<12} {:<10} {}", g.key, id, how, g.info.name);
    }
    for p in problems {
        eprintln!("ludrift-run: {p}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_own_way_goes_into_steams_command() {
        let words = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let steam = words(
            "/s/reaper SteamLaunch AppId=1 -- /s/_v2-entry-point --verb=waitforexitandrun -- \
             /s/proton waitforexitandrun /g/Game.exe -own",
        );
        let mut args = steam.clone();
        with_own_way(&mut args, (None, vec!["-skipintro".into()]));
        assert_eq!(args[..steam.len()], steam[..]);
        assert_eq!(args.last().unwrap(), "-skipintro");
        let mut args = steam.clone();
        with_own_way(
            &mut args,
            (Some("/g/mods/x.exe".into()), vec!["-a b".into()]),
        );
        assert_eq!(args[..steam.len() - 2], steam[..steam.len() - 2]);
        assert_eq!(args[steam.len() - 2..], ["/g/mods/x.exe", "-a b"]);
        // nothing of its own: as it came
        let mut args = steam.clone();
        with_own_way(&mut args, (None, Vec::new()));
        assert_eq!(args, steam);
    }
}
