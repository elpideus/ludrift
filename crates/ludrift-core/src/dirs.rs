//! Where Ludrift keeps its own files, following the XDG base directories (SPEC.md section 6: the
//! app's own files go in the standard hidden folders, games go in the Ludrift folder).
//!
//! `LUDRIFT_CONFIG_DIR`, `LUDRIFT_DATA_DIR`, `LUDRIFT_CACHE_DIR` and `LUDRIFT_STATE_DIR` move them
//! (tests, trying things out). The settings engine (`ludrift-settings`) reads the same variables.

use std::path::PathBuf;

fn pick(own: &str, xdg: &str, fallback: &str) -> PathBuf {
    if let Some(dir) = std::env::var_os(own).filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os(xdg)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
                .join(fallback)
        });
    base.join("ludrift")
}

/// Settings: `~/.config/ludrift`.
pub fn config() -> PathBuf {
    pick("LUDRIFT_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// The library database and other data that must last: `~/.local/share/ludrift`.
pub fn data() -> PathBuf {
    pick("LUDRIFT_DATA_DIR", "XDG_DATA_HOME", ".local/share")
}

/// Things that can be fetched again (store details, images): `~/.cache/ludrift`.
pub fn cache() -> PathBuf {
    pick("LUDRIFT_CACHE_DIR", "XDG_CACHE_HOME", ".cache")
}

/// Logs and other state: `~/.local/state/ludrift`.
pub fn state() -> PathBuf {
    pick("LUDRIFT_STATE_DIR", "XDG_STATE_HOME", ".local/state")
}

/// Where Ludrift's releases are installed (`install.sh`, and its updates): `<data>/app`, with each
/// version in `versions/<version>` and `current` naming the one that starts.
pub fn app() -> PathBuf {
    data().join("app")
}

/// The folder Ludrift's programs are in, as other programs should find them: for an installed
/// release `<app>/current/bin`, which stays the same across updates (the running program's own
/// folder is a version's, gone after a later update), else the running program's folder.
pub fn programs() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(stable(&exe, &app()).unwrap_or_else(|| exe.parent().unwrap_or(&exe).to_path_buf()))
}

/// `<app>/current/bin` when `exe` is a program of a version installed in `app`.
fn stable(exe: &std::path::Path, app: &std::path::Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    let versions = app.join("versions").canonicalize().ok()?;
    let mut rest = exe.strip_prefix(&versions).ok()?.components();
    let (_version, bin) = (rest.next()?, rest.next()?);
    (bin.as_os_str() == "bin").then(|| app.join("current").join("bin"))
}

/// Files that last only while the session does (sockets, markers): `$XDG_RUNTIME_DIR/ludrift`, else
/// a private folder in /tmp. `LUDRIFT_RUNTIME_DIR` moves it.
pub fn runtime() -> PathBuf {
    if let Some(dir) = std::env::var_os("LUDRIFT_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .map(|p| p.join("ludrift"))
        .unwrap_or_else(|| {
            // our own uid: the owner of our /proc entry
            let uid = std::fs::metadata("/proc/self")
                .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
                .unwrap_or(0);
            PathBuf::from(format!("/tmp/ludrift-{uid}"))
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn installed_programs_are_found_through_current() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let bin = app.join("versions/0.1.0/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("ludrift"), "").unwrap();
        std::os::unix::fs::symlink("versions/0.1.0", app.join("current")).unwrap();
        assert_eq!(
            super::stable(&bin.join("ludrift"), &app),
            Some(app.join("current/bin"))
        );
        // started through the link: the same
        assert_eq!(
            super::stable(&app.join("current/bin/ludrift"), &app),
            Some(app.join("current/bin"))
        );
        // built from source: its own folder
        std::fs::write(tmp.path().join("ludrift"), "").unwrap();
        assert_eq!(super::stable(&tmp.path().join("ludrift"), &app), None);
    }
}
