//! The licenses (EULAs) Steam asks to accept, shown in Ludrift: before an install, and before a game
//! starts that was never asked about here (moved in from another Steam, or its license is new).
//!
//! What the user accepted is kept in `steam-licenses.json` until Steam has recorded it, which it
//! only does while it runs.

use crate::instance::Instance;
use ludrift_core::{Question, dirs};
use ludrift_steam::Eula;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A game's licenses, from Steam's app cache.
pub fn of(steam: &Instance, app: u64) -> Vec<Eula> {
    ludrift_steam::app_info(&steam.root(), app)
        .map(|a| a.eulas)
        .unwrap_or_default()
}

/// Puts licenses to the user, one after the other; false: one was declined.
pub fn ask(game: &str, licenses: &[Eula], ask: &dyn Fn(&Question) -> bool) -> bool {
    licenses.iter().all(|l| {
        ask(&Question {
            game: game.to_string(),
            title: match l.name.as_str() {
                "" => "License agreement".into(),
                name => name.to_string(),
            },
            text: crate::license_text(&l.url),
            url: crate::license_url(&l.url),
        })
    })
}

fn file() -> PathBuf {
    dirs::data().join("steam-licenses.json")
}

/// The versions accepted in Ludrift, by account and license.
type Accepted = BTreeMap<String, String>;

fn accepted() -> Accepted {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn key(steam: &Instance, l: &Eula) -> String {
    format!("{}:{}", steam.account().unwrap_or(0), l.id)
}

/// Keeps what the user accepted.
pub fn remember(steam: &Instance, licenses: &[Eula]) -> Result<(), String> {
    if licenses.is_empty() {
        return Ok(());
    }
    let mut all = accepted();
    all.extend(licenses.iter().map(|l| (key(steam, l), l.version.clone())));
    let told = |e: std::io::Error| format!("{}: {e}", file().display());
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dirs::data()).map_err(told)?;
    std::fs::write(file(), text).map_err(told)
}

/// The version `said`, or a newer one, is the license's.
fn covers(said: Option<u64>, l: &Eula) -> bool {
    said.is_some_and(|v| v >= l.version.parse().unwrap_or(0))
}

/// Those of a game's licenses Steam hasn't recorded, told apart: accepted in Ludrift, and still to
/// ask about.
pub fn open(steam: &Instance, app: u64) -> (Vec<Eula>, Vec<Eula>) {
    let here = accepted();
    of(steam, app)
        .into_iter()
        .filter(|l| {
            !covers(
                ludrift_steam::accepted_license(&steam.root(), app, &l.id),
                l,
            )
        })
        .partition(|l| covers(here.get(&key(steam, l)).map(|v| v.parse().unwrap_or(0)), l))
}

/// Licenses as the bridge takes them: `[["<id>", "<version>"], …]`.
pub fn json(licenses: &[Eula]) -> String {
    let all: Vec<(&str, &str)> = licenses
        .iter()
        .map(|l| (l.id.as_str(), l.version.as_str()))
        .collect();
    serde_json::json!(all).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_license_is_asked_about_again() {
        let l = |version: &str| Eula {
            id: "4508340_eula_0".into(),
            version: version.into(),
            ..Eula::default()
        };
        assert!(!covers(None, &l("3")));
        assert!(!covers(Some(2), &l("3")));
        assert!(covers(Some(3), &l("3")));
        // Steam gives some no version, or 0
        assert!(!covers(None, &l("")));
        assert!(covers(Some(0), &l("")));
        assert_eq!(json(&[l("3")]), r#"[["4508340_eula_0","3"]]"#);
    }

    #[test]
    fn declining_one_ends_the_asking() {
        let two = [Eula::default(), Eula::default()];
        let asked = std::cell::Cell::new(0);
        let answer = |yes: bool| {
            asked.set(0);
            ask("NTE", &two, &|q| {
                assert_eq!(
                    (q.game.as_str(), q.title.as_str()),
                    ("NTE", "License agreement")
                );
                asked.set(asked.get() + 1);
                yes
            })
        };
        assert!(!answer(false));
        assert_eq!(asked.get(), 1);
        assert!(answer(true));
        assert_eq!(asked.get(), 2);
    }
}
