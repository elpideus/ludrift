//! The manifests: what there is of each game, and its newest version. They're in a GitHub repository of
//! the TwintailTeam's, who keep them up to date with the makers' servers; what a page or a start needs
//! of one is kept in Ludrift's cache.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long an answer counts, before GitHub is asked again.
const ASK_EVERY: Duration = Duration::from_secs(60 * 60);
/// How soon it's asked again when it didn't answer: a start looks more than once, and none of them
/// should wait for a network that isn't there.
const AGAIN_AFTER: Duration = Duration::from_secs(60);
/// How long an answer may take: a game may be waiting to start.
const WITHIN: Duration = Duration::from_secs(5);

/// Where a game's manifest comes from: a GitHub repository (`TwintailTeam/game-manifests`) and the
/// file in it (`hk4e_global.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub repo: String,
    pub file: String,
}

impl Source {
    /// Whether both are what they say, and nothing that leads elsewhere.
    pub fn is_plain(&self) -> bool {
        let name = |s: &str| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        self.repo
            .split_once('/')
            .is_some_and(|(owner, repo)| name(owner) && name(repo))
            && name(&self.file)
    }

    fn url(&self) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/main/{}",
            self.repo, self.file
        )
    }
}

/// What's known of a game, as kept in the cache.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Known {
    /// The newest version, as last heard of.
    pub version: Option<String>,
    /// Its wide picture; empty: it has none. `None`: an older Ludrift asked, which didn't look.
    #[serde(default)]
    pub hero: Option<String>,
    /// When GitHub was last asked (Unix seconds), and whether it answered.
    asked: u64,
    answered: bool,
}

/// A game's newest version. `None`: GitHub never answered.
pub fn of(source: &Source) -> Option<String> {
    known(source).version
}

/// What's known of a game: GitHub is asked at most once an hour, and what it said last counts while it
/// can't be reached.
pub fn known(source: &Source) -> Known {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let cache = ludrift_core::dirs::cache().join("twintail");
    look(&cache, source, now, &|url| {
        ludrift_runtimes::tools::text(url, WITHIN)
    })
}

/// How long a manifest counts, once read: a page asks for it more than once.
const MANIFEST_FOR: Duration = Duration::from_secs(5 * 60);

/// A game's manifest, as it is on GitHub: what each version is made of.
pub fn manifest(source: &Source) -> Result<serde_json::Value, String> {
    type Read = HashMap<Source, (Instant, serde_json::Value)>;
    static READ: LazyLock<Mutex<Read>> = LazyLock::new(Mutex::default);
    let read = || READ.lock().unwrap_or_else(|e| e.into_inner());
    if !source.is_plain() {
        return Err(format!("“{}” isn't the name of a manifest", source.file));
    }
    if let Some((at, m)) = read().get(source)
        && at.elapsed() < MANIFEST_FOR
    {
        return Ok(m.clone());
    }
    let text = ludrift_runtimes::tools::text(&source.url(), 6 * WITHIN)
        .map_err(|e| format!("The list of its versions can't be read from GitHub: {e}"))?;
    let m: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| "GitHub gave something else than the list of its versions.".to_string())?;
    read().insert(source.clone(), (Instant::now(), m.clone()));
    Ok(m)
}

fn look(
    cache: &Path,
    source: &Source,
    now: u64,
    ask: &dyn Fn(&str) -> Result<String, String>,
) -> Known {
    if !source.is_plain() {
        return Known::default();
    }
    let file = cache.join(format!("{}-{}", source.repo.replace('/', "-"), source.file));
    let mut known: Known = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let counts = if known.answered && known.hero.is_some() {
        ASK_EVERY
    } else {
        AGAIN_AFTER
    };
    // asked in the future: the clock was changed since
    if now
        .checked_sub(known.asked)
        .is_some_and(|age| age < counts.as_secs())
    {
        return known;
    }
    let answer = ask(&source.url()).and_then(|text| {
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|m| Some((crate::latest_of(&m)?, crate::kept::pictures(&m).1)))
            .ok_or_else(|| format!("{} names no version", source.file))
    });
    known.asked = now;
    known.answered = answer.is_ok();
    match answer {
        Ok((version, hero)) => {
            known.version = Some(version);
            known.hero = Some(hero.unwrap_or_default());
        }
        Err(why) => eprintln!("ludrift: a game's newest version isn't known: {why}"),
    }
    // whole or not at all: another Ludrift may read it now
    let part = file.with_extension(format!("{}.part", std::process::id()));
    let _ = std::fs::create_dir_all(cache);
    let _ = serde_json::to_string(&known)
        .map_err(std::io::Error::from)
        .and_then(|t| std::fs::write(&part, t))
        .and_then(|()| std::fs::rename(&part, &file));
    known
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn genshin() -> Source {
        Source {
            repo: "TwintailTeam/game-manifests".into(),
            file: "hk4e_global.json".into(),
        }
    }

    #[test]
    fn github_is_asked_once_an_hour_and_its_last_answer_stays_offline() {
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("cache/twintail");
        let asked = Cell::new(0);
        let says = |version: &'static str| {
            let asked = &asked;
            move |url: &str| {
                asked.set(asked.get() + 1);
                assert_eq!(
                    url,
                    "https://raw.githubusercontent.com/TwintailTeam/game-manifests/main/hk4e_global.json"
                );
                Ok(format!(
                    r#"{{"latest_version": "{version}", "assets": {{"game_background": "https://x/{version}"}}}}"#
                ))
            }
        };
        let offline = |_: &str| {
            asked.set(asked.get() + 1);
            Err("offline".to_string())
        };
        let t = 1_800_000_000;
        let hour = ASK_EVERY.as_secs();
        // offline from the start: nothing is known, and it isn't asked at every look
        assert_eq!(look(&cache, &genshin(), t, &offline).version, None);
        assert_eq!(look(&cache, &genshin(), t + 5, &offline).version, None);
        assert_eq!(asked.get(), 1);
        // it answers: that counts for an hour
        let t = t + AGAIN_AFTER.as_secs();
        let v = look(&cache, &genshin(), t, &says("7.3.0")).version;
        assert_eq!((v.as_deref(), asked.get()), (Some("7.3.0"), 2));
        let v = look(&cache, &genshin(), t + hour - 1, &says("7.4.0")).version;
        assert_eq!((v.as_deref(), asked.get()), (Some("7.3.0"), 2));
        let v = look(&cache, &genshin(), t + hour, &says("7.4.0")).version;
        assert_eq!((v.as_deref(), asked.get()), (Some("7.4.0"), 3));
        // offline again: what it said last
        let v = look(&cache, &genshin(), t + 3 * hour, &offline).version;
        assert_eq!((v.as_deref(), asked.get()), (Some("7.4.0"), 4));
        // the clock went back: asked again
        let v = look(&cache, &genshin(), t - hour, &says("7.5.0")).version;
        assert_eq!((v.as_deref(), asked.get()), (Some("7.5.0"), 5));
        // its picture is the last one's
        let t = t - hour;
        let v = look(&cache, &genshin(), t + 5, &offline);
        assert_eq!(
            (v.hero.as_deref(), asked.get()),
            (Some("https://x/7.5.0"), 5)
        );
        // only the answer is left in the cache
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    }

    #[test]
    fn an_answer_that_isnt_a_manifest_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let manifest = |_: &str| Ok(r#"{"latest_version": "7.3.0"}"#.to_string());
        look(d.path(), &genshin(), 1_800_000_000, &manifest);
        let page = |_: &str| Ok("<html>Sign in to this Wi-Fi</html>".to_string());
        let v = look(d.path(), &genshin(), 1_900_000_000, &page).version;
        assert_eq!(v.as_deref(), Some("7.3.0"));
    }

    #[test]
    fn only_a_repositorys_file_is_asked_for() {
        let d = tempfile::tempdir().unwrap();
        let ask = |url: &str| panic!("asked for {url}");
        for (repo, file) in [
            ("", ""),
            ("TwintailTeam", "hk4e_global.json"),
            ("TwintailTeam/game-manifests", "../../x.json"),
            ("../game-manifests", "hk4e_global.json"),
            ("a/b/c", "hk4e_global.json"),
            ("a/b?x", "hk4e_global.json"),
        ] {
            let source = Source {
                repo: repo.into(),
                file: file.into(),
            };
            assert_eq!(look(d.path(), &source, 1_800_000_000, &ask).version, None);
        }
    }
}
