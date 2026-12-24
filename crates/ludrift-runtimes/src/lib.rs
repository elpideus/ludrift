//! Proton and Wine builds, "runtimes" (SPEC.md section 10): the ones Ludrift can use (its own
//! Runtimes folder, its own Steam's compatibility tools and Valve's Proton there, the system's
//! packages), the ones to download (GE-Proton, Proton-CachyOS, Proton-EM, Wine builds), and installing
//! and removing Ludrift's own.
//!
//! Ludrift's builds go in `<main folder>/Runtimes` (`~/Games/Ludrift/Runtimes` by default). A Proton
//! build is also linked into Ludrift's own Steam's `compatibilitytools.d`, so its games can use it.
//!
//! [`base`] prepares the Windows folder new games start from; [`share`] stores what's the same in
//! several games' folders once.

use ludrift_core::prefs::Prefs;
use ludrift_core::{
    ActionError, Context, Event, Module, ModuleInfo, NoInput, Registrar, Safety, action,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub mod base;
pub mod share;
pub mod tools;
pub mod umu;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Proton,
    Wine,
}

/// A build on this PC.
#[derive(Clone, Debug, Serialize)]
pub struct Runtime {
    pub name: String,
    pub kind: Kind,
    /// Where it comes from: ludrift, steam (Ludrift's Steam's compatibility tools), steam-system
    /// (a system package), valve (Proton in Ludrift's Steam), system.
    pub source: &'static str,
    pub path: PathBuf,
    pub version: Option<String>,
    /// Ludrift installed it, so it can remove it.
    pub removable: bool,
    /// The source a build of Ludrift's came from (`runtimes sources`): updates come from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<&'static str>,
    /// The release it is, by its source's name for it, when its folder is called otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

impl Runtime {
    /// Whether `name` is this build: its listed name, its folder's, or its release's.
    fn is(&self, name: &str) -> bool {
        self.name == name || folder_of(&self.path) == name || self.release.as_deref() == Some(name)
    }
}

/// Ludrift's own Runtimes folder.
pub fn runtimes_dir() -> PathBuf {
    Prefs::load().folder().join("Runtimes")
}

/// The value of `"key" "value"` in a VDF-style file.
fn vdf_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix(&format!("\"{key}\""))?.trim();
        Some(rest.trim_matches('"').to_string()).filter(|v| !v.is_empty())
    })
}

/// What a folder holds: a Proton build (a `proton` script) or a Wine build (`bin/wine`).
fn kind_of(dir: &Path) -> Option<Kind> {
    if dir.join("proton").is_file() {
        Some(Kind::Proton)
    } else if dir.join("bin/wine").exists() || dir.join("bin/wine64").exists() {
        Some(Kind::Wine)
    } else {
        None
    }
}

/// The builds directly inside a folder.
fn scan(dir: &Path, source: &'static str, removable: bool) -> Vec<Runtime> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Runtime> = entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|path| {
            let kind = kind_of(&path)?;
            let folder = path.file_name()?.to_string_lossy().to_string();
            let name = std::fs::read_to_string(path.join("compatibilitytool.vdf"))
                .ok()
                .and_then(|t| vdf_value(&t, "display_name"))
                .unwrap_or(folder);
            // `version`: "<unix time> <name>"
            let version = std::fs::read_to_string(path.join("version"))
                .ok()
                .and_then(|t| t.split_whitespace().nth(1).map(str::to_string));
            Some(Runtime {
                from: removable.then(|| source_of(&path)).flatten(),
                release: removable.then(|| release_of(&path)).flatten(),
                name,
                kind,
                source,
                path,
                version,
                removable,
            })
        })
        .collect();
    out.sort_by_key(|r| r.name.to_lowercase());
    out
}

/// Ludrift's own Steam's data folder (the only Steam Ludrift reads or writes).
pub fn ludrift_steam_root() -> PathBuf {
    ludrift_steam::steam_root(&Prefs::load().steam_home())
}

/// Every build Ludrift can use: its own, its Steam's (and Valve's Proton there), the system's
/// packages. A Steam or launcher of the user's own is never read (SPEC.md section 2). `steam_home` is
/// Ludrift's Steam's home.
pub fn installed(steam_home: &Path, ludrift: &Path) -> Vec<Runtime> {
    let mut all = scan(ludrift, "ludrift", true);
    let steam = ludrift_steam::steam_root(steam_home);
    // Ludrift's builds are linked into Steam's folder: don't list them twice
    let ours = |p: &Path| std::fs::canonicalize(p).is_ok_and(|c| c.starts_with(ludrift));
    all.extend(
        scan(&steam.join("compatibilitytools.d"), "steam", false)
            .into_iter()
            .filter(|r| !ours(&r.path)),
    );
    all.extend(scan(
        Path::new("/usr/share/steam/compatibilitytools.d"),
        "steam-system",
        false,
    ));
    for lib in ludrift_steam::libraries(&steam) {
        all.extend(
            // Ludrift's Steam's own: removed through it (`steam.remove-proton`)
            scan(&lib.join("steamapps/common"), "valve", true)
                .into_iter()
                .filter(|r| r.kind == Kind::Proton)
                .map(|r| Runtime { from: None, ..r }),
        );
    }
    if Path::new("/usr/bin/wine").exists() {
        all.push(Runtime {
            name: "System Wine".into(),
            kind: Kind::Wine,
            source: "system",
            path: "/usr".into(),
            version: None,
            removable: false,
            from: None,
            release: None,
        });
    }
    all
}

/// The Proton build for Windows games that don't pick one: the one named in the preferences, else
/// the newest GE-Proton (Ludrift's first, then Steam's), else Proton Experimental. `None`: umu picks
/// (it fetches its own UMU-Proton).
pub fn default_runtime(all: &[Runtime], preferred: Option<&str>) -> Option<Runtime> {
    let protons: Vec<&Runtime> = all.iter().filter(|r| r.kind == Kind::Proton).collect();
    if let Some(name) = preferred
        && let Some(r) = protons.iter().find(|r| r.name == name)
    {
        return Some((*r).clone());
    }
    let ge = |r: &&&Runtime| {
        let n = r.version.as_deref().unwrap_or(&r.name).to_ascii_lowercase();
        n.contains("ge-proton") || r.name.to_ascii_lowercase().contains("proton-ge")
    };
    let newest = |list: Vec<&&Runtime>| -> Option<Runtime> {
        list.into_iter()
            .max_by_key(|r| version_key(r.version.as_deref().unwrap_or(&r.name)))
            .map(|r| (*r).clone())
    };
    newest(
        protons
            .iter()
            .filter(|r| r.source == "ludrift")
            .filter(ge)
            .collect(),
    )
    .or_else(|| newest(protons.iter().filter(ge).collect()))
    .or_else(|| {
        protons
            .iter()
            .find(|r| r.name.contains("Experimental"))
            .map(|r| (*r).clone())
    })
}

/// Sorts versions like GE-Proton10-9 < GE-Proton10-25 < GE-Proton11-1: by their numbers.
fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect()
}

/// Releases asked of a source: enough to go back a few months.
const RELEASES: usize = 30;

/// Where a source keeps its releases.
#[derive(Clone, Copy, Debug)]
pub enum Host {
    /// A GitHub repository (owner/name).
    GitHub(&'static str),
    /// A repository on a Forgejo or Gitea site, whose API answers as GitHub's does.
    Forgejo {
        site: &'static str,
        repo: &'static str,
    },
}

impl Host {
    /// Its recent releases, newest first.
    fn releases(&self) -> String {
        match self {
            Host::GitHub(repo) => {
                format!("https://api.github.com/repos/{repo}/releases?per_page={RELEASES}")
            }
            Host::Forgejo { site, repo } => {
                format!("{site}/api/v1/repos/{repo}/releases?limit={RELEASES}")
            }
        }
    }

    /// One release, by its tag (which [`is_tag`] has checked).
    fn tagged(&self, tag: &str) -> String {
        match self {
            Host::GitHub(repo) => {
                format!("https://api.github.com/repos/{repo}/releases/tags/{tag}")
            }
            Host::Forgejo { site, repo } => {
                format!("{site}/api/v1/repos/{repo}/releases/tags/{tag}")
            }
        }
    }

    /// Who answers, as people say it.
    fn site(&self) -> &'static str {
        match self {
            Host::GitHub(_) => "GitHub",
            Host::Forgejo { site, .. } => site.trim_start_matches("https://"),
        }
    }
}

/// Where builds can be downloaded from.
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    host: Host,
    pub kind: Kind,
    /// Picks the release's archive from its file name.
    asset: fn(&str) -> bool,
    /// A release holds several builds (Kron4ek's, Sarek's): each is named after its archive.
    by_archive: bool,
    /// A build's folder (for builds installed before Ludrift noted where each came from).
    folder: fn(&str) -> bool,
    /// Its picture: the project's own, where it keeps it (see [`logos`]).
    logo: &'static str,
}

/// Wine's own glass, for Wine builds.
const WINE_LOGO: &str =
    "https://gitlab.winehq.org/uploads/-/system/group/avatar/10/oic_winlogo_8_256x256x32.png";

pub const SOURCES: [Source; 10] = [
    Source {
        id: "ge-proton",
        name: "GE-Proton",
        host: Host::GitHub("GloriousEggroll/proton-ge-custom"),
        kind: Kind::Proton,
        // the x86-64 build (newer releases also ship one for ARM)
        asset: |n| n.ends_with(".tar.gz") && !is_arm(n),
        by_archive: false,
        folder: |n| n.starts_with("GE-Proton") && !n.contains("rtsp"),
        logo: "https://github.com/GloriousEggroll.png?size=128",
    },
    Source {
        id: "umu-proton",
        name: "UMU-Proton",
        host: Host::GitHub("Open-Wine-Components/umu-proton"),
        kind: Kind::Proton,
        asset: |n| n.ends_with(".tar.gz") && !is_arm(n),
        by_archive: false,
        folder: |n| n.starts_with("UMU-Proton"),
        logo: "https://github.com/Open-Wine-Components.png?size=128",
    },
    Source {
        id: "dw-proton",
        name: "DW-Proton",
        host: Host::Forgejo {
            site: "https://dawn.wine",
            repo: "dawn-winery/dwproton",
        },
        kind: Kind::Proton,
        asset: |n| n.starts_with("dwproton") && n.ends_with(".tar.xz") && !is_arm(n),
        by_archive: false,
        folder: |n| n.starts_with("dwproton"),
        logo: "https://dawn.wine/dawn-winery.png",
    },
    Source {
        id: "proton-cachyos",
        name: "Proton-CachyOS",
        host: Host::GitHub("CachyOS/proton-cachyos"),
        kind: Kind::Proton,
        // the build for every x86-64 CPU (the _v3/_v4 ones need newer CPUs)
        asset: |n| n.ends_with("-x86_64.tar.xz"),
        by_archive: false,
        folder: |n| n.starts_with("proton-cachyos"),
        logo: "https://github.com/CachyOS.png?size=128",
    },
    Source {
        id: "proton-em",
        name: "Proton-EM",
        host: Host::GitHub("Etaash-mathamsetty/Proton"),
        kind: Kind::Proton,
        asset: |n| n.starts_with("proton-EM") && n.ends_with(".tar.xz") && !is_arm(n),
        by_archive: false,
        folder: |n| n.starts_with("proton-EM"),
        logo: "https://github.com/Etaash-mathamsetty.png?size=128",
    },
    Source {
        id: "proton-twintail",
        name: "Proton-Twintail",
        host: Host::GitHub("TwintailTeam/proton-twintail"),
        kind: Kind::Proton,
        // the build for every x86-64 CPU (others: _v3/_v4, -llvm, arm64)
        asset: |n| n.starts_with("proton-twintail") && n.ends_with("-x86_64.tar.xz"),
        by_archive: false,
        folder: |n| n.starts_with("proton-twintail"),
        logo: "https://github.com/TwintailTeam.png?size=128",
    },
    Source {
        id: "proton-sarek",
        name: "Proton-Sarek",
        host: Host::GitHub("pythonlover02/Proton-Sarek"),
        kind: Kind::Proton,
        asset: |n| n.ends_with(".tar.gz") && !n.contains("-async"),
        by_archive: true,
        folder: |n| n.starts_with("Proton-Sarek") && !n.ends_with("-async"),
        logo: "https://github.com/pythonlover02.png?size=128",
    },
    Source {
        id: "proton-sarek-async",
        name: "Proton-Sarek (async)",
        host: Host::GitHub("pythonlover02/Proton-Sarek"),
        kind: Kind::Proton,
        asset: |n| n.ends_with("-async.tar.gz"),
        by_archive: true,
        folder: |n| n.starts_with("Proton-Sarek") && n.ends_with("-async"),
        logo: "https://github.com/pythonlover02.png?size=128",
    },
    Source {
        id: "proton-rtsp",
        name: "Proton-RTSP",
        host: Host::GitHub("SpookySkeletons/proton-rtsp"),
        kind: Kind::Proton,
        asset: |n| n.starts_with("proton-rtsp") && n.ends_with(".tar.gz"),
        by_archive: false,
        folder: |n| n.starts_with("proton-rtsp"),
        logo: "https://github.com/SpookySkeletons.png?size=128",
    },
    Source {
        id: "wine-staging",
        name: "Wine Staging (Kron4ek)",
        host: Host::GitHub("Kron4ek/Wine-Builds"),
        kind: Kind::Wine,
        asset: |n| n.ends_with("-staging-amd64.tar.xz"),
        by_archive: true,
        folder: |n| n.starts_with("wine-") && n.contains("-staging"),
        logo: WINE_LOGO,
    },
];

/// The source a build of Ludrift's came from: what it noted when installing it, else told by its
/// folder's name.
fn source_of(path: &Path) -> Option<&'static str> {
    let noted = noted(path, 0);
    let folder = path.file_name()?.to_string_lossy().to_string();
    SOURCES
        .iter()
        .find(|s| noted.as_deref() == Some(s.id))
        .or_else(|| SOURCES.iter().find(|s| (s.folder)(&folder)))
        .map(|s| s.id)
}

/// In a build Ludrift installed: the source it came from, then the release it is.
const FROM: &str = ".ludrift-source";

/// A line of what Ludrift noted in a build when installing it.
fn noted(path: &Path, line: usize) -> Option<String> {
    let text = std::fs::read_to_string(path.join(FROM)).ok()?;
    let line = text.lines().nth(line)?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// The release a build of Ludrift's is, when its folder is called otherwise.
fn release_of(path: &Path) -> Option<String> {
    noted(path, 1).filter(|r| *r != folder_of(path))
}

fn is_arm(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("aarch64") || n.contains("arm64")
}

fn source(id: Option<&str>) -> Result<&'static Source, String> {
    let id = id.unwrap_or("ge-proton");
    SOURCES.iter().find(|s| s.id == id).ok_or_else(|| {
        let ids: Vec<&str> = SOURCES.iter().map(|s| s.id).collect();
        format!("no source “{id}” (sources: {})", ids.join(", "))
    })
}

/// A build to download.
#[derive(Clone, Debug, Serialize)]
pub struct Release {
    pub source: &'static str,
    /// The build's name: its release tag (GE-Proton11-18), else its archive's name.
    pub name: String,
    pub kind: Kind,
    /// When it was published (as GitHub writes it).
    pub published: String,
    pub size_bytes: u64,
    pub url: String,
    /// Already in Ludrift's Runtimes folder.
    pub installed: bool,
    /// The folder it's in there, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Its archive's name without the extension (GE-Proton11-18-x86_64).
    #[serde(skip)]
    pub archive: String,
}

fn base_name(file: &str) -> &str {
    file.trim_end_matches(".tar.gz")
        .trim_end_matches(".tar.xz")
        .trim_end_matches(".tar.zst")
}

/// A release's folder in the Runtimes folder: one named like its tag or its archive (archives may
/// add the CPU: GE-Proton11-18-x86_64.tar.gz unpacks to GE-Proton11-18).
fn installed_folder(ludrift: &Path, tag: &str, archive_base: &str) -> Option<PathBuf> {
    list_dirs(ludrift).into_iter().find(|d| {
        let n = d
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        n == tag
            || n == archive_base
            || archive_base
                .strip_prefix(&format!("{n}-"))
                .is_some_and(|cpu| ["x86_64", "amd64"].contains(&cpu))
    })
}

/// The releases in GitHub's answer that have an archive this source uses, newest first.
fn parse_releases(src: &'static Source, json: &Value, ludrift: &Path) -> Vec<Release> {
    json.as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
        // only finished releases: the newest is what updates bring
        .filter(|r| {
            !r.get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|r| {
            let asset = r.get("assets")?.as_array()?.iter().find(|a| {
                a.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| (src.asset)(n))
            })?;
            let file = asset.get("name")?.as_str()?;
            let base = base_name(file);
            let name = r
                .get("tag_name")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty() && !src.by_archive)
                .unwrap_or(base)
                .to_string();
            let folder = installed_folder(ludrift, &name, base).map(|p| folder_of(&p));
            Some(Release {
                source: src.id,
                installed: folder.is_some(),
                folder,
                name,
                kind: src.kind,
                published: r
                    .get("published_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect(),
                size_bytes: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                url: asset.get("browser_download_url")?.as_str()?.to_string(),
                archive: base.to_string(),
            })
        })
        .collect()
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent("ludrift")
        .build()
        .new_agent()
}

/// How long ago a file was written.
fn age(path: &Path) -> Option<Duration> {
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    SystemTime::now().duration_since(written).ok()
}

/// The pictures of where builds come from, by source id, plus `wine` (Wine's glass) and `valve`
/// (the Steam logo Ludrift's Steam ships): each project's own, fetched from its site, kept in the
/// cache and fetched again after a month. One not fetched yet is left out: the window draws its own
/// mark meanwhile. `LUDRIFT_OFFLINE` asks no site.
pub fn logos(steam_root: &Path) -> BTreeMap<String, PathBuf> {
    let dir = ludrift_core::dirs::cache().join("runtimes/logos");
    std::fs::create_dir_all(&dir).ok();
    let wanted: Vec<(&str, &str, PathBuf)> = SOURCES
        .iter()
        .map(|s| (s.id, s.logo))
        .chain([("wine", WINE_LOGO)])
        .map(|(id, url)| (id, url, dir.join(format!("{id}.img"))))
        .collect();
    if std::env::var_os("LUDRIFT_OFFLINE").is_none() {
        let month = Duration::from_secs(30 * 24 * 3600);
        std::thread::scope(|s| {
            for (_, url, path) in &wanted {
                if !age(path).is_some_and(|a| a < month) {
                    s.spawn(move || fetch_logo(url, path));
                }
            }
        });
    }
    let mut all: BTreeMap<String, PathBuf> = wanted
        .into_iter()
        .filter(|(_, _, path)| path.is_file())
        .map(|(id, _, path)| (id.to_string(), path))
        .collect();
    let steam = steam_root.join("public/steam_tray_posix.png");
    if steam.is_file() {
        all.insert("valve".into(), steam);
    }
    all
}

/// Fetches one picture; a failed fetch keeps the one kept before, if any.
fn fetch_logo(url: &str, path: &Path) {
    let image = |r: &ureq::http::Response<ureq::Body>| {
        r.headers()
            .get("content-type")
            .and_then(|t| t.to_str().ok())
            .is_some_and(|t| t.starts_with("image/"))
    };
    let bytes = agent(Duration::from_secs(10))
        .get(url)
        .call()
        .ok()
        .filter(image)
        .and_then(|mut r| r.body_mut().with_config().limit(2 << 20).read_to_vec().ok())
        .filter(|b| !b.is_empty());
    if let Some(bytes) = bytes {
        // written whole first: a picture half written is never drawn
        let part = path.with_extension("part");
        if std::fs::write(&part, bytes).is_ok() {
            std::fs::rename(&part, path).ok();
        }
    }
}

/// A source's recent releases (the site's answer is kept for an hour).
pub fn available(src: &'static Source) -> Result<Vec<Release>, String> {
    let dir = ludrift_core::dirs::cache().join("runtimes");
    // named by how many releases it holds; the shorter lists kept before go
    std::fs::remove_file(dir.join(format!("{}.json", src.id))).ok();
    let cache = dir.join(format!("{}.{RELEASES}.json", src.id));
    let fresh = age(&cache).is_some_and(|age| age < Duration::from_secs(3600));
    let json: Value = match fresh
        .then(|| std::fs::read_to_string(&cache).ok())
        .flatten()
        .and_then(|t| serde_json::from_str(&t).ok())
    {
        Some(v) => v,
        None => {
            let text = agent(Duration::from_secs(20))
                .get(&src.host.releases())
                .header("Accept", "application/vnd.github+json")
                .call()
                .and_then(|mut r| r.body_mut().read_to_string())
                .map_err(|e| format!("can't reach {} for {}: {e}", src.host.site(), src.name))?;
            if let Some(dir) = cache.parent() {
                std::fs::create_dir_all(dir).ok();
            }
            std::fs::write(&cache, &text).ok();
            serde_json::from_str(&text)
                .map_err(|e| format!("{} sent bad JSON: {e}", src.host.site()))?
        }
    };
    Ok(parse_releases(src, &json, &runtimes_dir()))
}

/// What installing did.
#[derive(Debug, Serialize)]
pub struct Installed {
    pub name: String,
    pub path: PathBuf,
    /// Also linked into Steam's compatibility tools.
    pub linked_to_steam: bool,
}

/// Unpacks a downloaded archive into the Runtimes folder and, for Proton, links it into Steam's
/// compatibility tools (when `steam_tools` is given). The archive's one top folder is the build.
pub fn install_archive(
    archive: &Path,
    ludrift: &Path,
    steam_tools: Option<&Path>,
) -> Result<Installed, String> {
    std::fs::create_dir_all(ludrift).map_err(|e| format!("{}: {e}", ludrift.display()))?;
    let before: Vec<PathBuf> = list_dirs(ludrift);
    let status = std::process::Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(ludrift)
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?;
    if !status.success() {
        return Err(format!("{} didn't unpack ({status})", archive.display()));
    }
    let path = list_dirs(ludrift)
        .into_iter()
        .find(|d| !before.contains(d))
        .ok_or_else(|| "the archive held no new folder".to_string())?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut linked_to_steam = false;
    if let Some(tools) = steam_tools
        && kind_of(&path) == Some(Kind::Proton)
    {
        let link = tools.join(&name);
        if !link.exists() {
            std::fs::create_dir_all(tools).ok();
            linked_to_steam = std::os::unix::fs::symlink(&path, &link).is_ok();
        }
    }
    Ok(Installed {
        name,
        path,
        linked_to_steam,
    })
}

fn list_dirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

/// Downloads a release and installs it, announcing progress (`runtimes.progress`: name, done,
/// total bytes).
pub fn install(
    cx: &Context,
    src: &'static Source,
    name: Option<&str>,
    link_steam: bool,
) -> Result<Installed, String> {
    let releases = available(src)?;
    let release = match name {
        Some(n) => releases
            .iter()
            .find(|r| r.name == n)
            .ok_or_else(|| format!("no {} release called “{n}”", src.name))?,
        None => releases
            .first()
            .ok_or_else(|| format!("{} has no releases", src.name))?,
    };
    if release.installed {
        return Err(format!("{} is already installed.", release.name));
    }
    let _one = one_at_a_time()?;
    install_release(cx, release, link_steam)
}

/// Downloads a release and installs it (see [`install`]).
fn install_release(cx: &Context, release: &Release, link_steam: bool) -> Result<Installed, String> {
    let ludrift = runtimes_dir();
    let downloads = ludrift_core::dirs::cache().join("runtimes");
    std::fs::create_dir_all(&downloads).map_err(|e| format!("{}: {e}", downloads.display()))?;
    let file_name = release.url.rsplit('/').next().unwrap_or("runtime.tar");
    let archive = downloads.join(file_name);
    let part = archive.with_extension("part");
    let progress = |done: u64| {
        cx.emit(Event::new(
            "runtimes.progress",
            serde_json::json!({ "name": release.name, "done": done, "total": release.size_bytes }),
        ));
    };
    // through Ludrift's download engine (many connections, resuming) when it's here; it tells the
    // progress itself
    let fetched = cx
        .call(
            "downloads.fetch",
            serde_json::json!({ "url": release.url, "folder": downloads, "name": release.name }),
        )
        .ok()
        .and_then(|v| v["path"].as_str().map(PathBuf::from))
        .filter(|p| {
            let size = std::fs::metadata(p).map_or(0, |m| m.len());
            release.size_bytes == 0 || size == release.size_bytes
        });
    if let Some(file) = fetched {
        std::fs::rename(&file, &part).map_err(|e| format!("{}: {e}", file.display()))?;
        progress(release.size_bytes.max(1));
    } else {
        let mut resp = agent(Duration::from_secs(3600))
            .get(&release.url)
            .call()
            .map_err(|e| format!("can't download {}: {e}", release.name))?;
        let mut reader = resp.body_mut().as_reader();
        let mut out =
            std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut buf = vec![0u8; 1 << 16];
        let (mut done, mut told) = (0u64, 0u64);
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("download of {} broke: {e}", release.name))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("{}: {e}", part.display()))?;
            done += n as u64;
            // about every 2 %
            if release.size_bytes > 0 && done - told > release.size_bytes / 50 {
                told = done;
                progress(done);
            }
        }
        if release.size_bytes > 0 && done != release.size_bytes {
            std::fs::remove_file(&part).ok();
            return Err(format!(
                "{}: got {done} bytes of {}",
                release.name, release.size_bytes
            ));
        }
        progress(done);
    }
    std::fs::rename(&part, &archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let steam_tools = link_steam.then(|| ludrift_steam_root().join("compatibilitytools.d"));
    let result = install_archive(&archive, &ludrift, steam_tools.as_deref());
    std::fs::remove_file(&archive).ok();
    let installed = result?;
    // where it came from: its updates come from there
    std::fs::write(
        installed.path.join(FROM),
        format!("{}\n{}\n", release.source, release.name),
    )
    .ok();
    cx.emit(Event::new(
        "runtimes.changed",
        serde_json::json!({ "installed": installed.name }),
    ));
    Ok(installed)
}

/// Installs one at a time, in this process and between Ludrift's processes (the window, a game's
/// tracker, the terminal): a second one waits, then finds the build there.
struct OneAtATime {
    _here: std::sync::MutexGuard<'static, ()>,
    _file: std::fs::File,
}

fn one_at_a_time() -> Result<OneAtATime, String> {
    static HERE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let here = HERE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = ludrift_core::dirs::cache().join("runtimes");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(".installing");
    let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.lock()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(OneAtATime {
        _here: here,
        _file: file,
    })
}

/// A build a game names, ready to use.
#[derive(Debug, Serialize)]
pub struct Ensured {
    /// Its name, as `runtimes list` shows it.
    pub name: String,
    pub path: PathBuf,
    /// It was downloaded just now.
    pub fetched: bool,
}

/// Makes sure the build a game names is here: one Ludrift can use already (by its name or its
/// folder's), else the release by that name from the source that has it, downloaded and installed
/// (and linked into Ludrift's Steam). A source's id stands for its newest build here, else its newest
/// release. Asked twice at once, it's fetched once.
pub fn ensure(cx: &Context, name: &str) -> Result<Ensured, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("say which build".into());
    }
    let here = || {
        let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
        build_here(&all, name).cloned()
    };
    let ready = |r: Runtime, fetched| Ensured {
        name: r.name,
        path: r.path,
        fetched,
    };
    if let Some(r) = here() {
        return Ok(ready(r, false));
    }
    let _one = one_at_a_time()?;
    // another install may have brought it meanwhile
    if let Some(r) = here() {
        return Ok(ready(r, false));
    }
    let release = match SOURCES.iter().find(|s| s.id == name) {
        Some(src) => available(src)?
            .into_iter()
            .next()
            .ok_or_else(|| format!("{} has no releases", src.name))?,
        None => find_release(name)?,
    };
    let (path, fetched) = match installed_folder(&runtimes_dir(), &release.name, &release.archive) {
        Some(path) => (path, false),
        None => (install_release(cx, &release, true)?.path, true),
    };
    Ok(installed(&Prefs::load().steam_home(), &runtimes_dir())
        .into_iter()
        .find(|r| r.path == path)
        .map_or(
            Ensured {
                name: release.name.clone(),
                path: path.clone(),
                fetched,
            },
            |r| ready(r, fetched),
        ))
}

/// The build here that `name` means: by any of its names, else the newest of the source it's the id of.
fn build_here<'a>(all: &'a [Runtime], name: &str) -> Option<&'a Runtime> {
    all.iter().find(|r| r.is(name)).or_else(|| {
        all.iter()
            .filter(|r| r.from == Some(name))
            .max_by(|a, b| natural(&folder_of(&a.path), &folder_of(&b.path)))
    })
}

/// The release a game names, by its tag or its archive's name: among each source's recent ones,
/// else asked for by its tag (an older one).
fn find_release(name: &str) -> Result<Release, String> {
    let mut unreachable = None;
    for src in SOURCES.iter() {
        match available(src) {
            Ok(list) => {
                if let Some(r) = named(list, name) {
                    return Ok(r);
                }
            }
            Err(e) => unreachable = Some(e),
        }
    }
    if is_tag(name) {
        for src in SOURCES.iter() {
            if let Some(r) = tagged(src, name) {
                return Ok(r);
            }
        }
    }
    let sources: Vec<&str> = SOURCES.iter().map(|s| s.name).collect();
    Err(unreachable
        .unwrap_or_else(|| format!("no build called “{name}” at {}", sources.join(", "))))
}

fn named(list: Vec<Release>, name: &str) -> Option<Release> {
    list.into_iter()
        .find(|r| r.name == name || r.archive == name)
}

/// A name that can be asked for as a release tag in GitHub's address.
fn is_tag(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// A source's release by its tag.
fn tagged(src: &'static Source, tag: &str) -> Option<Release> {
    let text = agent(Duration::from_secs(20))
        .get(&src.host.tagged(tag))
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .ok()?;
    let one: Value = serde_json::from_str(&text).ok()?;
    parse_releases(src, &Value::Array(vec![one]), &runtimes_dir())
        .into_iter()
        .next()
}

/// A newer build of a source this PC has builds of.
#[derive(Debug, Serialize)]
pub struct Update {
    pub source: &'static str,
    pub source_name: &'static str,
    pub newest: Release,
    /// The source's builds here (Ludrift's own) it comes after.
    pub replaces: Vec<String>,
}

/// For each source Ludrift has builds of, its newest release when that isn't here. Uses the network
/// (each site's answer is kept for an hour); a source that can't be reached is left out.
pub fn updates(all: &[Runtime]) -> Vec<Update> {
    updates_of(all, |src| available(src).ok())
}

fn updates_of(
    all: &[Runtime],
    releases: impl Fn(&'static Source) -> Option<Vec<Release>>,
) -> Vec<Update> {
    SOURCES
        .iter()
        .filter_map(|src| {
            let here: Vec<String> = all
                .iter()
                .filter(|r| r.from == Some(src.id))
                .map(|r| r.name.clone())
                .collect();
            if here.is_empty() {
                return None;
            }
            let newest = releases(src)?.into_iter().next()?;
            (!newest.installed).then_some(Update {
                source: src.id,
                source_name: src.name,
                newest,
                replaces: here,
            })
        })
        .collect()
}

/// What updating a source did.
#[derive(Debug, Serialize)]
pub struct Updated {
    /// The newest build, now here, by the name it's listed under.
    pub name: String,
    /// The source's older builds that went: no game named them.
    pub removed: Vec<String>,
    /// The ones kept, with the games that name them.
    pub kept: Vec<Kept>,
    /// Windows games' default build was one that went: it's the new one now.
    pub default_moved: bool,
}

#[derive(Debug, Serialize)]
pub struct Kept {
    pub name: String,
    pub games: Vec<String>,
}

/// Brings a source's newest build, then removes its older builds that no game names (their
/// prepared prefixes go too). The default build follows when it was one of them. Without the
/// settings module to say what games name, the older builds stay.
pub fn update(cx: &Context, src: &'static Source) -> Result<Updated, String> {
    let newest = available(src)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("{} has no releases", src.name))?;
    let _one = one_at_a_time()?;
    let path = match installed_folder(&runtimes_dir(), &newest.name, &newest.archive) {
        Some(path) => path,
        None => install_release(cx, &newest, true)?.path,
    };
    let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
    let name = all
        .iter()
        .find(|r| r.path == path)
        .map_or_else(|| newest.name.clone(), |r| r.name.clone());
    let older: Vec<&Runtime> = all
        .iter()
        .filter(|r| r.from == Some(src.id) && r.removable && r.path != path)
        .collect();
    let named = builds_by(cx, "settings.builds").map(|mut named| {
        // and the ones their stores ask for: they'd be fetched again at the next start
        for (build, games) in builds_by(cx, "game.builds").unwrap_or_default() {
            named.entry(build).or_default().extend(games);
        }
        named
    });
    let mut prefs = Prefs::load();
    let default_moved = prefs
        .runtime
        .as_ref()
        .is_some_and(|d| older.iter().any(|r| &r.name == d));
    if default_moved {
        prefs.runtime = Some(name.clone());
        prefs
            .save()
            .map_err(|e| format!("preferences not saved: {e}"))?;
    }
    let tools = ludrift_steam_root().join("compatibilitytools.d");
    let (mut removed, mut kept) = (Vec::new(), Vec::new());
    for r in older {
        let folder = r
            .path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        let games = named.as_ref().map(|n| games_of(n, r));
        match games {
            Some(g) if g.is_empty() => {
                remove(&runtimes_dir(), &tools, &folder)?;
                removed.push(r.name.clone());
            }
            g => kept.push(Kept {
                name: r.name.clone(),
                games: g.unwrap_or_default(),
            }),
        }
    }
    if !removed.is_empty() {
        base::tidy(&Prefs::load().prefixes());
        cx.emit(Event::new(
            "runtimes.changed",
            serde_json::json!({ "removed": removed }),
        ));
    }
    Ok(Updated {
        name,
        removed,
        kept,
        default_moved,
    })
}

/// The builds games name, with those games, as an action tells them.
fn builds_by(cx: &Context, action: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let told = cx.call(action, Value::Null).ok()?;
    serde_json::from_value(told).ok()
}

/// The games that name a build, by any of its names.
fn games_of(named: &BTreeMap<String, Vec<String>>, build: &Runtime) -> Vec<String> {
    let mut games: Vec<String> = Vec::new();
    for g in named
        .iter()
        .filter(|(n, _)| build.is(n))
        .flat_map(|(_, g)| g)
    {
        if !games.contains(g) {
            games.push(g.clone());
        }
    }
    games
}

/// A build's folder's name.
fn folder_of(path: &Path) -> String {
    path.file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Compares names as people read the numbers in them: GE-Proton10-24 comes after GE-Proton9-27.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(s: &str) -> Vec<Result<u64, String>> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(c) = rest.chars().next() {
            let digit = c.is_ascii_digit();
            let end = rest
                .find(|x: char| x.is_ascii_digit() != digit)
                .unwrap_or(rest.len());
            let (run, after) = rest.split_at(end);
            out.push(match run.parse::<u64>() {
                Ok(n) if digit => Ok(n),
                _ => Err(run.to_lowercase()),
            });
            rest = after;
        }
        out
    }
    parts(a).cmp(&parts(b))
}

/// The closest build newer than `gone` among `others`: by where they come in their source's
/// releases (`rank`, newest first), else by the numbers in their folders' names.
fn closest_newer<'a>(
    gone: &Runtime,
    others: &[&'a Runtime],
    rank: impl Fn(&Runtime) -> Option<usize>,
) -> Option<&'a Runtime> {
    let newer = |a: &Runtime, b: &Runtime| match (rank(a), rank(b)) {
        (Some(x), Some(y)) => x < y,
        _ => natural(&folder_of(&a.path), &folder_of(&b.path)).is_gt(),
    };
    others
        .iter()
        .copied()
        .filter(|o| newer(o, gone))
        .min_by(|a, b| {
            if newer(a, b) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            }
        })
}

/// A build Ludrift can remove, by its listed name or its folder's.
fn removable_build(all: &[Runtime], name: &str) -> Result<Runtime, String> {
    all.iter()
        .find(|r| r.removable && (r.name == name || folder_of(&r.path) == name))
        .cloned()
        .ok_or_else(|| format!("{name} isn't a build Ludrift can remove (only its own, and Valve's Proton in its Steam)"))
}

/// The games that name a build (their own settings or presets), by any of its names.
fn games_naming(cx: &Context, build: &Runtime) -> Vec<String> {
    games_of(&builds_by(cx, "settings.builds").unwrap_or_default(), build)
}

/// What could take a build's place for the games that name it, before it's removed.
#[derive(Debug, Serialize)]
pub struct Replacements {
    /// The build, by the name it's listed under.
    pub name: String,
    pub games: Vec<String>,
    /// The closest newer build of its source here, by its listed name.
    pub newer: Option<String>,
    /// Its source's newest release, when that isn't the build itself (it may not be here).
    pub newest: Option<Release>,
    /// It's Windows games' default build.
    pub default: bool,
}

pub fn replacements(cx: &Context, name: &str) -> Result<Replacements, String> {
    let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
    let build = removable_build(&all, name)?;
    let src = build
        .from
        .and_then(|id| SOURCES.iter().find(|s| s.id == id));
    let releases = src.and_then(|s| available(s).ok()).unwrap_or_default();
    let dir = runtimes_dir();
    let at: Vec<Option<PathBuf>> = releases
        .iter()
        .map(|r| installed_folder(&dir, &r.name, &r.archive))
        .collect();
    let rank = |r: &Runtime| {
        at.iter()
            .position(|p| p.as_deref() == Some(r.path.as_path()))
    };
    let others: Vec<&Runtime> = all
        .iter()
        .filter(|r| r.from.is_some() && r.from == build.from && r.removable && r.path != build.path)
        .collect();
    let newer = closest_newer(&build, &others, rank).map(|r| r.name.clone());
    let newest = releases
        .into_iter()
        .zip(at)
        .next()
        .filter(|(_, p)| p.as_deref() != Some(build.path.as_path()))
        .map(|(r, _)| r);
    Ok(Replacements {
        games: games_naming(cx, &build),
        default: Prefs::load().runtime.as_ref().is_some_and(|d| build.is(d)),
        name: build.name,
        newer,
        newest,
    })
}

/// What removing a build did.
#[derive(Debug, Serialize)]
pub struct Removed {
    pub name: String,
    pub path: PathBuf,
    /// The games given another build first.
    pub moved: Vec<String>,
    /// The build they were given, by its listed name (None: the default build).
    pub to: Option<String>,
}

/// Removes a build: one of Ludrift's, or Valve's Proton in Ludrift's Steam (through that Steam).
/// With `games_to`, the games that name it get another build first (a release fetched now when it
/// isn't here; empty: the default build); without, they go on naming it. The default build follows,
/// and the build's prepared prefixes go.
pub fn remove_build(cx: &Context, name: &str, games_to: Option<&str>) -> Result<Removed, String> {
    let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
    let build = removable_build(&all, name)?;
    let folder = folder_of(&build.path);
    let mut names = vec![build.name.clone()];
    if folder != build.name {
        names.push(folder.clone());
    }
    names.extend(build.release.clone());
    let to = match games_to.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if names.iter().any(|n| n == t) => {
            return Err(format!("{} can't take its own place", build.name));
        }
        Some(t) => Some(ensure(cx, t)?.name),
        None => None,
    };
    let moved: Vec<String> = match games_to {
        Some(_) => cx
            .call(
                "settings.move-build",
                serde_json::json!({ "from": names, "to": to }),
            )
            .map(|v| serde_json::from_value(v).unwrap_or_default())
            .map_err(|e| format!("the games weren't given another build: {e}"))?,
        None => Vec::new(),
    };
    let mut prefs = Prefs::load();
    if prefs.runtime.as_ref().is_some_and(|d| names.contains(d)) {
        prefs.runtime = to.clone();
        prefs
            .save()
            .map_err(|e| format!("preferences not saved: {e}"))?;
    }
    if build.source == "valve" {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let app = ludrift_steam::installed_apps(&ludrift_steam_root())
            .into_iter()
            .find(|a| real(&a.install_dir) == real(&build.path))
            .ok_or_else(|| format!("Ludrift's Steam doesn't list {}", build.name))?;
        cx.call(
            "steam.remove-proton",
            serde_json::json!({ "app_id": app.id }),
        )
        .map_err(|e| e.to_string())?;
    } else {
        let tools = ludrift_steam_root().join("compatibilitytools.d");
        remove(&runtimes_dir(), &tools, &folder)?;
    }
    base::tidy(&Prefs::load().prefixes());
    cx.emit(Event::new(
        "runtimes.changed",
        serde_json::json!({ "removed": build.name }),
    ));
    Ok(Removed {
        name: build.name,
        path: build.path,
        moved,
        to,
    })
}

/// Removes one of Ludrift's builds, and its link in Steam's compatibility tools.
pub fn remove(ludrift: &Path, steam_tools: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return Err(format!("“{name}” isn't a runtime name"));
    }
    let path = ludrift.join(name);
    if !path.is_dir() {
        return Err(format!(
            "{name} isn't in {} (only Ludrift's own builds can be removed here)",
            ludrift.display()
        ));
    }
    let link = steam_tools.join(name);
    if std::fs::read_link(&link).is_ok_and(|t| t == path) {
        std::fs::remove_file(&link).ok();
    }
    std::fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AvailableInput {
    /// The source, as `runtimes sources` lists them (default: ge-proton).
    source: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InstallInput {
    /// The release to install, as `runtimes available` names it (default: the newest).
    name: Option<String>,
    /// The source, as `runtimes sources` lists them (default: ge-proton).
    source: Option<String>,
    /// Also link a Proton build into Ludrift's Steam's compatibility tools (default: yes).
    link_steam: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateInput {
    /// The source to update (`runtimes sources`), as `runtimes updates` lists them.
    source: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EnsureInput {
    /// The build's name, as a game's settings name it (GE-Proton10-25).
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DefaultInput {
    /// The Proton build's name, as `runtimes list` shows it; empty: back to the newest GE-Proton.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveInput {
    /// The build: its folder's name, or its name as `runtimes list` shows it (Ludrift's builds, and
    /// Valve's Proton in Ludrift's Steam).
    name: String,
    /// What the games that name it get instead: another build (its name, or a release of a source,
    /// fetched first if it isn't here), or "" for the default build. Left out: they go on naming it.
    games_to: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BuildInput {
    /// The build: its folder's name, or its name as `runtimes list` shows it.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UmuInput {
    /// The folder of the Proton build it will run, so it gets the Linux runtime that one needs.
    proton: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrepareInput {
    /// The Proton build's folder. Left out: the default build.
    proton: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewPrefixInput {
    /// The Proton build's folder.
    proton: String,
    /// The folder to make.
    folder: String,
    /// What Downloads calls it meanwhile: the game's name.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShareInput {
    /// Only when there's something new to share, at most once a day.
    #[serde(default)]
    if_new: bool,
}

fn failed(e: String) -> ActionError {
    ActionError::Failed(e)
}

/// What Downloads calls the work that belongs to no single game.
const WINDOWS_FILES: &str = "Windows files";

/// The default Proton build's folder.
fn default_proton() -> Option<PathBuf> {
    let prefs = Prefs::load();
    default_runtime(
        &installed(&prefs.steam_home(), &runtimes_dir()),
        prefs.runtime.as_deref(),
    )
    .map(|r| r.path)
}

/// Whether files can be shared here, and the room that saves.
fn shared() -> Value {
    let roots = share::roots();
    serde_json::json!({
        "possible": ludrift_core::files::shares_blocks(&Prefs::load().folder()),
        "saved_bytes": share::saved(&roots),
    })
}

/// The Proton and Wine manager.
pub struct RuntimesModule;

impl Module for RuntimesModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "runtimes",
            name: "Proton and Wine",
            summary: "The Proton and Wine builds on this PC; downloads, installs and removes Ludrift's own.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "runtimes.list",
            "Lists the Proton and Wine builds Ludrift can use: its own, its Steam's, and the system's.",
            Safety::Reads,
            |_, _: NoInput| Ok(installed(&Prefs::load().steam_home(), &runtimes_dir())),
        ));
        r.action(action(
            "runtimes.default",
            "Shows the Proton build Windows games use when they don't pick one.",
            Safety::Reads,
            |_, _: NoInput| {
                let prefs = Prefs::load();
                let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
                Ok(serde_json::json!({
                    "runtime": default_runtime(&all, prefs.runtime.as_deref()),
                    "chosen": prefs.runtime,
                }))
            },
        ));
        r.action(action(
            "runtimes.set-default",
            "Sets the Proton build Windows games use when they don't pick one (empty: the newest GE-Proton).",
            Safety::Changes,
            |_, input: DefaultInput| {
                let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
                let name = input.name.trim();
                if !name.is_empty() && !all.iter().any(|r| r.kind == Kind::Proton && r.name == name) {
                    return Err(failed(format!("no Proton build called “{name}” (see: ludrift runtimes list)")));
                }
                let mut prefs = Prefs::load();
                prefs.runtime = (!name.is_empty()).then(|| name.to_string());
                prefs.save().map_err(|e| failed(format!("preferences not saved: {e}")))?;
                Ok(serde_json::json!({ "runtime": prefs.runtime }))
            },
        ));
        r.action(action(
            "runtimes.umu-status",
            "Shows the umu-launcher Ludrift uses (its own copy, else the system's) and its version.",
            Safety::Reads,
            |_, _: NoInput| {
                let dir = runtimes_dir();
                Ok(serde_json::json!({
                    "path": umu::find(&dir),
                    "own": umu::managed(&dir).is_file(),
                    "version": umu::version(&dir),
                }))
            },
        ));
        r.action(action(
            "runtimes.umu",
            "Gives the umu-launcher to start Windows games with, fetching Ludrift's own copy when there is none.",
            Safety::Changes,
            |cx, i: UmuInput| {
                let dir = runtimes_dir();
                let path = match umu::find(&dir) {
                    Some(path) => path,
                    None => {
                        let cache = ludrift_core::dirs::cache().join("runtimes");
                        let (path, version) = umu::update(&dir, &cache).map_err(failed)?;
                        cx.emit(Event::new(
                            "runtimes.changed",
                            serde_json::json!({ "installed": format!("umu-launcher {version}") }),
                        ));
                        path
                    }
                };
                let env: std::collections::BTreeMap<_, _> =
                    umu::env(&dir, i.proton.as_deref().map(Path::new)).into_iter().collect();
                Ok(serde_json::json!({ "path": path, "env": env }))
            },
        ));
        r.action(action(
            "prefix.prepare",
            "Prepares the Windows folder new games outside Steam start from (Visual C++, DirectX), for a Proton build. Games do it themselves when they need it.",
            Safety::Changes,
            |cx, i: PrepareInput| {
                let proton = i
                    .proton
                    .map(PathBuf::from)
                    .or_else(default_proton)
                    .ok_or_else(|| failed("There's no Proton build yet.".into()))?;
                base::prepare(cx, &proton, WINDOWS_FILES).map_err(failed)?;
                let dir = base::dir_of(&Prefs::load().prefixes(), &proton);
                Ok(serde_json::json!({
                    "proton": proton,
                    "folder": dir,
                    "missing": base::missing(&dir),
                }))
            },
        ));
        r.action(action(
            "prefix.new",
            "Makes a game's Windows folder from the prepared one, preparing that first when needed.",
            Safety::NeverForAi,
            |cx, i: NewPrefixInput| {
                let folder = PathBuf::from(&i.folder);
                if folder.parent() != Some(Prefs::load().prefixes().as_path()) {
                    return Err(ActionError::BadInput("The folder isn't one of Ludrift's.".into()));
                }
                base::start(cx, Path::new(&i.proton), &folder, &i.name).map_err(failed)?;
                Ok(serde_json::json!({ "folder": folder }))
            },
        ));
        r.action(action(
            "prefix.shared",
            "Tells how much room the Windows games' folders save by storing the files they have in common once.",
            Safety::Reads,
            |_, _: NoInput| Ok(shared()),
        ));
        r.action(action(
            "prefix.share",
            "Stores the files that Windows games have in common once (btrfs, XFS and bcachefs). Nothing changes for the games.",
            Safety::Changes,
            |_, i: ShareInput| {
                let roots = share::roots();
                if i.if_new && (ludrift_core::playing::anyone() || !share::due(&roots)) {
                    return Ok(share::Shared::default());
                }
                if !ludrift_core::files::shares_blocks(&Prefs::load().folder()) {
                    return Err(failed(
                        "This drive's file system can't share files. btrfs, XFS and bcachefs can.".into(),
                    ));
                }
                base::tidy(&Prefs::load().prefixes());
                // a game comes first
                Ok(share::share_quietly(&roots, &ludrift_core::playing::anyone))
            },
        ));
        r.action(action(
            "runtimes.update-umu",
            "Fetches the newest umu-launcher into Ludrift's Runtimes folder.",
            Safety::Changes,
            |_, _: NoInput| {
                let cache = ludrift_core::dirs::cache().join("runtimes");
                let (path, version) = umu::update(&runtimes_dir(), &cache).map_err(failed)?;
                Ok(serde_json::json!({ "path": path, "version": version }))
            },
        ));
        r.action(action(
            "runtimes.sources",
            "Lists where Proton and Wine builds can be downloaded from.",
            Safety::Reads,
            |_, _: NoInput| {
                Ok(SOURCES
                    .iter()
                    .map(|s| {
                        serde_json::json!({ "id": s.id, "name": s.name, "kind": s.kind,
                            "site": s.host.site() })
                    })
                    .collect::<Vec<_>>())
            },
        ));
        r.action(action(
            "runtimes.logos",
            "The pictures of where builds come from, by source id (fetched from each project's site once a month).",
            Safety::Reads,
            |_, _: NoInput| Ok(logos(&ludrift_steam_root())),
        ));
        r.action(action(
            "runtimes.available",
            "Lists the recent builds of a source, to install (uses the network).",
            Safety::Reads,
            |_, input: AvailableInput| {
                available(source(input.source.as_deref()).map_err(failed)?).map_err(failed)
            },
        ));
        r.action(action(
            "runtimes.install",
            "Downloads and installs a Proton or Wine build into Ludrift's Runtimes folder (the newest by default).",
            Safety::Changes,
            |cx, input: InstallInput| {
                let src = source(input.source.as_deref()).map_err(failed)?;
                install(
                    cx,
                    src,
                    input.name.as_deref(),
                    input.link_steam.unwrap_or(true),
                )
                .map_err(failed)
            },
        ));
        r.action(action(
            "runtimes.updates",
            "Lists the newer builds of the sources Ludrift has builds of (uses the network).",
            Safety::Reads,
            |_, _: NoInput| {
                Ok(updates(&installed(
                    &Prefs::load().steam_home(),
                    &runtimes_dir(),
                )))
            },
        ));
        r.action(action(
            "runtimes.update",
            "Brings a source's newest build, then removes its older builds no game names (the default build follows).",
            Safety::Changes,
            |cx, input: UpdateInput| {
                update(cx, source(Some(&input.source)).map_err(failed)?).map_err(failed)
            },
        ));
        r.action(action(
            "runtimes.ensure",
            "Makes sure the Proton or Wine build a game names is here: downloads and installs it when it isn't (uses the network then).",
            Safety::Changes,
            |cx, input: EnsureInput| ensure(cx, &input.name).map_err(failed),
        ));
        r.action(action(
            "runtimes.named",
            "Shows what a build's name stands for here (its listed name, its folder's, its release's, or a source's id for its newest): the name it's listed under, and whether it's here.",
            Safety::Reads,
            |_, input: EnsureInput| {
                let all = installed(&Prefs::load().steam_home(), &runtimes_dir());
                let here = build_here(&all, &input.name);
                let source = SOURCES.iter().find(|s| s.id == input.name);
                let name = match (here, source) {
                    (Some(r), _) => r.name.as_str(),
                    (None, Some(s)) => s.name,
                    (None, None) => input.name.as_str(),
                };
                Ok(serde_json::json!({ "name": name, "here": here.is_some() }))
            },
        ));
        r.action(action(
            "runtimes.remove",
            "Removes a Proton or Wine build (Ludrift's own, or Valve's Proton in Ludrift's Steam); the games that name it can get another one first.",
            Safety::NeverForAi,
            |cx, input: RemoveInput| {
                remove_build(cx, &input.name, input.games_to.as_deref()).map_err(failed)
            },
        ));
        r.action(action(
            "runtimes.replacements",
            "Says which games name a build, and what could take its place before it's removed: the closest newer build of its source here, and the source's newest.",
            Safety::Reads,
            |cx, input: BuildInput| replacements(cx, &input.name).map_err(failed),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proton(dir: &Path, name: &str, display: &str) {
        let p = dir.join(name);
        std::fs::create_dir_all(p.join("files")).unwrap();
        std::fs::write(p.join("proton"), "#!/usr/bin/env python3\n").unwrap();
        std::fs::write(
            p.join("compatibilitytool.vdf"),
            format!("\"compatibilitytools\"\n{{\n  \"display_name\" \"{display}\"\n}}\n"),
        )
        .unwrap();
        std::fs::write(p.join("version"), format!("1796543759 {name}\n")).unwrap();
    }

    #[test]
    fn finds_builds_and_lists_ludrift_ones_once() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let ludrift = d.path().join("Runtimes");
        let tools = home.join(".local/share/Steam/compatibilitytools.d");
        proton(&ludrift, "GE-Proton10-25", "GE-Proton10-25");
        proton(&tools, "Proton-GE Latest", "Proton-GE Latest");
        std::fs::create_dir_all(&tools).unwrap();
        std::os::unix::fs::symlink(ludrift.join("GE-Proton10-25"), tools.join("GE-Proton10-25"))
            .unwrap();
        // a launcher of the user's own is never read
        let wine = home.join(".config/heroic/tools/wine/Wine-GE");
        std::fs::create_dir_all(wine.join("bin")).unwrap();
        std::fs::write(wine.join("bin/wine"), "").unwrap();

        let all = installed(&home, &ludrift);
        let names: Vec<(&str, &str)> = all
            .iter()
            .filter(|r| r.source != "steam-system" && r.source != "system")
            .map(|r| (r.name.as_str(), r.source))
            .collect();
        assert_eq!(
            names,
            [("GE-Proton10-25", "ludrift"), ("Proton-GE Latest", "steam"),]
        );
        assert_eq!(all[0].version.as_deref(), Some("GE-Proton10-25"));
        assert!(all[0].removable);
    }

    #[test]
    fn every_source_shows_its_projects_own_picture() {
        for src in &SOURCES {
            let own = match &src.host {
                // a Wine build shows Wine's glass, not its packager's picture
                _ if src.kind == Kind::Wine => WINE_LOGO.to_string(),
                Host::GitHub(repo) => {
                    let owner = repo.split('/').next().unwrap();
                    format!("https://github.com/{owner}.png?size=128")
                }
                Host::Forgejo { site, repo } => {
                    format!("{site}/{}.png", repo.split('/').next().unwrap())
                }
            };
            assert_eq!(src.logo, own, "{}", src.id);
        }
        assert!(WINE_LOGO.starts_with("https://gitlab.winehq.org/"));
    }

    #[test]
    fn a_build_is_known_by_its_release_and_its_source() {
        let d = tempfile::tempdir().unwrap();
        let ludrift = d.path().join("Runtimes");
        let old = "proton-twintail-10.0-20260420-slr-x86_64";
        proton(&ludrift, old, "Proton Twintail 10");
        proton(&ludrift, "dwproton-11.0-9-x86_64", "dwproton-11.0-9");
        proton(&ludrift, "dwproton-11.0-20-x86_64", "dwproton-11.0-20");
        let note = |folder: &str, text: &str| {
            std::fs::write(ludrift.join(folder).join(FROM), text).unwrap();
        };
        note(old, "proton-twintail\ntwintail-10.0-20260420-slr\n");
        // what earlier versions noted: the source alone
        note("dwproton-11.0-20-x86_64", "dw-proton");
        let all = installed(&d.path().join("home"), &ludrift);
        let named = |n: &str| build_here(&all, n).map(|r| r.name.as_str());
        for name in [
            "Proton Twintail 10",
            old,
            "twintail-10.0-20260420-slr",
            "proton-twintail",
        ] {
            assert_eq!(named(name), Some("Proton Twintail 10"), "{name}");
        }
        // a source stands for its newest here
        assert_eq!(named("dw-proton"), Some("dwproton-11.0-20"));
        assert_eq!(named("proton-em"), None);

        // the games that name it by any of its names: an update keeps it for them
        let games = |list: &[(&str, &str)]| -> BTreeMap<String, Vec<String>> {
            list.iter()
                .map(|(b, g)| (b.to_string(), vec![g.to_string()]))
                .collect()
        };
        let named = games(&[
            ("twintail-10.0-20260420-slr", "Honkai Impact 3rd"),
            (old, "Another"),
            // the newest of a source: any will do
            ("dw-proton", "Honkai: Star Rail"),
        ]);
        let mine = |n: &str| games_of(&named, build_here(&all, n).unwrap());
        let mut both = mine(old);
        both.sort();
        assert_eq!(both, ["Another", "Honkai Impact 3rd"]);
        assert!(mine("dwproton-11.0-9-x86_64").is_empty());
    }

    #[test]
    fn a_build_going_away_offers_the_closest_newer_one() {
        use std::cmp::Ordering::*;
        assert_eq!(natural("GE-Proton10-24", "GE-Proton9-27"), Greater);
        assert_eq!(natural("dwproton-11.0-19", "dwproton-10.0-15"), Greater);
        assert_eq!(natural("UMU-Proton-9.0-3", "UMU-Proton-11.0-2e"), Less);
        assert_eq!(natural("Proton-Sarek10-29", "Proton-Sarek10-29"), Equal);
        let b = |folder: &str, source: &'static str| Runtime {
            name: folder.into(),
            kind: Kind::Proton,
            source,
            path: Path::new("/r").join(folder),
            version: None,
            removable: true,
            from: Some("ge-proton"),
            release: None,
        };
        let gone = b("GE-Proton10-24", "ludrift");
        let (old, near, far) = (
            b("GE-Proton9-27", "ludrift"),
            b("GE-Proton10-30", "ludrift"),
            b("GE-Proton11-19", "ludrift"),
        );
        let others = [&far, &old, &near];
        // by the numbers in their names
        let found = closest_newer(&gone, &others, |_| None).unwrap();
        assert_eq!(found.name, "GE-Proton10-30");
        // by where they come in the releases (newest first), when both are there
        let order = ["GE-Proton11-19", "GE-Proton10-30", "GE-Proton10-24"];
        let rank = |r: &Runtime| order.iter().position(|n| *n == r.name);
        assert_eq!(
            closest_newer(&gone, &others, rank).unwrap().name,
            "GE-Proton10-30"
        );
        // the newest has none newer
        assert!(closest_newer(&far, &[&old, &near, &gone], rank).is_none());

        // Ludrift's own and Valve's in its Steam can go; the system's can't
        let all = vec![
            gone.clone(),
            Runtime {
                from: None,
                release: None,
                ..b("Proton - Experimental", "valve")
            },
            Runtime {
                removable: false,
                from: None,
                release: None,
                ..b("proton-cachyos-slr", "steam-system")
            },
        ];
        assert!(removable_build(&all, "GE-Proton10-24").is_ok());
        assert!(removable_build(&all, "Proton - Experimental").is_ok());
        assert!(removable_build(&all, "proton-cachyos-slr").is_err());
    }

    #[test]
    fn the_default_is_the_newest_ge_proton() {
        let r = |name: &str, source: &'static str, version: &str| Runtime {
            name: name.into(),
            kind: Kind::Proton,
            source,
            path: "/x".into(),
            version: Some(version.into()),
            removable: source == "ludrift",
            from: None,
            release: None,
        };
        let all = vec![
            r("Proton - Experimental", "valve", "experimental-11.0"),
            r("Proton-GE Latest", "steam", "GE-Proton11-17"),
            r("GE-Proton10-25", "ludrift", "GE-Proton10-25"),
            r("GE-Proton10-9", "ludrift", "GE-Proton10-9"),
        ];
        assert_eq!(default_runtime(&all, None).unwrap().name, "GE-Proton10-25");
        assert_eq!(
            default_runtime(&all, Some("Proton - Experimental"))
                .unwrap()
                .name,
            "Proton - Experimental"
        );
        assert_eq!(
            default_runtime(&all[..2], None).unwrap().name,
            "Proton-GE Latest"
        );
        assert_eq!(
            default_runtime(&all[..1], None).unwrap().name,
            "Proton - Experimental"
        );
        assert!(default_runtime(&[], None).is_none());
    }

    #[test]
    fn picks_each_sources_archive() {
        let json = serde_json::json!([
            {"tag_name": "GE-Proton10-25", "published_at": "2026-11-30T10:00:00Z", "assets": [
                {"name": "GE-Proton10-25.sha512sum", "size": 1, "browser_download_url": "https://x/s"},
                {"name": "GE-Proton10-25.tar.gz", "size": 500, "browser_download_url": "https://x/a.tar.gz"}]},
            {"tag_name": "draft", "draft": true, "assets": []}
        ]);
        let d = tempfile::tempdir().unwrap();
        let r = parse_releases(source("ge-proton"), &json, d.path());
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "GE-Proton10-25");
        assert!(!r[0].installed);
        std::fs::create_dir_all(d.path().join("GE-Proton10-25")).unwrap();
        assert!(installed_folder(d.path(), "GE-Proton10-25", "GE-Proton10-25-x86_64").is_some());
        assert!(installed_folder(d.path(), "GE-Proton10-2", "GE-Proton10-2-x86_64").is_none());
        assert_eq!(r[0].published, "2026-11-30");
        assert_eq!(r[0].size_bytes, 500);
        assert!(!(source("ge-proton").asset)(
            "GE-Proton11-18-aarch64.tar.gz"
        ));
        assert!((source("proton-cachyos").asset)(
            "proton-cachyos-10.0-20251201-slr-x86_64.tar.xz"
        ));
        assert!(!(source("proton-cachyos").asset)(
            "proton-cachyos-10.0-20251201-slr-x86_64_v3.tar.xz"
        ));
    }

    fn source(id: &str) -> &'static Source {
        super::source(Some(id)).unwrap()
    }

    #[test]
    fn every_source_finds_its_own_archive() {
        let d = tempfile::tempdir().unwrap();
        // DW-Proton's Forgejo answers as GitHub does
        let dw = serde_json::json!([
            {"tag_name": "dwproton-11.0-19", "published_at": "2026-12-14T09:00:00Z", "assets": [
                {"name": "dwproton-11.0-19-x86_64.sha512sum", "size": 161, "browser_download_url": "https://dawn.wine/s"},
                {"name": "dwproton-11.0-19-x86_64.tar.xz", "size": 353136544, "browser_download_url": "https://dawn.wine/a"},
                {"name": "dwproton-11.0-19-x86_64.tar.xz.torrent", "size": 70651, "browser_download_url": "https://dawn.wine/t"}]},
            {"tag_name": "dwproton-12.0-1", "prerelease": true, "assets": [
                {"name": "dwproton-12.0-1-x86_64.tar.xz", "size": 1, "browser_download_url": "https://dawn.wine/p"}]}
        ]);
        let r = parse_releases(source("dw-proton"), &dw, d.path());
        assert_eq!(r.len(), 1, "a pre-release isn't offered");
        assert_eq!(
            (r[0].name.as_str(), r[0].url.as_str()),
            ("dwproton-11.0-19", "https://dawn.wine/a")
        );
        assert!(
            source("dw-proton")
                .host
                .releases()
                .starts_with("https://dawn.wine/api/v1/repos/")
        );
        // Twintail's: the one for every x86-64 CPU, among those for some
        let asset = |cpu: &str| {
            let name = format!("proton-twintail-11.0-20261222-slr-{cpu}.tar.xz");
            serde_json::json!({ "name": name, "size": 1, "browser_download_url": format!("https://x/{cpu}") })
        };
        let assets = ["arm64", "x86_64-llvm", "x86_64_v3", "x86_64"].map(asset);
        let tt =
            serde_json::json!([{ "tag_name": "twintail-11.0-20261222-slr", "assets": assets }]);
        let r = parse_releases(source("proton-twintail"), &tt, d.path());
        assert_eq!(
            (r[0].name.as_str(), r[0].url.as_str()),
            ("twintail-11.0-20261222-slr", "https://x/x86_64")
        );
        // Sarek's release holds two builds, each named after its archive
        let sarek = serde_json::json!([
            {"tag_name": "Proton-Sarek10-29", "assets": [
                {"name": "Proton-Sarek10-29-async.tar.gz", "size": 2, "browser_download_url": "https://x/as"},
                {"name": "Proton-Sarek10-29.tar.gz", "size": 1, "browser_download_url": "https://x/s"}]}
        ]);
        let plain = parse_releases(source("proton-sarek"), &sarek, d.path());
        let async_ = parse_releases(source("proton-sarek-async"), &sarek, d.path());
        assert_eq!(plain[0].name, "Proton-Sarek10-29");
        assert_eq!(async_[0].name, "Proton-Sarek10-29-async");
        // one installed isn't the other
        std::fs::create_dir_all(d.path().join("Proton-Sarek10-29")).unwrap();
        assert!(parse_releases(source("proton-sarek"), &sarek, d.path())[0].installed);
        assert!(!parse_releases(source("proton-sarek-async"), &sarek, d.path())[0].installed);
        // UMU-Proton's newer releases name the CPU, older ones don't
        let umu = serde_json::json!([
            {"tag_name": "UMU-Proton-11.0-2e", "assets": [
                {"name": "UMU-Proton-11.0-2e-aarch64.tar.gz", "size": 1, "browser_download_url": "https://x/arm"},
                {"name": "UMU-Proton-11.0-2e-x86_64.tar.gz", "size": 1, "browser_download_url": "https://x/x86"}]},
            {"tag_name": "UMU-Proton-10.0-4", "assets": [
                {"name": "UMU-Proton-10.0-4.tar.gz", "size": 1, "browser_download_url": "https://x/old"}]}
        ]);
        let r = parse_releases(source("umu-proton"), &umu, d.path());
        assert_eq!(
            r.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(),
            ["https://x/x86", "https://x/old"]
        );
    }

    #[test]
    fn a_build_knows_its_source_and_its_updates() {
        let d = tempfile::tempdir().unwrap();
        // noted when Ludrift installed it, else told by its folder
        proton(d.path(), "GE-Proton10-25", "GE-Proton10-25");
        proton(d.path(), "my-build", "My build");
        std::fs::write(d.path().join("my-build").join(FROM), "umu-proton").unwrap();
        proton(
            d.path(),
            "Proton-Sarek10-29-async",
            "Proton-Sarek10-29-async",
        );
        assert_eq!(
            source_of(&d.path().join("GE-Proton10-25")),
            Some("ge-proton")
        );
        assert_eq!(source_of(&d.path().join("my-build")), Some("umu-proton"));
        assert_eq!(
            source_of(&d.path().join("Proton-Sarek10-29-async")),
            Some("proton-sarek-async")
        );
        let all = scan(d.path(), "ludrift", true);
        let release = |src: &'static Source, name: &str, installed: bool| Release {
            source: src.id,
            name: name.into(),
            kind: Kind::Proton,
            published: String::new(),
            size_bytes: 1,
            url: String::new(),
            installed,
            folder: None,
            archive: name.into(),
        };
        let found = updates_of(&all, |src| match src.id {
            "ge-proton" => Some(vec![release(src, "GE-Proton10-26", false)]),
            "umu-proton" => Some(vec![release(src, "UMU-Proton-11.0-2e", true)]),
            // a site that can't be reached is left out
            _ => None,
        });
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].newest.name.as_str(), found[0].replaces.as_slice()),
            ("GE-Proton10-26", ["GE-Proton10-25".to_string()].as_slice())
        );
    }

    #[test]
    fn a_build_a_game_names_is_found_by_its_tag_or_its_archive() {
        let json = serde_json::json!([
            {"tag_name": "cachyos-10.0-20251201-slr", "assets": [
                {"name": "proton-cachyos-10.0-20251201-slr-x86_64.tar.xz", "size": 5,
                 "browser_download_url": "https://x/c.tar.xz"}]}
        ]);
        let d = tempfile::tempdir().unwrap();
        let list = parse_releases(source("proton-cachyos"), &json, d.path());
        let by_tag = named(list.clone(), "cachyos-10.0-20251201-slr").unwrap();
        assert_eq!(by_tag.archive, "proton-cachyos-10.0-20251201-slr-x86_64");
        assert!(named(list.clone(), "proton-cachyos-10.0-20251201-slr-x86_64").is_some());
        assert!(named(list, "cachyos-10.0").is_none());
        // only plain names go into GitHub's address
        assert!(is_tag("GE-Proton9-20"));
        assert!(!is_tag("../../user"));
        assert!(!is_tag("GE-Proton9-20?x=1"));
        assert!(!is_tag("Proton 9.0"));
        // installed under its folder's name
        std::fs::create_dir_all(d.path().join("proton-cachyos-10.0-20251201-slr-x86_64")).unwrap();
        assert!(installed_folder(d.path(), &by_tag.name, &by_tag.archive).is_some());
    }

    #[test]
    fn installs_an_archive_links_it_and_removes_it() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        proton(&src, "GE-Proton10-25", "GE-Proton10-25");
        let archive = d.path().join("GE-Proton10-25.tar.gz");
        let ok = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("GE-Proton10-25")
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let ludrift = d.path().join("Runtimes");
        let tools = d.path().join("compatibilitytools.d");
        let got = install_archive(&archive, &ludrift, Some(&tools)).unwrap();
        assert_eq!(got.name, "GE-Proton10-25");
        assert!(got.linked_to_steam);
        assert!(
            tools.join("GE-Proton10-25/proton").is_file(),
            "Steam sees it"
        );

        assert!(remove(&ludrift, &tools, "../etc").is_err());
        remove(&ludrift, &tools, "GE-Proton10-25").unwrap();
        assert!(!ludrift.join("GE-Proton10-25").exists());
        assert!(
            std::fs::symlink_metadata(tools.join("GE-Proton10-25")).is_err(),
            "the link went too"
        );
    }
}
