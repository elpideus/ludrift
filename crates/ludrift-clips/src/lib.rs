//! Clips: screenshots and recordings, grouped per game (SPEC §13). Version 1 is a viewer; recording
//! and instant replay come later.
//!
//! Where clips come from:
//! - **Ludrift's Clips folder**, `<main folder>/Clips/<Game>/`: recordings will go there, and anything
//!   put in it shows up. Each subfolder is one game.
//! - **Ludrift's own Steam**: the screenshots taken there (F12), in
//!   `userdata/<user>/760/remote/<app id>/screenshots`, with Steam's small copies in `thumbnails/`.
//!
//! Nothing here changes a clip. Video thumbnails (made with ffmpeg, when it's installed) go to
//! `~/.cache/ludrift/clips`.

use ludrift_core::{ActionError, Module, ModuleInfo, Registrar, Safety, action};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What a clip is.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Screenshot,
    Video,
}

/// One screenshot or recording.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Clip {
    pub path: PathBuf,
    pub kind: Kind,
    /// When it was taken (Unix seconds: the file's time).
    pub taken: i64,
    pub size_bytes: u64,
    /// A small copy for lists, when there is one.
    pub thumbnail: Option<PathBuf>,
}

/// One game's clips.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Group {
    pub game: String,
    /// The game in Ludrift's library (`#12`), when it's there.
    pub library_id: Option<i64>,
    /// The folders its clips are in.
    pub folders: Vec<PathBuf>,
    /// Newest first.
    pub clips: Vec<Clip>,
}

const IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];
const VIDEOS: [&str; 7] = ["mp4", "mkv", "webm", "mov", "avi", "m4v", "flv"];

/// A screenshot or a recording, by its extension.
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if IMAGES.contains(&ext.as_str()) {
        Some(Kind::Screenshot)
    } else if VIDEOS.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

/// The clips right in `dir` (not in its subfolders), newest first. `thumbs`: a folder of small
/// copies with the same names (Steam's `thumbnails`).
pub fn clips_in(dir: &Path, thumbs: Option<&Path>) -> Vec<Clip> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut clips: Vec<Clip> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let kind = kind_of(&path)?;
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            let taken = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let thumbnail = thumbs
                .map(|t| t.join(e.file_name()))
                .filter(|t| t.is_file());
            Some(Clip {
                path,
                kind,
                taken,
                size_bytes: meta.len(),
                thumbnail,
            })
        })
        .collect();
    clips.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.path.cmp(&b.path)));
    clips
}

/// Ludrift's Clips folder: (game, folder, clips) per subfolder with clips. Files right in the folder
/// go under "Other".
pub fn ludrift_groups(clips_dir: &Path) -> Vec<(String, PathBuf, Vec<Clip>)> {
    let mut groups = Vec::new();
    let loose = clips_in(clips_dir, None);
    if !loose.is_empty() {
        groups.push(("Other".to_string(), clips_dir.to_path_buf(), loose));
    }
    let Ok(entries) = std::fs::read_dir(clips_dir) else {
        return groups;
    };
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let clips = clips_in(&dir, None);
        if clips.is_empty() {
            continue;
        }
        // folder names may use _ for spaces, like Prefixes/
        let name = e.file_name().to_string_lossy().replace('_', " ");
        groups.push((name.trim().to_string(), dir, clips));
    }
    groups
}

/// Steam's screenshots: (app id, folder, clips) for every app with screenshots, every account.
pub fn steam_groups(steam_root: &Path) -> Vec<(String, PathBuf, Vec<Clip>)> {
    let mut groups = Vec::new();
    let Ok(users) = std::fs::read_dir(steam_root.join("userdata")) else {
        return groups;
    };
    for user in users.flatten() {
        let Ok(apps) = std::fs::read_dir(user.path().join("760").join("remote")) else {
            continue;
        };
        for app in apps.flatten() {
            let dir = app.path().join("screenshots");
            let clips = clips_in(&dir, Some(&dir.join("thumbnails")));
            if !clips.is_empty() {
                let id = app.file_name().to_string_lossy().into_owned();
                groups.push((id, dir, clips));
            }
        }
    }
    groups
}

/// A Steam game's name from its manifest in Steam's own library (installed games only).
fn manifest_name(steam_root: &Path, app: &str) -> Option<String> {
    let text = std::fs::read_to_string(steam_root.join(format!("steamapps/appmanifest_{app}.acf")))
        .ok()?;
    text.lines().find_map(|line| {
        let mut parts = line.trim().splitn(2, char::is_whitespace);
        (parts.next()? == "\"name\"")
            .then(|| parts.next())
            .flatten()
            .map(|v| v.trim().trim_matches('"').to_string())
            .filter(|v| !v.is_empty())
    })
}

/// A name for matching: lower case, letters and digits only.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Joins the groups of the same game (the same library game, or the same name), newest first.
pub fn merge(groups: Vec<Group>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for g in groups {
        let same = out.iter_mut().find(|o| match (o.library_id, g.library_id) {
            (Some(a), Some(b)) => a == b,
            _ => key(&o.game) == key(&g.game),
        });
        match same {
            Some(o) => {
                o.folders.extend(g.folders);
                o.clips.extend(g.clips);
                o.clips
                    .sort_by(|a, b| b.taken.cmp(&a.taken).then(a.path.cmp(&b.path)));
                o.library_id = o.library_id.or(g.library_id);
            }
            None => out.push(g),
        }
    }
    let newest = |g: &Group| g.clips.first().map_or(0, |c| c.taken);
    out.sort_by(|a, b| newest(b).cmp(&newest(a)).then(a.game.cmp(&b.game)));
    out
}

/// Ludrift's Clips folder.
pub fn clips_dir() -> PathBuf {
    ludrift_core::prefs::Prefs::load().folder().join("Clips")
}

/// Where Ludrift's own Steam keeps its data.
fn steam_root() -> PathBuf {
    ludrift_core::prefs::Prefs::load()
        .steam_home()
        .join(".local/share/Steam")
}

/// A video's thumbnail: one frame, made with ffmpeg once and kept in `cache_dir`.
pub fn thumbnail(video: &Path, cache_dir: &Path) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    if !video.is_absolute() || kind_of(video) != Some(Kind::Video) {
        return Err(format!("“{}” isn't a video.", video.display()));
    }
    let meta = std::fs::metadata(video).map_err(|e| format!("{}: {e}.", video.display()))?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    video.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    let out = cache_dir.join(format!("{:016x}.jpg", h.finish()));
    if out.is_file() {
        return Ok(out);
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("{}: {e}.", cache_dir.display()))?;
    // a second in, else the first frame (very short clips)
    for at in ["1", "0"] {
        let ran = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-loglevel", "error", "-y", "-ss", at, "-i"])
            .arg(video)
            .args(["-frames:v", "1", "-vf", "scale=480:-2"])
            .arg(&out)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match ran {
            Err(_) => return Err("Video thumbnails need ffmpeg. It isn't installed.".into()),
            Ok(s) if s.success() && out.is_file() => return Ok(out),
            Ok(_) => {}
        }
    }
    Err(format!("ffmpeg couldn't read “{}”.", video.display()))
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListInput {
    /// Only this game's clips: `#12`, its name, or a store id (`steam:46500`).
    #[serde(default)]
    game: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ThumbnailInput {
    /// The video's full path, as `clips list` gives it.
    path: PathBuf,
}

/// A game in the library, by any reference: (id, name).
fn library_game(cx: &ludrift_core::Context, reference: &str) -> Option<(i64, String)> {
    let info: Value = cx.call("game.info", json!({ "game": reference })).ok()?;
    Some((info["id"].as_i64()?, info["name"].as_str()?.to_string()))
}

pub struct ClipsModule;

impl Module for ClipsModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "clips",
            name: "Clips",
            summary: "Screenshots and recordings, grouped per game.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "clips.list",
            "Lists screenshots and recordings per game, newest first: Ludrift's Clips folder and the screenshots taken in Ludrift's Steam.",
            Safety::Reads,
            |cx, i: ListInput| {
                let mut groups = Vec::new();
                for (name, folder, clips) in ludrift_groups(&clips_dir()) {
                    // the library's name when the folder names a library game exactly
                    let found = library_game(cx, &name).filter(|(_, n)| key(n) == key(&name));
                    groups.push(Group {
                        game: found.as_ref().map_or(name, |(_, n)| n.clone()),
                        library_id: found.map(|(id, _)| id),
                        folders: vec![folder],
                        clips,
                    });
                }
                let steam = steam_root();
                for (app, folder, clips) in steam_groups(&steam) {
                    let found = library_game(cx, &format!("steam:{app}"));
                    groups.push(Group {
                        game: found.as_ref().map_or_else(
                            || {
                                manifest_name(&steam, &app)
                                    .unwrap_or_else(|| format!("Steam app {app}"))
                            },
                            |(_, n)| n.clone(),
                        ),
                        library_id: found.map(|(id, _)| id),
                        folders: vec![folder],
                        clips,
                    });
                }
                let mut groups = merge(groups);
                if let Some(wanted) = &i.game {
                    let game = library_game(cx, wanted);
                    groups.retain(|g| match &game {
                        Some((id, name)) => g.library_id == Some(*id) || key(&g.game) == key(name),
                        None => key(&g.game) == key(wanted),
                    });
                }
                Ok(groups)
            },
        ));
        r.action(action(
            "clips.folder",
            "Gives Ludrift's Clips folder (one folder per game), making it when it's missing.",
            Safety::Changes,
            |_, _: ludrift_core::NoInput| {
                let dir = clips_dir();
                std::fs::create_dir_all(&dir)
                    .map_err(|e| ActionError::failed(format!("{}: {e}", dir.display())))?;
                Ok(dir)
            },
        ));
        r.action(action(
            "clips.thumbnail",
            "Makes a small picture of a recording (needs ffmpeg) and gives its path.",
            Safety::Reads,
            |_, i: ThumbnailInput| {
                thumbnail(&i.path, &ludrift_core::dirs::cache().join("clips"))
                    .map_err(ActionError::failed)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, create_dir_all, write};
    use std::time::{Duration, SystemTime};

    fn file_at(path: &Path, secs_ago: u64) {
        create_dir_all(path.parent().unwrap()).unwrap();
        write(path, b"x").unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(secs_ago))
            .unwrap();
    }

    #[test]
    fn clips_are_screenshots_and_videos_newest_first() {
        let d = tempfile::tempdir().unwrap();
        file_at(&d.path().join("old.png"), 300);
        file_at(&d.path().join("new.MP4"), 10);
        file_at(&d.path().join("notes.txt"), 5);
        let clips = clips_in(d.path(), None);
        let names: Vec<_> = clips
            .iter()
            .map(|c| (c.path.file_name().unwrap().to_str().unwrap(), c.kind))
            .collect();
        assert_eq!(
            names,
            [("new.MP4", Kind::Video), ("old.png", Kind::Screenshot)]
        );
    }

    #[test]
    fn ludrift_folders_are_games_and_loose_files_other() {
        let d = tempfile::tempdir().unwrap();
        file_at(&d.path().join("Hollow_Knight/a.png"), 10);
        file_at(&d.path().join("loose.jpg"), 10);
        create_dir_all(d.path().join("Empty")).unwrap();
        let mut names: Vec<_> = ludrift_groups(d.path())
            .into_iter()
            .map(|(n, _, c)| (n, c.len()))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [("Hollow Knight".to_string(), 1), ("Other".to_string(), 1)]
        );
    }

    #[test]
    fn steam_screenshots_come_with_their_thumbnails() {
        let d = tempfile::tempdir().unwrap();
        let shots = d.path().join("userdata/123/760/remote/46500/screenshots");
        file_at(&shots.join("20261212120000_1.jpg"), 10);
        file_at(&shots.join("thumbnails/20261212120000_1.jpg"), 10);
        file_at(&shots.join("20261212130000_1.jpg"), 5);
        let groups = steam_groups(d.path());
        assert_eq!(groups.len(), 1);
        let (app, _, clips) = &groups[0];
        assert_eq!(app, "46500");
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].thumbnail, None);
        assert_eq!(
            clips[1].thumbnail.as_deref(),
            Some(shots.join("thumbnails/20261212120000_1.jpg").as_path())
        );
    }

    fn group(game: &str, id: Option<i64>, taken: &[i64]) -> Group {
        Group {
            game: game.into(),
            library_id: id,
            folders: vec![PathBuf::from(format!("/clips/{game}"))],
            clips: taken
                .iter()
                .map(|t| Clip {
                    path: PathBuf::from(format!("/clips/{game}/{t}.png")),
                    kind: Kind::Screenshot,
                    taken: *t,
                    size_bytes: 1,
                    thumbnail: None,
                })
                .collect(),
        }
    }

    #[test]
    fn groups_of_one_game_join_and_the_newest_comes_first() {
        let merged = merge(vec![
            group("Syberia", Some(1), &[100]),
            group("Warframe", None, &[500]),
            group("syberia", None, &[900]),
            group("Hades", Some(3), &[50]),
        ]);
        let order: Vec<_> = merged
            .iter()
            .map(|g| (g.game.as_str(), g.clips.len()))
            .collect();
        assert_eq!(order, [("Syberia", 2), ("Warframe", 1), ("Hades", 1)]);
        assert_eq!(merged[0].clips[0].taken, 900);
        assert_eq!(merged[0].folders.len(), 2);
    }

    #[test]
    fn steam_names_come_from_manifests() {
        let d = tempfile::tempdir().unwrap();
        create_dir_all(d.path().join("steamapps")).unwrap();
        write(
            d.path().join("steamapps/appmanifest_620.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\"\n}\n",
        )
        .unwrap();
        assert_eq!(manifest_name(d.path(), "620").as_deref(), Some("Portal 2"));
        assert_eq!(manifest_name(d.path(), "1"), None);
    }

    #[test]
    fn only_videos_get_thumbnails() {
        let d = tempfile::tempdir().unwrap();
        file_at(&d.path().join("shot.png"), 1);
        assert!(thumbnail(&d.path().join("shot.png"), d.path()).is_err());
        assert!(thumbnail(Path::new("relative.mp4"), d.path()).is_err());
    }
}
