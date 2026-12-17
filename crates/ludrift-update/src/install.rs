//! Installed releases, side by side: `<app>/versions/<version>` holds each (the folder a package
//! unpacks to: `bin/`, `share/`, `install.sh`…) and `<app>/current` names the one that starts. An
//! update unpacks the new version beside the running one, checks it, and turns `current` to it in
//! one step; the running Ludrift goes on from its own folder until it restarts.

use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The programs a version must have.
const PROGRAMS: [&str; 2] = ["bin/ludrift-gui", "bin/ludrift"];

/// The install folder (`ludrift_core::dirs::app()`).
#[derive(Clone, Debug)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Layout {
        Layout { root: root.into() }
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    pub fn current(&self) -> PathBuf {
        self.root.join("current")
    }

    /// The version `current` names.
    pub fn current_version(&self) -> Option<String> {
        let target = std::fs::read_link(self.current()).ok()?;
        let name = target.file_name()?.to_str()?.to_string();
        self.versions().join(&name).is_dir().then_some(name)
    }

    /// The version a program belongs to, when it's one installed here.
    pub fn version_of(&self, program: &Path) -> Option<String> {
        let program = program.canonicalize().ok()?;
        let versions = self.versions().canonicalize().ok()?;
        let name = program.strip_prefix(&versions).ok()?.components().next()?;
        let name = name.as_os_str().to_str()?;
        (!name.starts_with('.')).then(|| name.to_string())
    }

    /// The versions installed here.
    pub fn installed(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.versions())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(String::from))
            .filter(|n| !n.starts_with('.'))
            .collect();
        all.sort_by(|a, b| crate::release::compare(a, b).unwrap_or(a.cmp(b)));
        all
    }

    /// Unpacks a package (`.tar.gz` of one folder) as `version`, beside the others, and checks it:
    /// its programs are there and its `ludrift` runs and says that version. `running` is never
    /// replaced. Gives its folder.
    pub fn unpack(&self, package: &Path, version: &str, running: &str) -> Result<PathBuf, String> {
        if version == running {
            return Err(format!("Ludrift {version} is the one running."));
        }
        if version.is_empty() || version.starts_with('.') || version.contains('/') {
            return Err(format!("not a version: {version}"));
        }
        let versions = self.versions();
        std::fs::create_dir_all(&versions).map_err(|e| format!("{}: {e}", versions.display()))?;
        let part = versions.join(format!(".{version}.part"));
        if part.exists() {
            std::fs::remove_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        }
        std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let unpacked = Command::new("tar")
            .arg("-xzf")
            .arg(package)
            .arg("-C")
            .arg(&part)
            .args(["--strip-components=1", "--no-same-owner"])
            .output()
            .map_err(|e| format!("tar: {e}"))?;
        let checked = if unpacked.status.success() {
            check(&part, version)
        } else {
            Err(format!(
                "the package doesn't unpack: {}",
                String::from_utf8_lossy(&unpacked.stderr).trim()
            ))
        };
        if let Err(e) = checked {
            std::fs::remove_dir_all(&part).ok();
            return Err(e);
        }
        let dest = versions.join(version);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        std::fs::rename(&part, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        Ok(dest)
    }

    /// Turns `current` to an installed version, in one step: what starts next is that one.
    pub fn switch(&self, version: &str) -> Result<(), String> {
        if !self.versions().join(version).is_dir() {
            return Err(format!("Ludrift {version} isn't installed."));
        }
        let new = self.root.join(".current.new");
        if new.symlink_metadata().is_ok() {
            std::fs::remove_file(&new).map_err(|e| format!("{}: {e}", new.display()))?;
        }
        std::os::unix::fs::symlink(Path::new("versions").join(version), &new)
            .map_err(|e| format!("{}: {e}", new.display()))?;
        std::fs::rename(&new, self.current())
            .map_err(|e| format!("{}: {e}", self.current().display()))
    }

    /// Removes the versions not in `keep` (and what an update left half done).
    pub fn prune(&self, keep: &[&str]) {
        for entry in std::fs::read_dir(self.versions())
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().to_string();
            let leftover = name.starts_with('.') && name.ends_with(".part");
            if leftover || (!name.starts_with('.') && !keep.contains(&name.as_str())) {
                std::fs::remove_dir_all(entry.path()).ok();
            }
        }
    }

    /// Holds the install for one update, between Ludrift's processes (the window, the terminal).
    pub fn lock(&self) -> Result<Lock, String> {
        std::fs::create_dir_all(&self.root).map_err(|e| format!("{}: {e}", self.root.display()))?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(".lock"))
            .map_err(|e| format!("{}: {e}", self.root.display()))?;
        // SAFETY: flock on a descriptor this function owns
        let held = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        if !held {
            return Err("Ludrift is already being updated.".into());
        }
        Ok(Lock(file))
    }
}

/// An update's hold on the install, until it's dropped.
pub struct Lock(#[allow(dead_code)] std::fs::File);

/// A version just unpacked: its programs are there, and its `ludrift` runs here and is `version`.
fn check(dir: &Path, version: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    for program in PROGRAMS {
        let ok = std::fs::metadata(dir.join(program))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        if !ok {
            return Err(format!("the package has no {program}"));
        }
    }
    let out = Command::new(dir.join("bin/ludrift"))
        .arg("--version")
        .env_remove("LUDRIFT_CLI")
        .output()
        .map_err(|e| format!("Ludrift {version} doesn't start here: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!(
            "Ludrift {version} doesn't start here: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if said.split_whitespace().nth(1) != Some(version) {
        return Err(format!(
            "the package says it's {}, not {version}",
            said.trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A package like a release's: `ludrift-<v>/bin/ludrift` (a script saying its version) and
    /// `bin/ludrift-gui`, as a `.tar.gz`.
    pub fn package(dir: &Path, version: &str, says: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let top = dir.join(format!("ludrift-{version}"));
        std::fs::create_dir_all(top.join("bin")).unwrap();
        for (name, text) in [
            ("ludrift", format!("#!/bin/sh\necho 'ludrift {says}'\n")),
            ("ludrift-gui", "#!/bin/sh\n".to_string()),
        ] {
            let p = top.join("bin").join(name);
            std::fs::write(&p, text).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let file = dir.join(format!("ludrift-{version}-linux-x86_64.tar.gz"));
        let ok = Command::new("tar")
            .arg("-czf")
            .arg(&file)
            .arg("-C")
            .arg(dir)
            .arg(format!("ludrift-{version}"))
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::remove_dir_all(top).unwrap();
        file
    }

    #[test]
    fn a_version_is_unpacked_beside_and_switched_to() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout::new(tmp.path().join("app"));
        let first = package(tmp.path(), "0.1.0", "0.1.0");
        layout.unpack(&first, "0.1.0", "").unwrap();
        layout.switch("0.1.0").unwrap();
        assert_eq!(layout.current_version().as_deref(), Some("0.1.0"));
        let gui = layout.current().join("bin/ludrift-gui");
        assert_eq!(layout.version_of(&gui).as_deref(), Some("0.1.0"));

        let second = package(tmp.path(), "0.2.0", "0.2.0");
        layout.unpack(&second, "0.2.0", "0.1.0").unwrap();
        // unpacked, not yet the one that starts
        assert_eq!(layout.current_version().as_deref(), Some("0.1.0"));
        layout.switch("0.2.0").unwrap();
        assert_eq!(layout.current_version().as_deref(), Some("0.2.0"));
        assert_eq!(layout.installed(), ["0.1.0", "0.2.0"]);
        // the running one stays reachable by its own folder
        assert!(layout.versions().join("0.1.0/bin/ludrift").is_file());
        layout.prune(&["0.2.0"]);
        assert_eq!(layout.installed(), ["0.2.0"]);
    }

    #[test]
    fn a_package_that_isnt_what_it_says_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout::new(tmp.path().join("app"));
        let liar = package(tmp.path(), "0.3.0", "0.2.9");
        let e = layout.unpack(&liar, "0.3.0", "0.1.0").unwrap_err();
        assert!(e.contains("not 0.3.0"), "{e}");
        assert!(layout.installed().is_empty(), "nothing of it stays");
        // not a package at all
        let junk = tmp.path().join("junk.tar.gz");
        std::fs::write(&junk, "no").unwrap();
        assert!(layout.unpack(&junk, "0.3.0", "0.1.0").is_err());
        // the running version is never replaced
        let same = package(tmp.path(), "0.1.0", "0.1.0");
        assert!(layout.unpack(&same, "0.1.0", "0.1.0").is_err());
        // what failures left is cleared
        layout.prune(&[]);
        assert_eq!(std::fs::read_dir(layout.versions()).unwrap().count(), 0);
    }

    #[test]
    fn one_update_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout::new(tmp.path().join("app"));
        let held = layout.lock().unwrap();
        assert!(layout.lock().is_err());
        drop(held);
        // free again: at once, or in a moment (a program another test starts meanwhile shares the
        // lock's file until it has started)
        let free = (0..100).any(|_| {
            let ok = layout.lock().is_ok();
            if !ok {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            ok
        });
        assert!(free);
    }
}
