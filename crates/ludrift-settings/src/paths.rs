//! Where Ludrift keeps things, following the XDG base directories.
//! LUDRIFT_CONFIG_DIR, LUDRIFT_DATA_DIR and LUDRIFT_STATE_DIR move them (tests and trying things out).

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Paths {
    /// your settings: settings.toml, games/, profiles/ (~/.config/ludrift)
    pub config: PathBuf,
    /// downloaded profiles (~/.local/share/ludrift)
    pub data: PathBuf,
    /// the launch log (~/.local/state/ludrift)
    pub state: PathBuf,
    pub home: PathBuf,
}

impl Paths {
    pub fn new() -> Paths {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let xdg = |var: &str, fallback: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
        };
        let pick = |own: &str, var: &str, fallback: &str| {
            std::env::var_os(own)
                .map(PathBuf::from)
                .unwrap_or_else(|| xdg(var, fallback).join("ludrift"))
        };
        Paths {
            config: pick("LUDRIFT_CONFIG_DIR", "XDG_CONFIG_HOME", ".config"),
            data: pick("LUDRIFT_DATA_DIR", "XDG_DATA_HOME", ".local/share"),
            state: pick("LUDRIFT_STATE_DIR", "XDG_STATE_HOME", ".local/state"),
            home,
        }
    }

    pub fn games(&self) -> PathBuf {
        self.config.join("games")
    }

    pub fn app_file(&self) -> PathBuf {
        self.config.join("settings.toml")
    }

    pub fn log_file(&self) -> PathBuf {
        self.state.join("launch.log")
    }

    /// `~/x`, `$HOME/x` and `${HOME}/x` in a path you wrote.
    pub fn expand(&self, p: &str) -> PathBuf {
        for prefix in ["~/", "$HOME/", "${HOME}/"] {
            if let Some(rest) = p.strip_prefix(prefix) {
                return self.home.join(rest);
            }
        }
        if p == "~" {
            self.home.clone()
        } else {
            PathBuf::from(p)
        }
    }
}

impl Default for Paths {
    fn default() -> Self {
        Paths::new()
    }
}
