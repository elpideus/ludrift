//! A private network for Ludrift's Steam, so that its interface's debugging port (localhost:8080)
//! exists only inside it: no other program on the PC can see or reach it.
//!
//! - `unshare --user --map-current-user --net --mount` makes a network namespace (the user stays
//!   itself inside: Steam refuses to run as root) with its own view of the files.
//! - `pasta` (from the passt project, no root) connects it to the internet. Installs forward no
//!   port in (`-t none -u none`); while a game plays, the ports the game opens are forwarded in, as
//!   if it ran on the desktop (`-t ~8080,auto -u auto`): never Steam's debugging port. Nothing goes
//!   from inside to the desktop's own ports (`-T none -U none`). Name lookups go to a private resolver address
//!   that pasta forwards to the desktop's own (often systemd-resolved on 127.0.0.53, which doesn't
//!   exist inside); only the namespace sees that `resolv.conf`.
//! - X11's folder of displays belongs to root, who is nobody inside, and Gamescope makes a display
//!   only in a folder of root's or the user's: the namespace sees one of the user's in its place,
//!   with the desktop's displays in it.
//! - Before Steam starts, the namespace's own powers are dropped (`setpriv`): Steam runs as the
//!   user with no extra capability.
//! - Ludrift reaches the port with `nsenter` into that namespace (its own bridge program).
//!
//! When any of these is missing, Ludrift doesn't open the port at all.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The resolver address inside the namespace; pasta forwards it to the desktop's resolver.
const RESOLVER: &str = "169.254.1.53";

/// Waits for pasta's default route, gives the namespace its resolv.conf ($1) and its folder of
/// displays (made at $2), drops the namespace's powers and runs the command (Steam).
///
/// The folder is in memory and goes with the namespace. When a step of it fails, the desktop's own
/// stays in place: games still show, only Gamescope can't.
const PREPARE: &str = r#"resolv="$1"; displays="$2"; shift 2
i=0
while ! awk 'NR>1 && $2=="00000000" {f=1} END {exit !f}' /proc/net/route; do
  i=$((i+1)); [ "$i" -gt 300 ] && exit 9; sleep 0.1
done
mount --bind "$resolv" /etc/resolv.conf || exit 8
own_displays() {
  [ -d /tmp/.X11-unix ] || return
  mount -t tmpfs -o mode=1777,nosuid,nodev,noexec displays "$displays" || return
  for display in /tmp/.X11-unix/X*; do
    [ -S "$display" ] || continue
    : > "$displays/${display##*/}" || return
    mount --bind "$display" "$displays/${display##*/}" || return
  done
  mount --rbind "$displays" /tmp/.X11-unix
}
own_displays
exec setpriv --inh-caps=-all --ambient-caps=-all --bounding-set=-all -- "$@""#;

/// Ludrift's private runtime folder, with what the namespace gets of its own: its resolv.conf, and
/// an empty folder its displays are put on.
fn own_files() -> Result<(PathBuf, PathBuf), String> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ludrift");
    let displays = dir.join("steam-displays");
    std::fs::create_dir_all(&displays).map_err(|e| format!("{}: {e}", displays.display()))?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    let resolv = dir.join("steam-resolv.conf");
    std::fs::write(&resolv, format!("nameserver {RESOLVER}\noptions edns0\n"))
        .map_err(|e| format!("{}: {e}", resolv.display()))?;
    Ok((resolv, displays))
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

/// Whether this PC can give Ludrift's Steam a private network.
pub fn available() -> bool {
    ["unshare", "nsenter", "pasta", "awk", "mount", "setpriv"]
        .iter()
        .all(|p| on_path(p))
        && Command::new("unshare")
            .args([
                "--user",
                "--map-current-user",
                "--keep-caps",
                "--net",
                "--mount",
                "true",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

/// A Steam running in its private network.
pub struct Private {
    /// The process holding the namespace (it becomes Steam's `steam.sh`).
    pub pid: u32,
    /// That network, as the kernel names it (`net:[4026534043]`).
    network: Option<PathBuf>,
}

impl Private {
    /// The Steam whose process holding the network is `pid`.
    pub fn of(pid: u32) -> Private {
        Private {
            pid,
            network: std::fs::read_link(format!("/proc/{pid}/ns/net")).ok(),
        }
    }

    /// Whether that Steam still runs.
    pub fn alive(&self) -> bool {
        Path::new(&format!("/proc/{}", self.pid)).exists()
    }

    /// Ends what a closed Steam left behind (one that crashed leaves its web helpers, a game's
    /// install script Windows' own services): only programs of the Steam in `root`, only in this
    /// network.
    pub fn end_rest(&self, root: &Path) {
        let Some(network) = &self.network else {
            return;
        };
        let root = root.display().to_string();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else {
                continue;
            };
            let link = |name: &str| std::fs::read_link(e.path().join(name)).unwrap_or_default();
            if link("ns/net") != *network {
                continue;
            }
            // by its first word, or by its file (some of Steam's helpers call themselves
            // /proc/self/exe)
            let words = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
            let word = String::from_utf8_lossy(words.split(|b| *b == 0).next().unwrap_or(&[]));
            let file = link("exe");
            let file = file.display().to_string();
            let env = || std::fs::read(e.path().join("environ")).unwrap_or_default();
            if steams_own(&word, &root) || steams_own(&file, &root) || of_a_script(&file, &env()) {
                // SAFETY: kill only sends a signal, to a process checked just above
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

/// Whether a program is the Steam in `root`'s or its container's (not a game's, or a browser a game
/// opened).
fn steams_own(program: &str, root: &str) -> bool {
    program.starts_with(&format!("{root}/")) || program.ends_with("/pv-adverb")
}

/// Whether a program was left by a game's install script: those run in the prefix called 0, no game
/// does. (Its wineserver ends by itself once they're gone, and saves the prefix's registry then.)
fn of_a_script(file: &str, env: &[u8]) -> bool {
    let prefix = env
        .split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(b"STEAM_COMPAT_DATA_PATH="));
    !file.ends_with("/wineserver") && prefix.is_some_and(|p| p.ends_with(b"/compatdata/0"))
}

/// Starts `steam` (its `steam.sh` with `args`, in its own environment) in a private network with
/// internet. Returns once the network is attached.
pub fn start(
    steam: &crate::Instance,
    session: &crate::hidden::Session,
    args: &[&str],
    games: bool,
) -> Result<Private, String> {
    let mut c = inside(&steam.steam_sh())?;
    c.args(args);
    for var in [
        "SteamAppId",
        "SteamGameId",
        "STEAM_COMPAT_DATA_PATH",
        "STEAM_RUNTIME",
    ] {
        c.env_remove(var);
    }
    c.envs(steam.env());
    session.apply(&mut c);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    {
        use std::os::unix::process::CommandExt as _;
        c.process_group(0);
    }
    let mut child = c
        .spawn()
        .map_err(|e| format!("can't start Steam in its own network: {e}"))?;
    let pid = child.id();
    if let Err(e) = attach(pid, games) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    // reaped when Steam exits, so no zombie stays behind
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(Private::of(pid))
}

/// A program (its arguments go after) in a private network of its own, waiting for [`attach`].
fn inside(program: &Path) -> Result<Command, String> {
    let (resolv, displays) = own_files()?;
    let mut c = Command::new("unshare");
    c.args([
        "--user",
        "--map-current-user",
        "--keep-caps",
        "--net",
        "--mount",
        "--",
        "sh",
        "-c",
    ])
    .arg(PREPARE)
    .arg("sh")
    .arg(resolv)
    .arg(displays)
    .arg(program);
    Ok(c)
}

/// Connects the private network of `pid` to the internet.
fn attach(pid: u32, games: bool) -> Result<(), String> {
    // the namespace exists once unshare has run; then pasta joins it
    std::thread::sleep(Duration::from_millis(300));
    // games: the ports they open come in (hosting, voice), Steam's debugging port never does
    let (tcp, udp) = if games {
        (format!("~{},auto", crate::cdp::PORT), "auto".to_string())
    } else {
        ("none".to_string(), "none".to_string())
    };
    let attached = Command::new("pasta")
        .args(["--config-net", "--quiet", "-t", &tcp, "-u", &udp])
        .args(["-T", "none", "-U", "none", "--dns-forward", RESOLVER])
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("pasta didn't run: {e}"))?;
    if !attached.status.success() {
        let why = String::from_utf8_lossy(&attached.stderr);
        return Err(format!(
            "pasta couldn't connect Steam's network: {}",
            why.lines().last().unwrap_or("failed").trim()
        ));
    }
    Ok(())
}

/// Runs a program inside the private network of `private`, as the same user, with `input` to read.
pub fn run_inside(
    private: &Private,
    program: &Path,
    args: &[&str],
    input: &str,
) -> std::io::Result<std::process::Output> {
    use std::io::Write as _;
    let mut child = Command::new("nsenter")
        .args([
            "--target",
            &private.pid.to_string(),
            "--user",
            "--net",
            "--preserve-credentials",
            "--",
        ])
        .arg(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // one that doesn't read it may be gone already
        let _ = stdin.write_all(input.as_bytes());
    }
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by a test that looks at the desktop's displays, or makes one there.
    static DISPLAYS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// What a shell line prints in a private network, and whether it went well. None: this PC can't
    /// make one.
    fn said_inside(line: &str) -> Option<(bool, String)> {
        if !available() {
            eprintln!("skipped: no private network here");
            return None;
        }
        let child = inside(Path::new("sh"))
            .unwrap()
            .args(["-c", line])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        attach(child.id(), false).unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        Some((out.status.success(), said.into_owned()))
    }

    /// The desktop's displays, and whose their folder is.
    fn displays() -> Option<(u32, Vec<std::ffi::OsString>)> {
        use std::os::unix::fs::MetadataExt as _;
        let folder = Path::new("/tmp/.X11-unix");
        let owner = std::fs::metadata(folder).ok()?.uid();
        let mut names: Vec<_> = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|e| e.file_name())
            .collect();
        names.sort();
        Some((owner, names))
    }

    #[test]
    fn displays_can_be_made_inside_and_the_desktops_stay() {
        let _alone = DISPLAYS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(before) = displays() else {
            eprintln!("skipped: no X11 here");
            return;
        };
        let Some((well, said)) = said_inside(
            "cd /tmp/.X11-unix && stat -c '%u %a' . && for d in X*; do [ -S $d ] && echo $d; done; \
             : > X7531 && echo made",
        ) else {
            return;
        };
        assert!(well, "{said}");
        let mut lines = said.lines();
        // SAFETY: getuid only reads the process's own user
        let own = format!("{} 1777", unsafe { libc::getuid() });
        assert_eq!(lines.next(), Some(own.as_str()), "{said}");
        for name in &before.1 {
            assert_eq!(lines.next(), name.to_str(), "{said}");
        }
        assert_eq!(lines.next(), Some("made"), "{said}");
        // nothing of it reached the desktop's folder, or stayed in Ludrift's
        assert_eq!(displays().unwrap(), before);
        let (_, left) = own_files().unwrap();
        assert_eq!(std::fs::read_dir(left).unwrap().count(), 0);
    }

    #[test]
    fn gamescope_makes_its_display_inside() {
        if !on_path("gamescope") {
            eprintln!("skipped: no Gamescope here");
            return;
        }
        let _alone = DISPLAYS.lock().unwrap_or_else(|e| e.into_inner());
        // with no window: its headless backend
        let gamescope = "gamescope --backend headless -W 320 -H 240 --";
        let ask = r#"sh -c '[ -S "/tmp/.X11-unix/X${DISPLAY#:}" ] && echo shown on $DISPLAY'"#;
        // one that can't run on this PC at all (no graphics card) says nothing about the network
        let here = Command::new("sh")
            .args(["-c", &format!("{gamescope} true")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !here.is_ok_and(|s| s.success()) {
            eprintln!("skipped: Gamescope doesn't run here");
            return;
        }
        let Some((well, said)) = said_inside(&format!("{gamescope} {ask}")) else {
            return;
        };
        assert!(well && said.contains("shown on :"), "{said}");
    }

    #[test]
    fn only_steams_own_programs_are_swept_up() {
        let root = "/g/Steam";
        assert!(steams_own("/g/Steam/steamrt64/steamwebhelper", root));
        assert!(steams_own("/usr/lib/pressure-vessel/x/pv-adverb", root));
        assert!(!steams_own("/usr/bin/firefox", root));
        assert!(!steams_own("/g/SteamGames/Cuphead/Cuphead.exe", root));
        // an install script's Windows services, not a game's
        let env = |app: &str| format!("A=1\0STEAM_COMPAT_DATA_PATH=/g/compatdata/{app}\0B=2");
        assert!(of_a_script("/g/Proton/wine64", env("0").as_bytes()));
        assert!(!of_a_script("/g/Proton/wine64", env("268910").as_bytes()));
        assert!(!of_a_script("/g/Proton/wineserver", env("0").as_bytes()));
        assert!(!of_a_script("/usr/bin/firefox", b"A=1"));
    }
}
