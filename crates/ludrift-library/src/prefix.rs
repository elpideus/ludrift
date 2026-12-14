//! Wine prefix tools (SPEC.md section 10): where a game's prefix is and how big, running a program
//! or winetricks inside it, and deleting it. A Windows game outside Steam has its prefix in
//! `<main folder>/Prefixes`; a Steam game's is Steam's own (`compatdata/<app id>/pfx`).

use crate::model::GameInfo;
use crate::umu;
use ludrift_core::{Context, LaunchCommand};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Whose prefix it is: Ludrift's (through umu), or a store's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Ludrift,
    Steam,
}

#[derive(Debug, Serialize)]
pub struct Prefix {
    pub game: String,
    pub path: PathBuf,
    pub owner: Owner,
    pub exists: bool,
    pub size_bytes: u64,
}

/// A game's prefix: Steam's for a Steam copy, else Ludrift's.
pub fn locate(info: &GameInfo) -> Prefix {
    let name = info.summary.name.clone();
    let steam = info
        .copies
        .iter()
        .find(|c| c.store == "steam" && c.installed)
        .and_then(|c| {
            // <library>/steamapps/common/<Game> → <library>/steamapps/compatdata/<id>/pfx
            let dir = c.install_dir.clone()?;
            Some(
                dir.parent()?
                    .parent()?
                    .join("compatdata")
                    .join(&c.store_id)
                    .join("pfx"),
            )
        });
    let (path, owner) = match steam {
        Some(p) => (p, Owner::Steam),
        None => (umu::prefix_dir(&name), Owner::Ludrift),
    };
    Prefix {
        game: name,
        exists: path.is_dir(),
        size_bytes: if path.is_dir() { dir_size(&path) } else { 0 },
        path,
        owner,
    }
}

/// The bytes a folder takes, without following links (Proton links many files to the runtime).
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(meta) = e.path().symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(e.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    total
}

/// Ludrift's own prefixes only: the tools below don't touch a store's.
fn own(p: &Prefix) -> Result<(), String> {
    match p.owner {
        Owner::Ludrift => Ok(()),
        Owner::Steam => Err(format!(
            "{}'s prefix belongs to Steam. Use protontricks for it.",
            p.game
        )),
    }
}

/// The command that runs a program (or umu's `winetricks`) inside a game's prefix.
pub fn command(
    cx: &Context,
    info: &GameInfo,
    program: &str,
    args: &[String],
) -> Result<LaunchCommand, String> {
    let p = locate(info);
    own(&p)?;
    // the game's own Proton build, as its launches use
    let copy = info.copies.iter().find(|c| c.store != "steam");
    let runtime = copy.and_then(|c| crate::launch::chosen_runtime(cx, c, &info.summary.name));
    let mut env = umu::env_for(cx, &info.summary.name, runtime.as_deref());
    if let Some(c) = copy
        && let Err(e) = umu::ready(cx, c, &info.summary.name, &env, &|| false)
    {
        eprintln!("ludrift: {}'s prefix: {e}", info.summary.name);
    }
    let umu = umu::umu(cx, env.get("PROTONPATH").map(String::as_str))?;
    env.extend(umu.env);
    // what winetricks downloads is kept for the next game
    let downloads = ludrift_core::dirs::cache().join("winetricks");
    env.insert("W_CACHE".into(), downloads.display().to_string());
    let mut cmd = LaunchCommand::new(umu.program);
    cmd.args.push(program.to_string());
    cmd.args.extend(args.iter().cloned());
    cmd.env = env;
    cmd.working_dir = Path::new(program).parent().map(Path::to_path_buf);
    Ok(cmd)
}

/// Deletes a game's prefix (and with it, saves kept there).
pub fn delete(info: &GameInfo) -> Result<PathBuf, String> {
    let p = locate(info);
    own(&p)?;
    if !p.exists {
        return Err(format!("{} has no prefix.", p.game));
    }
    std::fs::remove_dir_all(&p.path).map_err(|e| format!("{}: {e}", p.path.display()))?;
    Ok(p.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_count_files_not_links() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("drive_c/windows")).unwrap();
        std::fs::write(d.path().join("drive_c/windows/a.dll"), vec![0u8; 1000]).unwrap();
        std::os::unix::fs::symlink(
            d.path().join("drive_c/windows/a.dll"),
            d.path().join("drive_c/link.dll"),
        )
        .unwrap();
        assert_eq!(dir_size(d.path()), 1000);
    }
}
