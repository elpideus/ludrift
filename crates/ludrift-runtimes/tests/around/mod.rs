//! What the tests of builds that come and go stand on: folders of their own, games, and a download
//! engine that hands out archives made here. Nothing asks the network.

use ludrift_core::{ActionError, Module, ModuleInfo, Registrar, Safety, action};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// What games name (None: their settings can't be read), the archives there are to download, and the
/// ones that were.
#[derive(Clone, Default)]
pub struct Around {
    pub named: Arc<Mutex<Option<Value>>>,
    pub archives: PathBuf,
    pub fetched: Arc<Mutex<Vec<String>>>,
}

impl Module for Around {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "around",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        let named = self.named.clone();
        r.action(action(
            "settings.builds",
            "",
            Safety::Reads,
            move |_, _: Value| {
                let named = named.lock().unwrap().clone();
                named.ok_or_else(|| ActionError::failed("a settings file can't be read"))
            },
        ));
        r.action(action("game.builds", "", Safety::Reads, |_, _: Value| {
            Ok(json!({}))
        }));
        let (archives, fetched) = (self.archives.clone(), self.fetched.clone());
        r.action(action(
            "downloads.fetch",
            "",
            Safety::Reads,
            move |_, i: Value| {
                let file = i["url"].as_str().unwrap().rsplit('/').next().unwrap();
                let to = Path::new(i["folder"].as_str().unwrap()).join(file);
                std::fs::copy(archives.join(file), &to).unwrap();
                fetched.lock().unwrap().push(file.to_string());
                Ok(json!({ "path": to }))
            },
        ));
    }
}

/// Ludrift's folders, all in this one: the process's, so there's one test in a file.
pub fn folders(at: &Path) {
    for what in [
        "CONFIG",
        "DATA",
        "CACHE",
        "STATE",
        "RUNTIME",
        "SYSTEM_TOOLS",
    ] {
        // SAFETY: the only test of its process, before it starts anything
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), at.join(what)) };
    }
    // SAFETY: as above
    unsafe { std::env::set_var("LUDRIFT_FOLDER", at.join("Games")) };
}

/// A build the user put there.
pub fn own_build(runtimes: &Path, name: &str) -> PathBuf {
    let path = runtimes.join(name);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("proton"), "#!/usr/bin/env python3\n").unwrap();
    path
}

/// A build Ludrift brought some days ago.
pub fn build(runtimes: &Path, source: &str, name: &str) {
    let path = own_build(runtimes, name);
    let note = path.join(".ludrift-source");
    std::fs::write(&note, format!("{source}\n{name}\n")).unwrap();
    let then = SystemTime::now() - Duration::from_secs(9 * 24 * 3600);
    let f = std::fs::File::options().write(true).open(note).unwrap();
    f.set_modified(then).unwrap();
}

/// An archive with a build to download, and the source's answer that lists it as its newest.
pub fn release(at: &Path, source: &str, name: &str, ending: &str) {
    own_build(&at.join("src"), name);
    let size = pack(at, name, ending);
    answer(at, source, name, ending, size);
}

/// Packs a folder of `src` into an archive to download. Gives its size.
pub fn pack(at: &Path, name: &str, ending: &str) -> u64 {
    let file = format!("{name}{ending}");
    let archive = at.join("archives").join(&file);
    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    let made = std::process::Command::new("tar")
        .arg("-caf")
        .arg(&archive)
        .arg("-C")
        .arg(at.join("src"))
        .arg(name)
        .status()
        .unwrap();
    assert!(made.success());
    archive.metadata().unwrap().len()
}

/// The source's answer, kept as if fetched a moment ago: one release.
pub fn answer(at: &Path, source: &str, name: &str, ending: &str, size: u64) {
    let file = format!("{name}{ending}");
    let answer = json!([{
        "tag_name": name,
        "published_at": "2026-12-24T10:00:00Z",
        "assets": [{
            "name": file,
            "size": size,
            "browser_download_url": format!("https://example.invalid/{file}"),
        }],
    }]);
    let cache = at.join("CACHE/runtimes");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join(format!("{source}.30.json")), answer.to_string()).unwrap();
}
