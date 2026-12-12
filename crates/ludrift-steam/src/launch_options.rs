//! Changing a game's Steam launch options (Properties → Launch Options), in the signed-in user's
//! `localconfig.vdf`.
//!
//! Steam rewrites that file when it quits, so it's only edited while Steam isn't running
//! ([`steam_running`]). The edit is textual: only the one value changes (or one line is added), the
//! rest of the file stays byte for byte, and a timestamped backup is written next to it first.

use crate::active_user;
use std::path::{Path, PathBuf};

/// Whether the Steam client is running (its pid file names a live `steam` process).
pub fn steam_running(steam_root: &Path) -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let pid_files = [
        home.as_ref().map(|h| h.join(".steam/steam.pid")),
        Some(steam_root.join("steam.pid")),
    ];
    pid_files.into_iter().flatten().any(|f| {
        std::fs::read_to_string(f)
            .ok()
            .and_then(|t| t.trim().parse::<u32>().ok())
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
            .is_some_and(|comm| comm.trim().starts_with("steam"))
    })
}

/// The game Steam says is running (`RunningAppID` in `~/.steam/registry.vdf`), if any.
pub fn running_app(home: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(home.join(".steam/registry.vdf")).ok()?;
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix("\"RunningAppID\"")?;
        rest.trim()
            .trim_matches('"')
            .parse::<u64>()
            .ok()
            .filter(|id| *id != 0)
    })
}

/// The signed-in user's `localconfig.vdf`.
pub fn localconfig_path(steam_root: &Path) -> Option<PathBuf> {
    let user = active_user(steam_root)?;
    Some(
        steam_root
            .join("userdata")
            .join(user.to_string())
            .join("config/localconfig.vdf"),
    )
}

/// A game's launch options now ("" when it has none).
pub fn launch_options(steam_root: &Path, app_id: u64) -> Option<String> {
    let text = std::fs::read_to_string(localconfig_path(steam_root)?).ok()?;
    let vdf = crate::Vdf::parse(&text);
    vdf.path(&[
        "UserLocalConfigStore",
        "Software",
        "Valve",
        "Steam",
        "apps",
        &app_id.to_string(),
        "LaunchOptions",
    ])
    .and_then(crate::Vdf::str)
    .map(str::to_string)
    .or(Some(String::new()))
}

/// Changes a game's launch options with `change` (old → new), with Steam closed. Returns the new
/// options. Nothing is written when they don't change.
pub fn set_launch_options(
    steam_root: &Path,
    app_id: u64,
    change: impl FnOnce(&str) -> String,
) -> Result<String, String> {
    let mut change = Some(change);
    let mut out = set_many_launch_options(steam_root, &[app_id], |_, old| {
        change.take().map_or_else(|| old.to_string(), |f| f(old))
    })?;
    Ok(out.pop().map(|(_, v)| v).unwrap_or_default())
}

/// Changes the launch options of several Steam games at once: one backup and one write for all of
/// them. Gives each game's new options.
pub fn set_many_launch_options(
    steam_root: &Path,
    app_ids: &[u64],
    mut change: impl FnMut(u64, &str) -> String,
) -> Result<Vec<(u64, String)>, String> {
    if steam_running(steam_root) {
        return Err(
            "Steam is running: close it first (Steam rewrites its settings when it quits)".into(),
        );
    }
    let path = localconfig_path(steam_root).ok_or("no signed-in Steam user found")?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let mut new_text = text.clone();
    let mut values = Vec::with_capacity(app_ids.len());
    for &id in app_ids {
        let (t, v) = edit(&new_text, id, |old| change(id, old))?;
        new_text = t;
        values.push((id, v));
    }
    if new_text != text {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let backup = path.with_extension(format!("vdf.ludrift-{stamp}"));
        // never over an earlier backup: it may hold what this file was before
        if !backup.exists() {
            std::fs::copy(&path, &backup)
                .map_err(|e| format!("can't back up {}: {e}", path.display()))?;
        }
        let tmp = path.with_extension("vdf.ludrift-tmp");
        std::fs::write(&tmp, &new_text)
            .map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .map_err(|e| format!("can't replace {}: {e}", path.display()))?;
    }
    Ok(values)
}

/// One token of a text VDF: a quoted string (with its byte range, quotes included) or a brace.
#[derive(Debug)]
enum Tok {
    Str {
        text: String,
        start: usize,
        end: usize,
    },
    Open(usize),
    Close(usize),
}

fn tokens(text: &str) -> Vec<Tok> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                let mut s = String::new();
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                    }
                    // push whole UTF-8 characters
                    let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
                    s.push_str(&text[i..i + ch_len]);
                    i += ch_len;
                }
                out.push(Tok::Str {
                    text: s,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            b'{' => {
                out.push(Tok::Open(i));
                i += 1;
            }
            b'}' => {
                out.push(Tok::Close(i));
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The indentation of the line holding byte `at`.
fn indent_at(text: &str, at: usize) -> &str {
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = &text[line_start..];
    &line[..line.len() - line.trim_start_matches('\t').len()]
}

/// The edited file text and the new value.
fn edit(
    text: &str,
    app_id: u64,
    change: impl FnOnce(&str) -> String,
) -> Result<(String, String), String> {
    let toks = tokens(text);
    let want = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
    let id = app_id.to_string();
    // walk keys and blocks, remembering the path of open blocks
    let mut path: Vec<String> = Vec::new();
    let mut apps_close: Option<usize> = None;
    let mut app_block: Option<(usize, usize)> = None; // (open, close) byte offsets of the app's block
    let mut launch: Option<(usize, usize, String)> = None;
    let mut pending_key: Option<String> = None;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Str { text: key, .. } => {
                if let Some(Tok::Str {
                    text: value,
                    start,
                    end,
                }) = toks.get(i + 1)
                {
                    // key + value
                    let in_app = path.len() == want.len() + 1
                        && path[..want.len()]
                            .iter()
                            .zip(want)
                            .all(|(a, b)| a.eq_ignore_ascii_case(b))
                        && path[want.len()] == id;
                    if in_app && key.eq_ignore_ascii_case("LaunchOptions") {
                        launch = Some((*start, *end, value.clone()));
                    }
                    i += 2;
                    continue;
                }
                pending_key = Some(key.clone());
            }
            Tok::Open(at) => {
                let key = pending_key.take().unwrap_or_default();
                path.push(key);
                let is_app = path.len() == want.len() + 1
                    && path[..want.len()]
                        .iter()
                        .zip(want)
                        .all(|(a, b)| a.eq_ignore_ascii_case(b))
                    && path[want.len()] == id;
                if is_app {
                    app_block = Some((*at, 0));
                }
            }
            Tok::Close(at) => {
                let closing_app = path.len() == want.len() + 1
                    && path[..want.len()]
                        .iter()
                        .zip(want)
                        .all(|(a, b)| a.eq_ignore_ascii_case(b))
                    && path[want.len()] == id;
                if closing_app && let Some((open, _)) = app_block {
                    app_block = Some((open, *at));
                }
                let closing_apps = path.len() == want.len()
                    && path
                        .iter()
                        .zip(want)
                        .all(|(a, b)| a.eq_ignore_ascii_case(b));
                if closing_apps {
                    apps_close = Some(*at);
                }
                path.pop();
            }
        }
        i += 1;
    }
    let old = launch
        .as_ref()
        .map(|(_, _, v)| v.clone())
        .unwrap_or_default();
    let new = change(&old);
    if new == old {
        return Ok((text.to_string(), new));
    }
    let edited = match (launch, app_block, apps_close) {
        (Some((start, end, _)), _, _) => {
            format!("{}{}{}", &text[..start], quote(&new), &text[end..])
        }
        (None, Some((_, close)), _) if close > 0 => {
            let inner = format!("{}\t", indent_at(text, close));
            format!(
                "{}{inner}\"LaunchOptions\"\t\t{}\n{}",
                &text[..close],
                quote(&new),
                &text[close..]
            )
        }
        (None, _, Some(close)) => {
            let indent = format!("{}\t", indent_at(text, close));
            let block = format!(
                "{indent}\"{id}\"\n{indent}{{\n{indent}\t\"LaunchOptions\"\t\t{}\n{indent}}}\n",
                quote(&new)
            );
            format!("{}{block}{}", &text[..close], &text[close..])
        }
        _ => return Err("this localconfig.vdf has no apps section".into()),
    };
    Ok((edited, new))
}

/// Puts `wrapper` in front of `%command%` in launch options, keeping what's there:
/// `PROTON_LOG=1 %command% -dx11` → `PROTON_LOG=1 WRAPPER %command% -dx11`. Options without
/// `%command%` are game arguments: `-dx11` → `WRAPPER %command% -dx11`.
pub fn with_wrapper(options: &str, wrapper: &str) -> String {
    let options = without_wrapper(options, wrapper);
    let options = options.trim();
    let quoted = shell_quote(wrapper);
    if options.contains("%command%") {
        options.replacen("%command%", &format!("{quoted} %command%"), 1)
    } else if options.is_empty() {
        format!("{quoted} %command%")
    } else {
        format!("{quoted} %command% {options}")
    }
}

/// Takes `wrapper` out of launch options again (and the `%command%` it brought, when nothing else
/// is left).
pub fn without_wrapper(options: &str, wrapper: &str) -> String {
    let quoted = shell_quote(wrapper);
    let mut out = options.to_string();
    for w in [quoted.as_str(), wrapper] {
        out = out.replace(&format!("{w} %command%"), "%command%");
    }
    let out = out.trim().to_string();
    if out == "%command%" {
        String::new()
    } else {
        out
    }
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+=:@".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_running_game() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".steam")).unwrap();
        let reg = |id: &str| {
            std::fs::write(
                d.path().join(".steam/registry.vdf"),
                format!("\"Registry\"\n{{\n\t\"RunningAppID\"\t\t\"{id}\"\n}}\n"),
            )
            .unwrap()
        };
        reg("230410");
        assert_eq!(running_app(d.path()), Some(230410));
        reg("0");
        assert_eq!(running_app(d.path()), None);
    }

    const CONFIG: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"46500\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1700000000\"\n\t\t\t\t\t}\n\t\t\t\t\t\"230410\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"PROTON_LOG=1 %command% -dx11\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

    fn value(text: &str, id: &str) -> Option<String> {
        crate::Vdf::parse(text)
            .path(&[
                "UserLocalConfigStore",
                "Software",
                "Valve",
                "Steam",
                "apps",
                id,
                "LaunchOptions",
            ])
            .and_then(crate::Vdf::str)
            .map(str::to_string)
    }

    #[test]
    fn replaces_an_existing_value_and_keeps_the_rest() {
        let (out, new) = edit(CONFIG, 230410, |old| {
            with_wrapper(old, "/usr/bin/ludrift-run")
        })
        .unwrap();
        assert_eq!(new, "PROTON_LOG=1 /usr/bin/ludrift-run %command% -dx11");
        assert_eq!(value(&out, "230410").as_deref(), Some(new.as_str()));
        assert_eq!(out.len() - CONFIG.len(), "/usr/bin/ludrift-run ".len());
        assert_eq!(value(&out, "46500"), None, "other games untouched");
    }

    #[test]
    fn adds_a_line_or_a_block() {
        let (out, _) = edit(CONFIG, 46500, |o| with_wrapper(o, "/x/ludrift-run")).unwrap();
        assert_eq!(
            value(&out, "46500").as_deref(),
            Some("/x/ludrift-run %command%")
        );
        let (out, _) = edit(CONFIG, 999, |o| with_wrapper(o, "/x/ludrift-run")).unwrap();
        assert_eq!(
            value(&out, "999").as_deref(),
            Some("/x/ludrift-run %command%")
        );
        assert_eq!(
            value(&out, "230410").as_deref(),
            Some("PROTON_LOG=1 %command% -dx11")
        );
    }

    #[test]
    fn wrapper_in_and_out() {
        let w = "/home/me/.local/bin/ludrift-run";
        assert_eq!(with_wrapper("", w), format!("{w} %command%"));
        assert_eq!(with_wrapper("-dx11", w), format!("{w} %command% -dx11"));
        assert_eq!(
            with_wrapper(&with_wrapper("", w), w),
            format!("{w} %command%"),
            "once only"
        );
        assert_eq!(
            without_wrapper(&with_wrapper("A=1 %command% -x", w), w),
            "A=1 %command% -x"
        );
        assert_eq!(without_wrapper(&with_wrapper("", w), w), "");
        assert_eq!(
            with_wrapper("", "/my games/ludrift-run"),
            "'/my games/ludrift-run' %command%"
        );
    }

    #[test]
    fn unchanged_options_change_nothing() {
        let (out, _) = edit(CONFIG, 230410, |old| old.to_string()).unwrap();
        assert_eq!(out, CONFIG);
    }
}
