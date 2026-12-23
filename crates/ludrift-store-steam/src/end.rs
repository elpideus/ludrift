//! How a Steam game's run ended, from what Steam writes about it: the game isn't Ludrift's own
//! process, so Steam's logs are where its exit code is, and what it said on the way out.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// A run that ends with an error this soon is a failed start, not a game someone quit.
const FAILED_WITHIN: Duration = Duration::from_secs(20);

/// Steam's logs, from the moment a game was asked for.
pub struct Logs {
    /// Steam's list of each game's processes and their exit codes.
    processes: From,
    /// What Steam and its games print.
    console: From,
}

/// A log, and how long it was.
pub(crate) struct From(PathBuf, u64);

impl From {
    pub(crate) fn now(file: PathBuf) -> From {
        let long = std::fs::metadata(&file).map_or(0, |m| m.len());
        From(file, long)
    }

    /// What was written since. A shorter log is a new one: Steam puts full ones aside.
    pub(crate) fn since(&self) -> String {
        let all = std::fs::read(&self.0).unwrap_or_default();
        let new = all.get(self.1 as usize..).unwrap_or(&all);
        String::from_utf8_lossy(new).into_owned()
    }
}

impl Logs {
    /// The logs of the Steam in `root`, from now on.
    pub fn from_now(root: &Path) -> Logs {
        let logs = root.join("logs");
        Logs {
            processes: From::now(logs.join("gameprocess_log.txt")),
            console: From::now(logs.join("console-linux.txt")),
        }
    }

    /// Whether the game was started and has ended.
    pub fn ended(&self, app: u64) -> bool {
        run(&self.processes.since(), app).ended
    }

    /// Why its start failed, when it did (it ran for `ran`).
    pub fn failure(&self, app: u64, ran: Duration) -> Option<String> {
        failure(
            run(&self.processes.since(), app).code,
            ran,
            &self.console.since(),
        )
    }
}

/// A game's last run, as far as Steam's list of processes tells.
#[derive(Debug, Default, PartialEq)]
struct Run {
    ended: bool,
    /// Its first process's, the one Steam started.
    code: Option<i32>,
}

fn run(log: &str, app: u64) -> Run {
    let started = format!("AppID {app} adding PID ");
    let left = format!("AppID {app} no longer tracking PID ");
    let removed = format!("Remove {app} from running list");
    let (mut run, mut first) = (Run::default(), None);
    for line in log.lines() {
        if let Some((_, rest)) = line.split_once(&started) {
            // only the one Steam started comes with its command
            if let Some((pid, _)) = rest.split_once(" as a tracked process \"") {
                (run, first) = (Run::default(), Some(pid));
            }
        } else if let Some((_, rest)) = line.split_once(&left) {
            if let Some((pid, code)) = rest.split_once(", exit code ")
                && Some(pid) == first
            {
                run.code = code.trim().parse().ok();
            }
        } else if line.contains(&removed) {
            run.ended = first.is_some();
        }
    }
    run
}

fn failure(code: Option<i32>, ran: Duration, console: &str) -> Option<String> {
    // Ludrift's own part says why it held the game back
    if let Some(told) = console
        .lines()
        .rev()
        .find_map(|l| Some(l.split_once("ludrift-run: can't start: ")?.1.trim()))
        .filter(|told| !told.is_empty())
    {
        return Some(told.to_string());
    }
    // -1: Steam doesn't know it. 130 and 143: someone stopped it
    let code = code.filter(|c| !matches!(c, 0 | -1 | 130 | 143))?;
    if ran > FAILED_WITHIN {
        return None;
    }
    let after = ran.as_secs().max(1);
    let how = match code {
        129..=192 => format!("It crashed after {after} s (signal {}).", code - 128),
        c => format!("It closed after {after} s (exit code {c})."),
    };
    Some(match gamescopes_last_error(console) {
        Some(e) => format!("{how} Gamescope's last error: {e}"),
        None => how,
    })
}

/// The last error Gamescope printed: `[gamescope] [Error] wlserver: Failed to…`, in colours.
fn gamescopes_last_error(console: &str) -> Option<String> {
    console.lines().rev().find_map(|line| {
        let line = plain(line);
        let (_, rest) = line.split_once("[gamescope] [Error]")?;
        let (_part, said) = rest.split_once(": ")?;
        Some(said.trim().to_string()).filter(|s| !s.is_empty())
    })
}

/// A line without its colours (`ESC[0;31m`).
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('\u{1b}') {
        out.push_str(before);
        rest = after.split_once('m').map_or("", |(_, r)| r);
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRASHED: &str = "\
[2026-12-23 10:11:59] AppID 4508340 adding PID 202481 as a tracked process \"/app/bin/ludrift-run /x/NTEGlobalLauncher.exe\"
[2026-12-23 10:11:59] SSGL: InternalUpdateClientGame indicates change to games list
[2026-12-23 10:11:59] AppID 4508340 adding PID 202499 as a tracked process
[2026-12-23 10:12:00] AppID 4508340 no longer tracking PID 202499, exit code -1
[2026-12-23 10:12:00] AppID 4508340 no longer tracking PID 202481, exit code 139
[2026-12-23 10:12:00] Remove 4508340 from running list
";

    #[test]
    fn a_games_end_is_read_from_steams_list() {
        let crashed = Run {
            ended: true,
            code: Some(139),
        };
        assert_eq!(run(CRASHED, 4508340), crashed);
        // another game's says nothing of this one
        assert_eq!(run(CRASHED, 268910), Run::default());
        // started again: it runs
        let again = format!(
            "{CRASHED}[2026-12-23 10:13:28] AppID 4508340 adding PID 7 as a tracked process \"/a\"\n"
        );
        assert_eq!(run(&again, 4508340), Run::default());
    }

    #[test]
    fn a_crash_at_once_is_a_failed_start() {
        let s = Duration::from_secs;
        let console = "\
[2026-12-23 10:14:41] [gamescope] [\u{1b}[0;31mError\u{1b}[0m] \u{1b}[0;37mwlserver:\u{1b}[0m Failed to create Xwayland server
[2026-12-23 10:14:42] double free or corruption (!prev)
";
        assert_eq!(
            failure(Some(134), s(0), console).as_deref(),
            Some(
                "It crashed after 1 s (signal 6). Gamescope's last error: Failed to create Xwayland server"
            )
        );
        assert_eq!(
            failure(Some(3), s(4), "").as_deref(),
            Some("It closed after 4 s (exit code 3).")
        );
        // it ended well, was stopped, or was played
        assert_eq!(failure(Some(0), s(1), console), None);
        assert_eq!(failure(None, s(1), console), None);
        assert_eq!(failure(Some(130), s(1), console), None);
        assert_eq!(failure(Some(134), s(900), console), None);
        // Ludrift held it back: its own words, whenever that was
        assert_eq!(
            failure(
                Some(1),
                s(60),
                "[2026-12-23 10:14:41] ludrift-run: can't start: Not enough video memory: 1 GB free\n"
            )
            .as_deref(),
            Some("Not enough video memory: 1 GB free")
        );
    }

    #[test]
    fn only_what_steam_writes_from_now_on_counts() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("logs/gameprocess_log.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, CRASHED).unwrap();
        let logs = Logs::from_now(root.path());
        assert!(!logs.ended(4508340));
        std::fs::write(&file, format!("{CRASHED}{CRASHED}")).unwrap();
        assert!(logs.ended(4508340));
        assert!(logs.failure(4508340, Duration::ZERO).is_some());
        // Steam put the full log aside and began a new one
        std::fs::write(&file, CRASHED.lines().next().unwrap()).unwrap();
        assert!(!logs.ended(4508340));
    }
}
