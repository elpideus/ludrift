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
