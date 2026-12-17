//! Ludrift's own updates.
//!
//! Every release on GitHub carries its packages and `latest.json`, a manifest signed with
//! Ludrift's release key ([`release`]). A Ludrift installed by `install.sh` updates itself from
//! them: it checks the newest manifest, downloads the package for its platform, checks its size and
//! SHA-256 against the signed manifest, unpacks it beside the running version and turns `current`
//! to it ([`install`]). The new version starts the next time Ludrift does; the window restarts into
//! it by itself when nothing is going on. A Ludrift built from source updates with its source.
//!
//! `Prefs::updates` says how: automatic (the default), told only, or off. The window checks soon
//! after it starts and then every few hours; `ludrift update check` and `ludrift update install`
//! do it from a terminal.
//!
//! `LUDRIFT_UPDATE_URL` points the checks at another manifest (`https://` or `file://`): for trying
//! out an update. Its signature is still checked against the release key; only a debug build takes
//! another key, from `LUDRIFT_UPDATE_PUBKEY`.

pub mod install;
pub mod release;

use install::Layout;
use ludrift_core::prefs::{Prefs, Updates};
use ludrift_core::{
    ActionError, Context, Event, Module, ModuleInfo, NoInput, Registrar, Safety, action,
};
use release::Manifest;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// This Ludrift's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The most a manifest or its signature may weigh.
const SMALL: u64 = 1 << 20;

/// The newest release, as the last check found it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Latest {
    pub version: String,
    pub date: String,
    pub notes: String,
}

/// What the last check found: `<state>/update.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    /// When (Unix time).
    checked: Option<u64>,
    latest: Option<Latest>,
    /// Why it couldn't check.
    error: Option<String>,
}

fn seen_path() -> PathBuf {
    ludrift_core::dirs::state().join("update.json")
}

impl Seen {
    fn load() -> Seen {
        std::fs::read(seen_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let path = seen_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let tmp = path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_vec_pretty(self)
            && std::fs::write(&tmp, text).is_ok()
        {
            std::fs::rename(&tmp, &path).ok();
        }
    }
}

/// Where this Ludrift stands.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    /// This program's version.
    pub version: String,
    pub mode: Updates,
    /// An installed release, that updates itself.
    pub installed: bool,
    /// When it isn't: why.
    pub why_not: Option<String>,
    /// The newest release the last check found.
    pub latest: Option<Latest>,
    /// That one is newer than this program.
    pub newer: bool,
    /// A newer version installed, that starts the next time Ludrift does.
    pub ready: Option<String>,
    /// The window program to start for it.
    pub restart: Option<PathBuf>,
    /// When the last check was (Unix time).
    pub checked: Option<u64>,
    /// Why the last check couldn't be done.
    pub error: Option<String>,
}

/// Where this program runs from, and what that means for updates.
struct Here {
    layout: Layout,
    program: Option<PathBuf>,
}

impl Here {
    fn now() -> Here {
        Here {
            layout: Layout::new(ludrift_core::dirs::app()),
            program: std::env::current_exe().ok(),
        }
    }

    /// The version installed here that this program is (None: it isn't one).
    fn running(&self) -> Option<String> {
        self.program
            .as_deref()
            .and_then(|p| self.layout.version_of(p))
    }

    fn why_not(&self) -> Option<String> {
        if self.running().is_some() {
            return None;
        }
        let dir = self
            .program
            .as_deref()
            .and_then(Path::parent)
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        Some(if dir.contains("/target/") {
            "Built from source: it updates with its source.".into()
        } else {
            format!(
                "Runs from {dir}, not from an install: install it with install.sh to get updates."
            )
        })
    }

    fn status(&self, seen: &Seen, mode: Updates) -> Status {
        let installed = self.running().is_some();
        let ready = installed
            .then(|| self.layout.current_version())
            .flatten()
            .filter(|v| release::newer(v, VERSION));
        Status {
            version: VERSION.into(),
            mode,
            installed,
            why_not: self.why_not(),
            newer: seen
                .latest
                .as_ref()
                .is_some_and(|l| release::newer(&l.version, VERSION)),
            latest: seen.latest.clone(),
            restart: ready
                .as_ref()
                .map(|_| self.layout.current().join("bin/ludrift-gui")),
            ready,
            checked: seen.checked,
            error: seen.error.clone(),
        }
    }
}

/// The address of the newest release's manifest.
fn manifest_url() -> String {
    std::env::var("LUDRIFT_UPDATE_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| release::MANIFEST_URL.into())
}

/// The key releases are checked with. Only a debug build takes another, from LUDRIFT_UPDATE_PUBKEY.
fn public_key() -> String {
    if cfg!(debug_assertions)
        && let Ok(k) = std::env::var("LUDRIFT_UPDATE_PUBKEY")
    {
        return k;
    }
    release::PUBLIC_KEY.into()
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(format!("Ludrift/{VERSION} (Linux game launcher)"))
        .build()
        .new_agent()
}

/// Why a small file couldn't be fetched.
enum Fetch {
    /// It isn't there (HTTP 404, or no such local file).
    Missing,
    Failed(String),
}

/// A small file: over https, or a local one (`file://`).
fn fetch(url: &str) -> Result<Vec<u8>, Fetch> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Fetch::Missing,
            _ => Fetch::Failed(format!("{path}: {e}")),
        });
    }
    if !url.starts_with("https://") {
        return Err(Fetch::Failed(format!("not an https address: {url}")));
    }
    agent(Duration::from_secs(30))
        .get(url)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => Fetch::Missing,
            e => Fetch::Failed(format!("GitHub can't be reached ({e})")),
        })?
        .body_mut()
        .with_config()
        .limit(SMALL)
        .read_to_vec()
        .map_err(|e| Fetch::Failed(format!("{url}: {e}")))
}

/// The newest release's manifest, signature checked.
fn newest() -> Result<Manifest, String> {
    let url = manifest_url();
    let data = fetch(&url).map_err(|e| match e {
        Fetch::Missing => "There's no release to update from yet.".to_string(),
        Fetch::Failed(e) => e,
    })?;
    // published, not yet signed: a moment after a release, until its key signs it
    let sig = fetch(&format!("{url}.sig")).map_err(|e| match e {
        Fetch::Missing => "The newest release isn't signed yet.".to_string(),
        Fetch::Failed(e) => e,
    })?;
    release::parse(&data, &String::from_utf8_lossy(&sig), &public_key())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Checks for a newer release, and remembers what it found (or why it couldn't).
fn check() -> Result<(Seen, Option<Manifest>), String> {
    let mut seen = Seen::load();
    seen.checked = Some(now());
    match newest() {
        Ok(m) => {
            seen.latest = Some(Latest {
                version: m.version.clone(),
                date: m.date.clone(),
                notes: m.notes.clone(),
            });
            seen.error = None;
            seen.save();
            Ok((seen, Some(m)))
        }
        Err(e) => {
            seen.error = Some(e.clone());
            seen.save();
            Err(e)
        }
    }
}

/// Downloads a package to `to`, telling the progress; its size and SHA-256 must be the manifest's.
fn download(
    url: &str,
    to: &Path,
    size: u64,
    sha256: &str,
    at: &dyn Fn(u64, u64),
) -> Result<(), String> {
    use sha2::Digest as _;
    let mut reader: Box<dyn std::io::Read> = if let Some(path) = url.strip_prefix("file://") {
        Box::new(std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?)
    } else if url.starts_with("https://") {
        let answer = agent(Duration::from_secs(30 * 60))
            .get(url)
            .call()
            .map_err(|e| format!("the download can't start ({e})"))?;
        Box::new(answer.into_body().into_reader())
    } else {
        return Err(format!("not an https address: {url}"));
    };
    let part = to.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut sum = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let (mut done, mut told) = (0u64, 0u64);
    at(0, size);
    let result = loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => n,
            Err(e) => break Err(format!("the download broke: {e}")),
        };
        done += n as u64;
        if done > size {
            break Err("the download is bigger than the release says".into());
        }
        sum.update(&buf[..n]);
        if let Err(e) = out.write_all(&buf[..n]) {
            break Err(format!("{}: {e}", part.display()));
        }
        if done - told > size / 50 {
            told = done;
            at(done, size);
        }
    };
    let hex: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let result = result.and_then(|()| {
        if done != size {
            Err(format!("got {done} bytes of {size}"))
        } else if !hex.eq_ignore_ascii_case(sha256.trim()) {
            Err("the download isn't the release (its SHA-256 differs)".into())
        } else {
            Ok(())
        }
    });
    match result {
        Ok(()) => std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())),
        Err(e) => {
            std::fs::remove_file(&part).ok();
            Err(e)
        }
    }
}

/// Installs the newest release when it's newer than this program: downloaded, checked, unpacked
/// beside this one, and made the one that starts.
fn install(cx: &Context, here: &Here) -> Result<(), String> {
    let running = here
        .running()
        .ok_or_else(|| here.why_not().unwrap_or_default())?;
    let _lock = here.layout.lock()?;
    let (_, manifest) = check()?;
    let Some(m) = manifest.filter(|m| release::newer(&m.version, VERSION)) else {
        return Ok(());
    };
    if here.layout.current_version().as_deref() == Some(m.version.as_str()) {
        return Ok(());
    }
    let package = m.packages.get(&release::platform()).ok_or_else(|| {
        format!(
            "Ludrift {} has no package for {}.",
            m.version,
            release::platform()
        )
    })?;
    let name = format!("Ludrift {}", m.version);
    let at = |done: u64, total: u64| {
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": "download", "done": done, "total": total }),
        ));
    };
    let cache = ludrift_core::dirs::cache().join("update");
    std::fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let file = cache.join(format!(
        "ludrift-{}-{}.tar.gz",
        m.version,
        release::platform()
    ));
    let result = download(&package.url, &file, package.size, &package.sha256, &at)
        .and_then(|()| here.layout.unpack(&file, &m.version, &running))
        .and_then(|_| here.layout.switch(&m.version));
    std::fs::remove_file(&file).ok();
    cx.emit(Event::new(
        "downloads.progress",
        serde_json::json!({ "name": name, "what": "download", "done": 1, "total": 1, "ok": result.is_ok() }),
    ));
    result?;
    // this one, the new one; the others go
    here.layout.prune(&[running.as_str(), m.version.as_str()]);
    cx.emit(Event::new(
        "update.ready",
        serde_json::json!({ "version": m.version }),
    ));
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ModeInput {
    /// automatic: downloaded and installed by themselves, each starts with Ludrift; notify: Ludrift
    /// tells when there's one; off: it never looks.
    mode: Updates,
}

fn failed(e: String) -> ActionError {
    ActionError::Failed(e)
}

/// Ludrift's own updates.
pub struct UpdateModule;

impl Module for UpdateModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "update",
            name: "Updates",
            summary: "Ludrift's own updates: the signed releases on GitHub, installed beside the running version.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "update.status",
            "Shows this Ludrift's version, how it updates, and the newest release the last check found.",
            Safety::Reads,
            |_, _: NoInput| Ok(Here::now().status(&Seen::load(), Prefs::load().updates)),
        ));
        r.action(action(
            "update.check",
            "Looks for a newer Ludrift on GitHub (its signed release).",
            Safety::Reads,
            |_, _: NoInput| {
                check().map_err(failed)?;
                Ok(Here::now().status(&Seen::load(), Prefs::load().updates))
            },
        ));
        r.action(action(
            "update.install",
            "Downloads and installs the newest Ludrift beside this one; it starts the next time Ludrift does.",
            Safety::Changes,
            |cx, _: NoInput| {
                let here = Here::now();
                install(cx, &here).map_err(failed)?;
                Ok(here.status(&Seen::load(), Prefs::load().updates))
            },
        ));
        r.action(action(
            "update.mode",
            "Sets how Ludrift updates itself: automatic, notify or off.",
            Safety::Changes,
            |_, input: ModeInput| {
                let mut prefs = Prefs::load();
                prefs.updates = input.mode;
                prefs
                    .save()
                    .map_err(|e| failed(format!("preferences not saved: {e}")))?;
                Ok(Here::now().status(&Seen::load(), prefs.updates))
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(bytes: &[u8]) -> String {
        use sha2::Digest as _;
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn a_download_must_be_the_release() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("p.tar.gz");
        std::fs::write(&src, b"package bytes").unwrap();
        let url = format!("file://{}", src.display());
        let to = tmp.path().join("got.tar.gz");
        let seen = std::sync::Mutex::new(Vec::new());
        let at = |d, t| seen.lock().unwrap().push((d, t));
        download(&url, &to, 13, &sha(b"package bytes"), &at).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"package bytes");
        assert_eq!(seen.lock().unwrap().first(), Some(&(0, 13)));
        // another sum, or another size: nothing kept
        std::fs::remove_file(&to).unwrap();
        assert!(download(&url, &to, 13, &sha(b"other"), &at).is_err());
        assert!(download(&url, &to, 12, &sha(b"package bytes"), &at).is_err());
        assert!(download(&url, &to, 14, &sha(b"package bytes"), &at).is_err());
        assert!(!to.exists() && !to.with_extension("part").exists());
        assert!(download("http://example.org/p", &to, 1, "", &at).is_err());
    }

    #[test]
    fn status_tells_what_is_ready() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout::new(tmp.path().join("app"));
        let p = install::tests::package(tmp.path(), VERSION, VERSION);
        layout.unpack(&p, VERSION, "").unwrap();
        layout.switch(VERSION).unwrap();
        // as the running program sees itself: its own version's folder
        let program = layout.versions().join(VERSION).join("bin/ludrift-gui");
        let here = Here {
            layout: layout.clone(),
            program: Some(program),
        };
        let seen = Seen {
            checked: Some(1),
            latest: Some(Latest {
                version: "99.0.0".into(),
                date: String::new(),
                notes: String::new(),
            }),
            error: None,
        };
        let s = here.status(&seen, Updates::Automatic);
        assert!(s.installed && s.newer && s.why_not.is_none());
        assert_eq!(s.ready, None);
        // the new one installed: it waits for a restart
        let p = install::tests::package(tmp.path(), "99.0.0", "99.0.0");
        layout.unpack(&p, "99.0.0", VERSION).unwrap();
        layout.switch("99.0.0").unwrap();
        let s = here.status(&seen, Updates::Automatic);
        assert_eq!(s.ready.as_deref(), Some("99.0.0"));
        assert_eq!(s.restart, Some(layout.current().join("bin/ludrift-gui")));

        // built from source: no updates of its own
        let source = Here {
            layout,
            program: Some(PathBuf::from("/src/ludrift/target/debug/ludrift-gui")),
        };
        let s = source.status(&Seen::default(), Updates::Automatic);
        assert!(!s.installed && !s.newer && s.ready.is_none());
        assert!(s.why_not.unwrap().starts_with("Built from source"));
    }
}
