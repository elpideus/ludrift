//! Steam's cloud question at a start: another device still holds the game (it plays or has it
//! suspended there, or hasn't uploaded its saves), the saves differ, or the sync failed. Steam asks
//! "play anyway?". Ludrift says what's wrong and doesn't start it; pressing Play again within ten
//! minutes is the "anyway".

use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a told problem makes the next Play go on regardless.
const AGAIN_WITHIN: Duration = Duration::from_secs(600);

fn mark(app: u64) -> PathBuf {
    ludrift_core::dirs::state().join(format!("cloud-anyway-{app}"))
}

/// Whether this start goes on despite the cloud; asked once.
pub fn take(app: u64) -> bool {
    taken(&mark(app))
}

fn taken(mark: &Path) -> bool {
    let fresh = std::fs::metadata(mark)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago < AGAIN_WITHIN));
    let _ = std::fs::remove_file(mark);
    fresh
}

/// Remembers that the user was told, and says it. `why` is Steam's word for the problem, `log` what
/// its cloud log got during this start.
pub fn refused(app: u64, why: &str, log: &str) -> String {
    let _ = std::fs::create_dir_all(ludrift_core::dirs::state());
    let _ = std::fs::write(mark(app), "");
    told(why, log)
}

fn told(why: &str, log: &str) -> String {
    let problem = match why {
        "pendingcloudsessions" => format!(
            "{} still has this game open or suspended, or hasn't uploaded its saves. Quit it there.",
            machine(log).unwrap_or("Another device")
        ),
        "cloudconflict" => "The saves here and in Steam Cloud differ.".into(),
        _ => "Steam Cloud couldn't sync the saves.".into(),
    };
    format!("{problem} Press Play again to play anyway; saves may conflict.")
}

/// The device Steam's cloud log names: `Operation '4' from machine 'DroidDeck'`.
fn machine(log: &str) -> Option<&str> {
    let (_, after) = log.rsplit_once("from machine '")?;
    let name = after.lines().next()?.trim_end().strip_suffix('\'')?;
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_device_is_named() {
        let log = "[..] [AppID 599140] BYieldingAppLaunchIntent returned 1 pending remote operations:\n\
                   [..] \tOperation '4' from machine 'DroidDeck'\n[..] saved\n";
        assert!(told("pendingcloudsessions", log).starts_with("DroidDeck still has this game"));
        assert!(told("pendingcloudsessions", "").starts_with("Another device "));
        assert!(told("cloudconflict", log).starts_with("The saves here"));
    }

    #[test]
    fn a_second_play_goes_on_once() {
        let mark = std::env::temp_dir().join(format!("ludrift-cloud-{}", std::process::id()));
        assert!(!taken(&mark));
        std::fs::write(&mark, "").unwrap();
        assert!(taken(&mark));
        assert!(!taken(&mark));
    }
}
