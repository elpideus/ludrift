//! The community's game profiles: the repository they live in, downloading its signed bundle, the
//! updates that wait for you, and sharing your own settings as a profile (copy, save, submit).
//!
//! The repository's checks build `profiles.json` from its `profiles/` folder and sign it; Ludrift
//! downloads it with its `.sig` when the window opens (never while a game starts), and uses it only
//! when the signature verifies against the key below. Profiles are data, and every one is checked
//! again here exactly as a local one is.

use crate::Paths;
use crate::config::{self, AppConfig, GameConfig};
use crate::profile::{self, Installed, Profile, Profiles};
use crate::schema::Schema;
use serde::Serialize;
use std::time::Duration;

/// Where the community's profiles live.
pub const REPOSITORY: &str = "https://github.com/elpideus/ludrift-profiles";

/// The bundle the repository's checks make, and beside it its signature (`.sig`).
pub const BUNDLE_URL: &str =
    "https://github.com/elpideus/ludrift-profiles/releases/download/bundle/profiles.json";

/// The key the repository signs the bundle with (minisign, Ed25519; its secret half is the
/// repository's LUDRIFT_PROFILES_KEY). A bundle that doesn't verify against it isn't used.
pub const PUBLIC_KEY: &str = "RWSrUqCSZkTruzg6ZSnym6A+mWvnuiOAItZotfkgfCBfP9G8HmCPWWl0";

/// The most a bundle may weigh.
const LIMIT: u64 = 16 * 1024 * 1024;

/// Undo stays offered this long after an update was taken.
const UNDO_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

/// Checks a minisign signature (the `.sig` file's text) of `data` against a public key (base64).
pub fn verify(data: &[u8], signature: &str, key: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::from_base64(key).map_err(|e| format!("the key: {e}"))?;
    let sig = minisign_verify::Signature::decode(signature)
        .map_err(|e| format!("the bundle's signature doesn't read: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|_| "the profile bundle's signature doesn't match Ludrift's key".to_string())
}

/// The key bundles are checked with. Only a build for testing takes another, from
/// LUDRIFT_PROFILES_PUBKEY.
fn public_key() -> String {
    if cfg!(debug_assertions)
        && let Ok(k) = std::env::var("LUDRIFT_PROFILES_PUBKEY")
    {
        return k;
    }
    PUBLIC_KEY.to_string()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("Ludrift/0.1 (Linux game launcher)")
        .build()
        .new_agent()
}

/// A file from the web, or from disk for a `file://` address or a path (tests, a local repository).
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url
        .strip_prefix("file://")
        .or(url.starts_with('/').then_some(url))
    {
        return std::fs::read(path).map_err(|e| format!("{path}: {e}"));
    }
    agent()
        .get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))
}

/// What a download of the bundle did.
#[derive(Debug, Default, Serialize)]
pub struct Updated {
    #[serde(flatten)]
    pub installed: Installed,
    /// The updates were taken at once (Update profiles automatically); otherwise they wait for you.
    pub taken: bool,
    /// How many profiles the bundle holds.
    pub count: usize,
}

/// Downloads the community's bundle (from LUDRIFT_PROFILES_URL, if set: its signature must still
/// verify), checks its signature and puts in what's new (see `profile::install_bundle`).
pub fn update(paths: &Paths) -> Result<Updated, String> {
    let url = std::env::var("LUDRIFT_PROFILES_URL").unwrap_or_else(|_| BUNDLE_URL.to_string());
    update_from(paths, &url, &public_key())
}

/// `update`, from this address, checked against this key.
pub fn update_from(paths: &Paths, url: &str, key: &str) -> Result<Updated, String> {
    let data = fetch(url)?;
    let sig = fetch(&format!("{url}.sig"))?;
    verify(&data, &String::from_utf8_lossy(&sig), key)?;
    let bundle = profile::read_bundle(std::str::from_utf8(&data).map_err(|e| e.to_string())?)?;
    let app = AppConfig::load(paths)?;
    let installed = profile::install_bundle(paths, &bundle, app.auto_profile_updates);
    let stamp = paths.data.join("profiles").join(".updated");
    let _ = std::fs::create_dir_all(paths.data.join("profiles"));
    let _ = std::fs::write(
        &stamp,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
            .to_string(),
    );
    Ok(Updated {
        installed,
        taken: app.auto_profile_updates,
        count: bundle.profiles.len(),
    })
}

/// One profile Ludrift knows.
#[derive(Debug, Serialize)]
pub struct Known {
    pub id: String,
    pub name: String,
    pub version: u32,
    /// community (downloaded), folder (LUDRIFT_PROFILES_DIR) or yours (~/.config/ludrift/profiles)
    pub from: &'static str,
}

/// A newer version of a profile, waiting for you.
#[derive(Debug, Serialize)]
pub struct Waiting {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub from_version: Option<u32>,
    pub changes: Vec<profile::Change>,
}

#[derive(Debug, Serialize)]
pub struct List {
    /// When the community's profiles were last downloaded (Unix seconds).
    pub updated: Option<u64>,
    /// Updates are taken as they come (otherwise they wait for you).
    pub automatic: bool,
    pub profiles: Vec<Known>,
    pub waiting: Vec<Waiting>,
    /// Profile files that couldn't be used, and why.
    pub problems: Vec<String>,
    /// Where they live, to look or help.
    pub repository: &'static str,
}

/// The profiles Ludrift knows, and the updates that wait.
pub fn list(paths: &Paths) -> Result<List, String> {
    let app = AppConfig::load(paths)?;
    let dirs = profile::dirs(paths);
    let all = Profiles::load(&dirs);
    let mut profiles = Vec::new();
    for (i, dir) in dirs.iter().enumerate() {
        let from = match i {
            0 => "community",
            _ if i == dirs.len() - 1 => "yours",
            _ => "folder",
        };
        for p in Profiles::load(std::slice::from_ref(dir))
            .by_id
            .into_values()
        {
            profiles.retain(|k: &Known| k.id != p.id);
            profiles.push(Known {
                id: p.id,
                name: p.name,
                version: p.version,
                from,
            });
        }
    }
    profiles.sort_by_key(|p| p.name.to_lowercase());
    let mut waiting = Vec::new();
    if let Ok(entries) = std::fs::read_dir(paths.data.join("profiles-pending")) {
        let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let Some(id) = f.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let current = all.get(id);
            if let Some(new) = profile::pending(paths, id, current) {
                waiting.push(Waiting {
                    id: id.to_string(),
                    name: new.name.clone(),
                    version: new.version,
                    from_version: current.map(|c| c.version),
                    changes: current.map(|c| profile::diff(c, &new)).unwrap_or_default(),
                });
            }
        }
    }
    let updated = std::fs::read_to_string(paths.data.join("profiles").join(".updated"))
        .ok()
        .and_then(|t| t.trim().parse().ok());
    Ok(List {
        updated,
        automatic: app.auto_profile_updates,
        profiles,
        waiting,
        problems: all
            .problems
            .iter()
            .map(|(f, e)| format!("{}: {e}", f.display()))
            .collect(),
        repository: REPOSITORY,
    })
}

/// Whether Undo is still offered for a profile update you took.
pub fn can_undo(paths: &Paths, id: &str) -> bool {
    std::fs::metadata(
        paths
            .data
            .join("profiles-previous")
            .join(format!("{id}.toml")),
    )
    .and_then(|m| m.modified())
    .ok()
    .and_then(|t| t.elapsed().ok())
    .is_some_and(|age| age < UNDO_FOR)
}

/// Takes a profile update that waits.
pub fn take(paths: &Paths, id: &str) -> Result<(), String> {
    let all = Profiles::load(&profile::dirs(paths));
    if profile::pending(paths, id, all.get(id)).is_none() {
        return Err(format!("no update of “{id}” waits"));
    }
    profile::apply_pending(paths, id)
}

/// Puts back the profile an update replaced; the update waits again.
pub fn undo(paths: &Paths, id: &str) -> Result<(), String> {
    if !can_undo(paths, id) {
        return Err(format!("“{id}” has no update to undo"));
    }
    profile::undo_apply(paths, id)
}

// ------------------------------------------------------------------------------------------ sharing

/// A game's settings as a profile, to copy, save or submit.
#[derive(Debug, Serialize)]
pub struct Draft {
    pub id: String,
    pub name: String,
    /// The profile file's text.
    pub text: String,
    /// The file it goes in, in the repository.
    pub file: String,
    /// The repository doesn't have it yet (a new file; otherwise a change to one).
    pub new: bool,
    /// The page that submits it: a new file's page, or an issue with the changes.
    pub submit: String,
}

/// A profile made from a game's settings: its community profile (when it has one) with the values
/// you gave the game as suggestions, each with an empty reason to fill in. Only settings profiles
/// may suggest go in: nothing that names this PC's paths, programs or arguments.
pub fn draft(paths: &Paths, game: &GameConfig) -> Result<Draft, String> {
    let all = Profiles::load(&profile::dirs(paths));
    let community = Profiles::load(&[paths.data.join("profiles")]);
    let found = game
        .info
        .profile
        .as_deref()
        .and_then(|p| all.get(p))
        .or_else(|| game.info.steam.and_then(|s| all.for_steam(s)))
        .or_else(|| match (&game.info.store, &game.info.store_id) {
            (Some(store), Some(id)) => all.for_store(store, id),
            _ => None,
        });
    let mut p = match found {
        Some(p) => p.clone(),
        None => {
            let id = crate::slug(&game.info.name);
            let mut p = Profile {
                schema: profile::SCHEMA,
                id: if id.is_empty() { game.key.clone() } else { id },
                name: game.info.name.clone(),
                engine: game.info.engine.clone(),
                ..Default::default()
            };
            if let Some(s) = game.info.steam.filter(|s| *s <= u64::from(u32::MAX >> 1)) {
                p.steam.push(s);
            }
            match (game.info.store.as_deref(), &game.info.store_id) {
                (Some("epic"), Some(id)) => p.epic.push(id.clone()),
                (Some("gog"), Some(id)) => p.gog.extend(id.parse::<u64>().ok()),
                _ => {}
            }
            p
        }
    };
    p.schema = profile::SCHEMA;
    let base_version = community
        .get(&p.id)
        .map_or(p.version, |c| c.version.max(p.version));
    p.version = base_version + 1;
    let schema = Schema::for_game(Some(&p));
    let defaults = schema.defaults();
    let mut added = 0;
    for (key, value) in &game.values {
        let Some(def) = schema.get(key) else { continue };
        if !def.suggestable || def.hidden {
            continue;
        }
        let had = p.suggest.get(key);
        let is_default = defaults.get(key).is_some_and(|d| d.same(value));
        if had.is_none_or(|h| !h.value.same(value)) && (had.is_some() || !is_default) {
            let why = had
                .filter(|h| h.value.same(value))
                .map(|h| h.why.clone())
                .unwrap_or_default();
            p.suggest.insert(
                key.clone(),
                profile::Suggestion {
                    value: value.clone(),
                    why,
                    when: None,
                },
            );
            added += 1;
        }
    }
    if found.is_none() && added == 0 {
        return Err(format!(
            "{} uses Ludrift's defaults: there's nothing to share yet",
            game.info.name
        ));
    }
    let body = tidy(&toml::to_string(&p).map_err(|e| e.to_string())?);
    let text = format!(
        "# {} — a Ludrift game profile (CC BY-SA 4.0). Give every suggestion its why.\n{body}",
        p.name
    );
    // what goes out must read back exactly as Ludrift checks profiles
    Profile::parse(&text).map_err(|e| format!("the profile made from {}: {e}", game.info.name))?;
    let new = community.get(&p.id).is_none();
    let file = format!("profiles/{}.toml", p.id);
    let submit = if new {
        format!(
            "{REPOSITORY}/new/main/profiles?filename={}&value={}",
            encode(&format!("{}.toml", p.id)),
            encode(&text)
        )
    } else {
        let body = format!(
            "Changes to `{file}`, made by Ludrift from my settings:\n\n```toml\n{text}```\n"
        );
        format!(
            "{REPOSITORY}/issues/new?title={}&body={}",
            encode(&format!("{}: profile changes", p.name)),
            encode(&body)
        )
    };
    Ok(Draft {
        id: p.id,
        name: p.name,
        text,
        file,
        new,
        submit,
    })
}

/// Writes a profile as people write them: one line per suggestion, choice list, preset's values and
/// environment (`frame_cap = { value = 60, why = "…" }`), not a table each.
fn tidy(text: &str) -> String {
    use toml_edit::{DocumentMut, Item, Table, Value as V};
    let Ok(mut doc) = text.parse::<DocumentMut>() else {
        return text.to_string();
    };
    let inline = |item: Item| -> Item {
        let mut v = match item {
            Item::Table(t) => V::InlineTable(t.into_inline_table()),
            Item::ArrayOfTables(a) => V::Array(a.into_array()),
            Item::Value(v) => v,
            other => return other,
        };
        v.decor_mut().clear();
        Item::Value(v)
    };
    // the table again, its keys written afresh, with `which` of them on one line
    let redo = |t: &mut Table, which: Option<&str>| {
        let pairs: Vec<(String, Item)> = std::mem::take(t)
            .into_iter()
            .map(|(k, v)| match which {
                Some(w) if k != w => (k, v),
                _ => (k, inline(v)),
            })
            .collect();
        for (k, v) in pairs {
            t.insert(&k, v);
        }
    };
    for (section, inner) in [
        ("suggest", None),
        ("options", None),
        ("presets", Some("values")),
        ("settings", Some("env")),
    ] {
        let Some(t) = doc.get_mut(section).and_then(Item::as_table_mut) else {
            continue;
        };
        match inner {
            None => {
                redo(t, None);
                t.set_implicit(false);
            }
            Some(key) => {
                for (_, item) in t.iter_mut() {
                    if let Some(sub) = item.as_table_mut() {
                        redo(sub, Some(key));
                    }
                }
            }
        }
    }
    let mut out = String::new();
    for line in doc.to_string().lines() {
        // one blank line between sections, none at the end
        if line.trim().is_empty() && (out.is_empty() || out.ends_with("\n\n")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    format!("{}\n", out.trim_end())
}

/// Percent-encodes text for a web address's query.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A game's settings file, found as the settings actions find it.
pub fn game_of(paths: &Paths, which: &crate::page::Which) -> Result<GameConfig, String> {
    crate::page::existing_game(paths, which)?
        .ok_or_else(|| "the game uses Ludrift's defaults: there's nothing to share yet".to_string())
}

/// The presets a game can pick, by id: yours, then its profile's.
pub fn preset_known(paths: &Paths, game: &GameConfig, id: &str) -> Result<bool, String> {
    let app = AppConfig::load(paths)?;
    let all = Profiles::load(&profile::dirs(paths));
    let p = crate::page::profile_for(&all, game);
    Ok(crate::resolve::preset_values(&app, p, id).is_some())
}

/// Pins a preset on a game (None: the one for every game applies again). The game gets its
/// settings file now if it had none.
pub fn pin(paths: &Paths, which: &crate::page::Which, preset: Option<&str>) -> Result<(), String> {
    let key = crate::page::key(paths, which)?;
    let (games, _) = config::all_games(paths);
    let mut game = games
        .into_iter()
        .find(|g| g.key == key)
        .ok_or_else(|| format!("no settings file “{key}”"))?;
    if let Some(id) = preset
        && !preset_known(paths, &game, id)?
    {
        return Err(format!("“{id}” isn't a preset {} can use", game.info.name));
    }
    game.pin(preset);
    game.save()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;

    fn setup() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        (d, p)
    }

    /// A throwaway key, and a signature made with it, as the repository's checks make them.
    fn signed(data: &[u8]) -> (String, String) {
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        let sig = minisign::sign(None, &pair.sk, std::io::Cursor::new(data), None, None).unwrap();
        (pair.pk.to_base64(), sig.into_string())
    }

    const VALHEIM: &str = r#"
schema = 1
id = "valheim"
version = 3
name = "Valheim"
steam = [892970]
gog = [1207664643]
proton = "GE-Proton10-25"

[suggest]
render_scale = { value = 67, why = "Keeps 60 FPS on the Deck.", when = "steam_deck" }
frame_cap = { value = 60, why = "The physics run at 60." }

[presets.steam-deck]
name = "Steam Deck"
values = { render_scale = 67, frame_cap = 40 }
"#;

    #[test]
    fn only_a_bundle_signed_with_the_key_is_used() {
        let data = br#"{"schema":1,"profiles":{}}"#;
        let (key, sig) = signed(data);
        assert!(verify(data, &sig, &key).is_ok());
        assert!(
            verify(br#"{"schema":1,"profiles":{"x":""}}"#, &sig, &key).is_err(),
            "a changed bundle fails"
        );
        let (other, _) = signed(data);
        assert!(verify(data, &sig, &other).is_err(), "another key fails");
        assert!(verify(data, "not a signature", &key).is_err());
        assert!(
            minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok(),
            "Ludrift's own key reads"
        );
    }

    #[test]
    fn a_downloaded_bundle_goes_in_and_its_updates_wait() {
        let (d, paths) = setup();
        let repo = d.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("valheim.toml"), VALHEIM).unwrap();
        let publish = |text: &str| {
            std::fs::write(repo.join("valheim.toml"), text).unwrap();
            let json = profile::make_bundle(&repo).unwrap();
            let (key, sig) = signed(json.as_bytes());
            std::fs::write(d.path().join("profiles.json"), &json).unwrap();
            std::fs::write(d.path().join("profiles.json.sig"), sig).unwrap();
            key
        };
        let url = format!("file://{}", d.path().join("profiles.json").display());
        let key = publish(VALHEIM);
        let got = update_from(&paths, &url, &key).unwrap();
        assert_eq!(got.installed.new, ["Valheim"]);
        assert_eq!(got.count, 1);
        let l = list(&paths).unwrap();
        assert!(l.updated.is_some());
        assert_eq!(l.profiles[0].from, "community");
        assert!(l.waiting.is_empty());

        // a newer version waits, and can be taken and undone
        let key = publish(&VALHEIM.replace("version = 3", "version = 4").replace(
            "[presets.steam-deck]",
            "[settings.big_maps]\nlabel = \"Big maps\"\nargs = [\"-bigmaps\"]\n\n[presets.steam-deck]",
        ));
        update_from(&paths, &url, &key).unwrap();
        let l = list(&paths).unwrap();
        assert_eq!(l.waiting.len(), 1);
        assert_eq!(l.waiting[0].from_version, Some(3));
        assert!(matches!(
            l.waiting[0].changes[0],
            profile::Change::NewSetting { .. }
        ));
        assert!(!can_undo(&paths, "valheim"));
        take(&paths, "valheim").unwrap();
        assert!(list(&paths).unwrap().waiting.is_empty());
        assert!(can_undo(&paths, "valheim"));
        undo(&paths, "valheim").unwrap();
        assert_eq!(list(&paths).unwrap().waiting.len(), 1, "it waits again");
        assert!(take(&paths, "nothing").is_err());

        // a bundle signed by someone else changes nothing
        let (other, _) = signed(b"x");
        assert!(update_from(&paths, &url, &other).is_err());
    }

    #[test]
    fn suggestions_hold_where_their_condition_does() {
        let p = Profile::parse(VALHEIM).unwrap();
        let deck = crate::facts::of_pc(&crate::facts::Pc {
            steam_deck: true,
            ..Default::default()
        });
        let desk = crate::facts::of_pc(&crate::facts::Pc::default());
        let keys = |f| {
            p.suggestions_for(f)
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&deck), ["frame_cap", "render_scale"]);
        assert_eq!(keys(&desk), ["frame_cap"]);
        assert!(p.describes("gog", "1207664643"));
        assert!(p.describes("steam", "892970"));
        assert!(!p.describes("epic", "892970"));
        // conditions name what Ludrift knows about the PC, nothing else
        let bad = VALHEIM.replace("when = \"steam_deck\"", "when = \"gamescope\"");
        assert!(
            Profile::parse(&bad)
                .unwrap_err()
                .contains("isn't something Ludrift knows")
        );
        let bad = VALHEIM.replace("frame_cap = 40", "wine_prefix = \"/home\"");
        assert!(
            Profile::parse(&bad)
                .unwrap_err()
                .contains("presets.steam-deck")
        );
    }

    #[test]
    fn a_profile_preset_can_be_picked_and_used() {
        let (_d, paths) = setup();
        std::fs::create_dir_all(paths.data.join("profiles")).unwrap();
        std::fs::write(paths.data.join("profiles/valheim.toml"), VALHEIM).unwrap();
        let which = crate::page::Which {
            steam_id: Some(892970),
            name: Some("Valheim".into()),
            ..Default::default()
        };
        let page = crate::page::view(&paths, &which).unwrap();
        assert_eq!(page.profile.as_deref(), Some("valheim"));
        assert_eq!(page.proton.as_deref(), Some("GE-Proton10-25"));
        assert!(
            page.presets
                .iter()
                .any(|p| p.id == "steam-deck" && p.profile)
        );
        pin(&paths, &which, Some("steam-deck")).unwrap();
        assert!(pin(&paths, &which, Some("nope")).is_err());
        let page = crate::page::view(&paths, &which).unwrap();
        assert_eq!(page.pinned.as_deref(), Some("steam-deck"));
        assert_eq!(page.preset.as_deref(), Some("steam-deck"));
        let frame_cap = page
            .settings
            .iter()
            .find(|s| s.def.key == "frame_cap")
            .unwrap();
        assert!(frame_cap.value.same(&Value::Int(40)), "the preset's value");
        pin(&paths, &which, None).unwrap();
        assert_eq!(crate::page::view(&paths, &which).unwrap().pinned, None);
    }

    #[test]
    fn a_games_settings_become_a_profile_to_share() {
        let (_d, paths) = setup();
        // a store game without a profile: a new one, its values as suggestions
        let which = crate::page::Which {
            store: Some("epic".into()),
            store_id: Some("Fennec".into()),
            name: Some("Rocket Match".into()),
            ..Default::default()
        };
        assert!(game_of(&paths, &which).is_err(), "nothing set yet");
        crate::page::set(
            &paths,
            &which,
            &[
                ("frame_cap".to_string(), Some(serde_json::json!(144))),
                (
                    "game_args".to_string(),
                    Some(serde_json::json!("-log /home/me/log.txt")),
                ),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
        let game = game_of(&paths, &which).unwrap();
        let d = draft(&paths, &game).unwrap();
        assert!(d.new);
        assert_eq!(d.file, "profiles/rocket-match.toml");
        let p = Profile::parse(&d.text).unwrap();
        assert_eq!(p.epic, ["Fennec"]);
        assert_eq!(p.version, 1);
        assert!(p.suggest["frame_cap"].value.same(&Value::Int(144)));
        assert!(
            !d.text.contains("/home/me"),
            "nothing of this PC's goes out"
        );
        assert!(
            d.text
                .contains("[suggest]\nframe_cap = { value = 144, why = \"\" }"),
            "{}",
            d.text
        );
        assert!(d.submit.starts_with(
            "https://github.com/elpideus/ludrift-profiles/new/main/profiles?filename=rocket-match.toml&value=%23"
        ));
        // once the community has it, a change goes as an issue, one version up
        std::fs::create_dir_all(paths.data.join("profiles")).unwrap();
        std::fs::write(paths.data.join("profiles/rocket-match.toml"), &d.text).unwrap();
        let d = draft(&paths, &game).unwrap();
        assert!(!d.new);
        assert_eq!(Profile::parse(&d.text).unwrap().version, 2);
        assert!(
            d.submit
                .contains("/issues/new?title=Rocket%20Match%3A%20profile%20changes&body=")
        );
    }
}

#[cfg(test)]
mod tidy_tests {
    #[test]
    fn a_tidied_profile_reads_the_same() {
        let p = crate::profile::Profile::parse(
            r#"
schema = 1
id = "x"
version = 1
name = "X"

[suggest]
frame_cap = { value = 60, why = "w", when = "steam_deck" }

[options]
dlss_preset = [{ value = "L", label = "L" }]

[settings.big]
label = "Big"
env = { DXVK_HUD = "fps" }

[presets.deck]
name = "Deck"
values = { frame_cap = 40 }
"#,
        )
        .unwrap();
        let text = super::tidy(&toml::to_string(&p).unwrap());
        for line in [
            "frame_cap = { value = 60, why = \"w\", when = \"steam_deck\" }",
            "dlss_preset = [{ value = \"L\", label = \"L\" }]",
            "env = { DXVK_HUD = \"fps\" }",
            "values = { frame_cap = 40 }",
        ] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        let again = crate::profile::Profile::parse(&text).unwrap();
        assert_eq!(
            toml::to_string(&again).unwrap(),
            toml::to_string(&p).unwrap()
        );
    }
}
