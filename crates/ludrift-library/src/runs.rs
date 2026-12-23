//! A game's run: its log (what it and its runner print, the last run and the one before), why a
//! start failed, stopping its processes, and the debug report to share when something is wrong.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

/// A run that ends with an error this soon is a failed start, not a game someone quit.
const FAILED_WITHIN: Duration = Duration::from_secs(20);

/// Where a game's last run is logged: `~/.local/state/ludrift/logs/<game>.log`.
pub fn log_path(game: i64) -> PathBuf {
    ludrift_core::dirs::state()
        .join("logs")
        .join(format!("{game}.log"))
}

/// A new log for a game's run (the last one stays as `.log.1`). Only the user can read it.
pub fn new_log(path: &Path) -> Option<File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let _ = std::fs::rename(path, path.with_extension("log.1"));
    let _ = std::fs::remove_file(path);
    // appended to: the game's two streams and Ludrift's own lines ([`note`]) never overwrite
    // each other
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .ok()
}

/// A line of Ludrift's own in a game's log.
pub fn note(path: &Path, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = writeln!(f, "ludrift: {line}");
    }
}

/// The end of a log, at most `bytes` (games can print megabytes).
pub fn tail(path: &Path, bytes: u64) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let cut = len > bytes;
    if cut && f.seek(SeekFrom::End(-(bytes as i64))).is_err() {
        return String::new();
    }
    let mut read = Vec::new();
    let _ = f.read_to_end(&mut read);
    let text = String::from_utf8_lossy(&read).into_owned();
    match text.split_once('\n') {
        // the first line is cut in half
        Some((_, rest)) if cut => rest.to_string(),
        _ => text,
    }
}

/// Why a start failed, from how the run ended and its log; `None` when it didn't fail: it ended
/// well, or ran long enough to have been played.
pub fn failure(status: &ExitStatus, ran: Duration, log: &str) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    if status.success() {
        return None;
    }
    // Ludrift's own helpers say it plainly: "ludrift steam play: Steam is busy…"
    if let Some(told) = log.lines().rev().find_map(told_by_ludrift) {
        return Some(told);
    }
    if ran > FAILED_WITHIN {
        return None;
    }
    let after = ran.as_secs().max(1);
    Some(match (status.signal(), status.code()) {
        (Some(s), _) => format!("It crashed after {after} s (signal {s})."),
        (_, Some(c)) => format!("It closed after {after} s (exit code {c})."),
        _ => format!("It closed after {after} s."),
    })
}

/// Why the game can't start, from a line one of Ludrift's helpers printed (their other lines are
/// remarks, not reasons).
fn told_by_ludrift(line: &str) -> Option<String> {
    let line = line.trim();
    let message = line
        .strip_prefix("ludrift steam play: ")
        .or_else(|| line.strip_prefix("ludrift-run: can't start: "))?
        .trim();
    (!message.is_empty()).then(|| message.to_string())
}

/// The processes of a play session: every one that carries its id ([`ludrift_core::playing::ENV`]),
/// even those that left its process tree (Wine's server does).
fn processes(session: u32) -> Vec<i32> {
    marked(&format!("{}={session}", ludrift_core::playing::ENV))
}

/// The processes with a variable (`NAME=value`) in their environment.
pub(crate) fn marked(wanted: &str) -> Vec<i32> {
    let own = std::process::id() as i32;
    let Ok(all) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    all.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| *pid != own && carries(*pid, wanted))
        .collect()
}

/// Whether a process has a variable (`NAME=value`) in its environment.
pub(crate) fn carries(pid: i32, wanted: &str) -> bool {
    std::fs::read(format!("/proc/{pid}/environ"))
        .is_ok_and(|env| env.split(|b| *b == 0).any(|v| v == wanted.as_bytes()))
}

/// How long the processor worked for each of these, in hundredths of a second.
pub(crate) fn worked(pids: &[i32]) -> std::collections::HashMap<i32, u64> {
    pids.iter()
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // behind its name, which can have spaces: user and system time are the 12th and 13th
            let mut rest = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
            let mut next = || rest.next()?.parse::<u64>().ok();
            Some((*pid, next()? + next()?))
        })
        .collect()
}

/// How many bytes each of these read and wrote so far, on a disk or not.
pub(crate) fn moved(pids: &[i32]) -> std::collections::HashMap<i32, u64> {
    pids.iter()
        .filter_map(|pid| {
            let io = std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
            let of = |what: &str| {
                let line = io.lines().find_map(|l| l.strip_prefix(what))?;
                line.trim().parse::<u64>().ok()
            };
            Some((*pid, of("rchar:")? + of("wchar:")?))
        })
        .collect()
}

/// The game itself among a session's processes: the biggest one in memory. A Steam game's session
/// holds its Steam too, so with its id only the processes Steam started for the game count.
pub fn game_process(session: u32, steam: Option<&str>) -> Option<i32> {
    let app = steam.map(|id| format!("SteamAppId={id}"));
    processes(session)
        .into_iter()
        .filter(|pid| app.as_ref().is_none_or(|app| carries(*pid, app)))
        .max_by_key(|pid| resident(*pid))
}

/// How much memory a process of a session's game has, in pages; `None` when it isn't one. `steam` is
/// as in [`game_process`].
pub(crate) fn size_in_game(pid: i32, session: u32, steam: Option<&str>) -> Option<u64> {
    let ours = carries(pid, &format!("{}={session}", ludrift_core::playing::ENV))
        && steam.is_none_or(|id| carries(pid, &format!("SteamAppId={id}")));
    ours.then(|| resident(pid))
}

/// The memory a process has, in pages.
fn resident(pid: i32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/statm"))
        .ok()
        .and_then(|s| s.split(' ').nth(1)?.parse().ok())
        .unwrap_or(0)
}

/// Asks a session's game to close, or with `force` ends it. Gives how many processes there were.
pub fn end_processes(session: u32, force: bool) -> usize {
    end(&processes(session), force)
}

/// Asks processes to close, or with `force` ends them. Gives how many there were.
pub(crate) fn end(pids: &[i32], force: bool) -> usize {
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    for pid in pids {
        // SAFETY: kill only sends a signal; the pids are ones Ludrift's own mark was on
        unsafe { libc::kill(*pid, signal) };
    }
    pids.len()
}

/// A text safe to paste in public: the user's home is `~`, their user name `user`, and store
/// sign-in codes and Steam account ids are left out.
pub fn shareable(text: &str, home: &str, user: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut line = line.to_string();
        if home.len() > 1 {
            line = line.replace(home, "~");
        }
        // as a word of its own (a short name could be part of any word)
        if user.len() > 1 {
            line = replace_word(&line, user, "user");
        }
        out.push_str(
            &line
                .split(' ')
                .map(without_secret)
                .collect::<Vec<_>>()
                .join(" "),
        );
        out.push('\n');
    }
    out
}

fn replace_word(line: &str, word: &str, by: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    while let Some(i) = rest.find(word) {
        let before = rest[..i].chars().next_back().or(out.chars().next_back());
        let after = rest[i + word.len()..].chars().next();
        out.push_str(&rest[..i]);
        out.push_str(if before.is_some_and(part) || after.is_some_and(part) {
            word
        } else {
            by
        });
        rest = &rest[i + word.len()..];
    }
    out.push_str(rest);
    out
}

/// A word of a log, with what signs the user in cut off.
fn without_secret(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    for key in [
        "auth_password=",
        "auth_code=",
        "auth-code=",
        "auth_login=",
        "access_token=",
        "refresh_token=",
        "token=",
        "epicusername=",
        "epicuserid=",
    ] {
        if let Some(i) = lower.find(key)
            && word.is_char_boundary(i + key.len())
        {
            return format!("{}…", &word[..i + key.len()]);
        }
    }
    // a Steam account's 64-bit id
    if word.len() >= 17
        && let Some(i) = word.find("7656119")
        && word[i..].chars().take(17).all(|c| c.is_ascii_digit())
        && word[i..].len() >= 17
    {
        return format!("{}…{}", &word[..i], &word[i + 17..]);
    }
    word.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn exit(code: i32) -> ExitStatus {
        ExitStatus::from_raw(code << 8)
    }

    #[test]
    fn a_failed_start_says_why() {
        let s = Duration::from_secs;
        assert_eq!(failure(&exit(0), s(1), ""), None);
        assert_eq!(
            failure(
                &exit(1),
                s(2),
                "noise\nludrift steam play: Steam is busy (an install or a game).\n"
            )
            .as_deref(),
            Some("Steam is busy (an install or a game).")
        );
        assert_eq!(
            failure(
                &exit(1),
                s(1),
                "ludrift-run: can't start: NVIDIA GPU not available: Quit Discord.\nludrift-run: A: a remark\n"
            )
            .as_deref(),
            Some("NVIDIA GPU not available: Quit Discord.")
        );
        // Steam gives up after ten minutes: still a failed start
        assert!(failure(&exit(1), s(600), "ludrift steam play: too long\n").is_some());
        assert_eq!(
            failure(&exit(3), s(4), "wine: something\n").as_deref(),
            Some("It closed after 4 s (exit code 3).")
        );
        assert_eq!(
            failure(&ExitStatus::from_raw(11), s(0), "").as_deref(),
            Some("It crashed after 1 s (signal 11).")
        );
        // played for a while, then an error on the way out: not a failed start
        assert_eq!(failure(&exit(3), s(900), ""), None);
    }

    #[test]
    fn the_last_run_is_kept_beside_the_new_one() {
        use std::io::Write;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("logs/7.log");
        writeln!(new_log(&path).unwrap(), "first").unwrap();
        writeln!(new_log(&path).unwrap(), "second").unwrap();
        assert_eq!(tail(&path, 1000), "second\n");
        assert_eq!(tail(&path.with_extension("log.1"), 1000), "first\n");
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        assert_eq!(tail(&path, 8), "three\n");
    }

    #[test]
    fn stopping_ends_the_sessions_processes_only() {
        // a session id no process has, then one process that carries it, in a group of its own
        let session = 4_000_000_000u32;
        assert_eq!(end_processes(session, false), 0);
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .env(ludrift_core::playing::ENV, session.to_string())
            .spawn()
            .unwrap();
        let mut ended = 0;
        for _ in 0..50 {
            // the variable shows once the program has started
            ended = end_processes(session, false);
            if ended > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(ended, 1);
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn a_report_leaves_the_user_out() {
        let t = shareable(
            "run: /home/ana/Games/x.exe -AUTH_PASSWORD=abc123 -epicusername=Ana\nana is ana, banana isn't\nuser 76561198000000000 ok",
            "/home/ana",
            "ana",
        );
        assert_eq!(
            t,
            "run: ~/Games/x.exe -AUTH_PASSWORD=… -epicusername=…\nuser is user, banana isn't\nuser … ok\n"
        );
    }
}
