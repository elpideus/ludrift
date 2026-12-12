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
//! - Before Steam starts, the namespace's own powers are dropped (`setpriv`): Steam runs as the
//!   user with no extra capability.
//! - Ludrift reaches the port with `nsenter` into that namespace (its own bridge program).
//!
//! When any of these is missing, Ludrift doesn't open the port at all.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// The resolver address inside the namespace; pasta forwards it to the desktop's resolver.
const RESOLVER: &str = "169.254.1.53";

/// Waits for pasta's default route, gives the namespace its resolv.conf ($1), drops the
/// namespace's powers and runs the command (Steam).
const WAIT_FOR_NETWORK: &str = r#"resolv="$1"; shift
i=0
while ! awk 'NR>1 && $2=="00000000" {f=1} END {exit !f}' /proc/net/route; do
  i=$((i+1)); [ "$i" -gt 300 ] && exit 9; sleep 0.1
done
mount --bind "$resolv" /etc/resolv.conf || exit 8
exec setpriv --inh-caps=-all --ambient-caps=-all --bounding-set=-all -- "$@""#;

/// The namespace's resolv.conf, in Ludrift's private runtime folder.
fn resolv_conf() -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ludrift");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    let file = dir.join("steam-resolv.conf");
    std::fs::write(&file, format!("nameserver {RESOLVER}\noptions edns0\n"))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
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
}

/// Starts `steam` (its `steam.sh` with `args`, in its own environment) in a private network with
/// internet. Returns once the network is attached.
pub fn start(
    steam: &crate::Instance,
    session: &crate::hidden::Session,
    args: &[&str],
    games: bool,
) -> Result<Private, String> {
    let resolv = resolv_conf()?;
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
    .arg(WAIT_FOR_NETWORK)
    .arg("sh")
    .arg(&resolv)
    .arg(steam.steam_sh())
    .args(args);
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
        let _ = child.kill();
        let _ = child.wait();
        let why = String::from_utf8_lossy(&attached.stderr);
        return Err(format!(
            "pasta couldn't connect Steam's network: {}",
            why.lines().last().unwrap_or("failed").trim()
        ));
    }
    // reaped when Steam exits, so no zombie stays behind
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(Private { pid })
}

/// Runs a program inside the private network of `private`, as the same user.
pub fn run_inside(
    private: &Private,
    program: &Path,
    args: &[&str],
) -> std::io::Result<std::process::Output> {
    Command::new("nsenter")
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
        .stdin(Stdio::null())
        .output()
}
