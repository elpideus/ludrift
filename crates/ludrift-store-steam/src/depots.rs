//! Having Steam download a depot of an older build, through its console: `download_depot <app>
//! <depot> <manifest> [<manifest that's here>]`. Given both, it fetches only the files that differ. They
//! go into a folder of Steam's own (`…/steamapps/content/app_<app>/depot_<depot>`), never into the
//! game.
//!
//! The command itself answers nothing. What comes of it is in Steam's console log.

use crate::end::From as Log;
use crate::{bridge, live_progress, private_net::Private};
use ludrift_core::{Progress, STOPPED, beside, files};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A depot to download.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub depot: u64,
    pub manifest: String,
    /// The one that's here: only what differs from it is fetched. `None`: all of it.
    pub here: Option<String>,
}

impl Wanted {
    /// The line for Steam's console.
    fn command(&self, app: u64) -> String {
        let here = self.here.as_deref().unwrap_or("");
        format!(
            "download_depot {app} {} {} {here}",
            self.depot, self.manifest
        )
        .trim_end()
        .to_string()
    }
}

/// What the console log says about a download.
#[derive(Debug, PartialEq)]
enum Said {
    Nothing,
    /// It downloads so many bytes.
    Began(u64),
    /// Its files are in this folder.
    Done(String),
    Failed(String),
}

/// Reads the log from the moment the command was given.
fn said(log: &str, w: &Wanted) -> Said {
    let mut last = Said::Nothing;
    for line in log.lines() {
        // `[2026-12-23 20:42:57] Downloading depot 1238841 (285 files, 2187 MB) ... `
        if let Some((_, rest)) = line.split_once(&format!("Downloading depot {} (", w.depot)) {
            let mb = rest
                .split_once(" MB)")
                .and_then(|(l, _)| l.rsplit(' ').next())
                .and_then(|n| n.parse::<u64>().ok());
            last = Said::Began(mb.unwrap_or(0) << 20);
        } else if let Some((_, rest)) = line.split_once("Depot download complete : \"") {
            // `… : "/…/Steam/steamrt64\steamapps\content\app_1\depot_2" (manifest 9024089880317800404) `
            if let Some((folder, rest)) = rest.split_once('"')
                && rest.contains(&format!("(manifest {})", w.manifest))
            {
                last = Said::Done(folder.replace('\\', "/"));
            }
        } else if let Some((_, why)) = line.split_once("Depot download failed") {
            last = Said::Failed(why.trim_matches([' ', ':', '.']).to_string());
        }
    }
    last
}

/// The bytes a download comes to once it's unpacked, from Steam's content log: `AppID 1 update
/// started : download 0/2293300768, …, stage 0/4097526303`.
fn unpacked(log: &str, app: u64) -> Option<u64> {
    let start = format!("AppID {app} update started : ");
    let line = log.lines().rev().find_map(|l| l.split_once(&start))?.1;
    let (_, rest) = line.split_once("stage ")?;
    rest.split_once('/')?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Where Steam puts a depot it downloaded this way. (The first part is the folder of its program,
/// which has changed over the years.)
pub fn folder(root: &Path, app: u64, depot: u64) -> Option<PathBuf> {
    left(root, app)
        .into_iter()
        .map(|a| a.join(format!("depot_{depot}")))
        .find(|f| is_folder(f))
}

/// Everything downloaded this way for a game and not used yet.
pub fn left(root: &Path, app: u64) -> Vec<PathBuf> {
    ["steamrt64", "", "ubuntu12_32"]
        .iter()
        .map(|p| root.join(p).join("steamapps/content"))
        .map(|c| c.join(format!("app_{app}")))
        .filter(|f| is_folder(f))
        .collect()
}

fn is_folder(f: &Path) -> bool {
    std::fs::symlink_metadata(f).is_ok_and(|m| m.is_dir())
}

/// Deletes what was downloaded, once it's used, with Steam's record of which pieces are there.
pub fn clean(root: &Path, app: u64, depot: u64) {
    for all in left(root, app) {
        let of = all.join(format!("depot_{depot}"));
        if is_folder(&of) && std::fs::remove_dir_all(&of).is_err() {
            continue;
        }
        // the app's folder, when that was all in it
        let _ = std::fs::remove_file(state(&all, app, depot));
        let _ = std::fs::remove_dir(&all);
    }
}

/// Steam's record of a depot's pieces it has. It believes that record, not the files: without them
/// it says it's done and downloads nothing.
fn state(all: &Path, app: u64, depot: u64) -> PathBuf {
    all.join(format!("state_{app}_{depot}.patch"))
}

/// Has Steam look again at which files of a depot are there.
pub fn forget(root: &Path, app: u64, depot: u64) {
    for all in left(root, app) {
        let _ = std::fs::remove_file(state(&all, app, depot));
    }
}

/// Downloads a depot with a Steam that runs, telling its progress. Gives the folder it's in.
pub fn download(
    private: &Private,
    root: &Path,
    app: u64,
    w: &Wanted,
    progress: &Progress,
) -> Result<PathBuf, String> {
    // a record whose files are gone (a download by hand, cleaned up by hand)
    let any = |f: PathBuf| std::fs::read_dir(f).is_ok_and(|mut d| d.next().is_some());
    if !folder(root, app, w.depot).is_some_and(any) {
        forget(root, app, w.depot);
    }
    let console = Log::now(root.join("logs/console_log.txt"));
    let content = Log::now(root.join("logs/content_log.txt"));
    bridge(private, &["console", &w.command(app)])?;
    let mut moved = Instant::now();
    let (mut was, mut roomy) = (0, false);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if progress.stopped() {
            return Err(STOPPED.into());
        }
        if !private.alive() {
            return Err("Steam closed while it was downloading.".into());
        }
        match said(&console.since(), w) {
            Said::Done(told) => {
                let told = PathBuf::from(told);
                let ours = told.starts_with(root) && told.is_dir();
                return ours
                    .then_some(told)
                    .or_else(|| folder(root, app, w.depot))
                    .ok_or("Steam downloaded it, but the files aren't there.".into());
            }
            Said::Failed(why) => return Err(failure(&why)),
            Said::Nothing if moved.elapsed() > Duration::from_secs(120) => {
                return Err("Steam didn't start the download.".into());
            }
            Said::Nothing => {}
            Said::Began(bytes) => {
                let all = unpacked(&content.since(), app).unwrap_or(bytes).max(bytes);
                if !roomy {
                    beside::room_for(root, all)?;
                    roomy = true;
                }
                let done = match live_progress(private, app) {
                    Some(live) => {
                        live.tell(progress);
                        live.done
                    }
                    None => {
                        let there = folder(root, app, w.depot).map_or(0, |f| on_drive(&f));
                        progress.at(there.min(all.saturating_sub(1)), all);
                        there
                    }
                };
                if done != was {
                    (was, moved) = (done, Instant::now());
                }
                if moved.elapsed() > Duration::from_secs(900) {
                    return Err("The download stands still: check the internet connection.".into());
                }
            }
        }
    }
}

/// Steam's reason, in plain words where it's known.
fn failure(why: &str) -> String {
    let low = why.to_lowercase();
    if low.contains("access denied") || low.contains("missing license") {
        "This Steam account may not download that depot.".into()
    } else if low.contains("manifest") {
        format!("Steam doesn't have that manifest any more ({why}).")
    } else if why.is_empty() {
        "Steam couldn't download it.".into()
    } else {
        format!("Steam couldn't download it: {why}.")
    }
}

/// What a folder takes on the drive so far: Steam makes its files at full length first.
fn on_drive(folder: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    let mut all = 0;
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        all += match e.metadata() {
            Ok(m) if m.is_dir() => on_drive(&e.path()),
            Ok(m) => m.blocks() * 512,
            Err(_) => 0,
        };
    }
    all
}

/// Where a downloaded file is, whatever the case Steam wrote it in.
pub fn file(folder: &Path, path: &str) -> PathBuf {
    files::find(folder, path).unwrap_or_else(|| folder.join(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> Wanted {
        Wanted {
            depot: 1002,
            manifest: "9024089880317800404".into(),
            here: Some("6522350665639726079".into()),
        }
    }

    #[test]
    fn the_line_for_the_console() {
        assert_eq!(
            wanted().command(1001),
            "download_depot 1001 1002 9024089880317800404 6522350665639726079"
        );
        let whole = Wanted {
            here: None,
            ..wanted()
        };
        assert_eq!(
            whole.command(1001),
            "download_depot 1001 1002 9024089880317800404"
        );
    }

    #[test]
    fn what_the_console_says() {
        let w = wanted();
        assert_eq!(
            said("[t] System startup time: 3.04 seconds\n", &w),
            Said::Nothing
        );
        let began = "[2026-12-23 20:42:57] Downloading depot 1002 (285 files, 2187 MB) ... \n";
        assert_eq!(said(began, &w), Said::Began(2187 << 20));
        // another depot's says nothing of this one
        let other = began.replace("1002", "1003");
        assert_eq!(said(&other, &w), Said::Nothing);
        let done = format!(
            "{began}[2026-12-23 20:48:36] Depot download complete : \"/g/Steam/steamrt64\\steamapps\\content\\app_1001\\depot_1002\" (manifest 9024089880317800404) \n"
        );
        assert_eq!(
            said(&done, &w),
            Said::Done("/g/Steam/steamrt64/steamapps/content/app_1001/depot_1002".into())
        );
        // of another manifest: an earlier one's
        let earlier = done.replace("9024089880317800404", "1");
        assert_eq!(said(&earlier, &w), Said::Began(2187 << 20));
        let failed = "[t] Depot download failed : Manifest not available\n";
        assert_eq!(
            said(failed, &w),
            Said::Failed("Manifest not available".into())
        );
        assert!(failure("Manifest not available").contains("any more"));
    }

    #[test]
    fn how_much_a_download_is_unpacked() {
        let log = "\
[t] AppID 1001 update started : download 0/63206994784, store 0/0, reuse 0/0, delta 0/0, stage 0/87424478974 
[t] AppID 1001 update started : download 0/2293300768, store 0/0, reuse 0/0, delta 0/0, stage 0/4097526303 
[t] AppID 7 update started : download 0/5, store 0/0, reuse 0/0, delta 0/0, stage 0/6 
";
        assert_eq!(unpacked(log, 1001), Some(4097526303));
        assert_eq!(unpacked(log, 1002), None);
    }

    #[test]
    fn a_downloaded_depot_is_found_and_cleaned_away() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("steamrt64/steamapps/content/app_1/depot_2");
        assert_eq!(folder(d.path(), 1, 2), None);
        std::fs::create_dir_all(at.join("Data")).unwrap();
        std::fs::write(at.join("Data/A.pak"), "x").unwrap();
        // Steam's record of its pieces stays beside it
        std::fs::write(at.with_file_name("state_1_2.patch"), "x").unwrap();
        assert_eq!(folder(d.path(), 1, 2), Some(at.clone()));
        assert_eq!(file(&at, "data/a.pak"), at.join("Data/A.pak"));
        // another depot's record stays when one is looked at again
        let other = at.with_file_name("state_1_3.patch");
        std::fs::write(&other, "x").unwrap();
        forget(d.path(), 1, 3);
        assert!(!other.exists() && at.with_file_name("state_1_2.patch").exists());
        clean(d.path(), 1, 2);
        assert_eq!(folder(d.path(), 1, 2), None);
        assert!(d.path().join("steamrt64/steamapps/content").is_dir());
        assert!(!at.parent().unwrap().exists());
    }
}
