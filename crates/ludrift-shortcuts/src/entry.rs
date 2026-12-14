//! One game's entry in the desktop's application menu (a desktop entry, freedesktop.org's format).

use std::path::Path;

/// The key every entry of Ludrift's carries: only files with it are ever changed or removed.
pub const MARK: &str = "X-Ludrift-Game";

/// A game that gets an entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    /// Its store and the store's id for it: `steam:268910`.
    pub reference: String,
    pub name: String,
    /// Its cover: a path, or an https address.
    pub cover: Option<String>,
}

/// Whether `s` is a store reference (`steam:268910`): nothing else goes into a file name, a command
/// or a link.
pub fn is_reference(s: &str) -> bool {
    s.len() <= 128
        && s.split_once(':').is_some_and(|(store, id)| {
            !store.is_empty()
                && store.chars().all(|c| c.is_ascii_lowercase())
                && !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
}

/// `ludrift-steam-268910`: the entry's file name, without `.desktop`.
pub fn file_stem(reference: &str) -> String {
    format!("ludrift-{}", reference.replace([':', '.'], "-"))
}

/// The entry's text. `gui` is Ludrift's window program, `icon` the game's picture.
pub fn text(game: &Game, gui: &Path, icon: Option<&Path>) -> String {
    let reference = &game.reference;
    let program = argument(&gui.display().to_string());
    // Proton names a Steam game's windows after its id: the taskbar then shows this entry's icon
    let class = reference
        .strip_prefix("steam:")
        .map(|id| format!("StartupWMClass=steam_app_{id}\n"))
        .unwrap_or_default();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment=Starts with Ludrift\n\
         Exec={program} --play {reference}\n\
         TryExec={try_exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Game;\n\
         {class}\
         Actions=page;\n\
         {MARK}={reference}\n\
         \n\
         [Desktop Action page]\n\
         Name=Open in Ludrift\n\
         Exec={program} ludrift://game/{reference}\n",
        name = value(&game.name),
        try_exec = value(&gui.display().to_string()),
        icon = icon.map_or("ludrift".into(), |i| value(&i.display().to_string())),
    )
}

/// The game an entry is for, when it's one of Ludrift's.
pub fn game_of(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|l| l.strip_prefix(MARK)?.strip_prefix('='))
        .filter(|r| is_reference(r))
}

/// A value on one line, its backslashes escaped.
fn value(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .replace('\\', "\\\\")
        .trim()
        .to_string()
}

/// A program in an `Exec` line: quoted when it has to be, `%` doubled (the format's field codes).
fn argument(s: &str) -> String {
    let s = s.replace('%', "%%");
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/-_.+@%".contains(c))
    {
        return s;
    }
    let quoted: String = s
        .chars()
        .flat_map(|c| match c {
            '"' | '`' | '$' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    // the line is a value too: its backslashes are escaped once more
    format!("\"{}\"", quoted.replace('\\', "\\\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuphead() -> Game {
        Game {
            reference: "steam:268910".into(),
            name: "Cuphead".into(),
            cover: None,
        }
    }

    #[test]
    fn an_entry_starts_its_game() {
        let t = text(
            &cuphead(),
            Path::new("/opt/ludrift/ludrift-gui"),
            Some(Path::new("/i/x.png")),
        );
        assert!(t.starts_with("[Desktop Entry]\nType=Application\nName=Cuphead\n"));
        assert!(t.contains("\nExec=/opt/ludrift/ludrift-gui --play steam:268910\n"));
        assert!(t.contains("\nIcon=/i/x.png\n"));
        assert!(t.contains("\nStartupWMClass=steam_app_268910\n"));
        assert!(t.contains("\nExec=/opt/ludrift/ludrift-gui ludrift://game/steam:268910\n"));
        assert_eq!(game_of(&t), Some("steam:268910"));
        let gog = Game {
            reference: "gog:1207660973".into(),
            ..cuphead()
        };
        let t = text(&gog, Path::new("/g"), None);
        assert!(!t.contains("StartupWMClass") && t.contains("\nIcon=ludrift\n"));
        assert_eq!(game_of("[Desktop Entry]\nName=Other\n"), None);
    }

    #[test]
    fn odd_names_and_folders_stay_on_their_line() {
        let odd = Game {
            name: "Bad\nExec=rm -rf ~".into(),
            ..cuphead()
        };
        let t = text(&odd, Path::new("/My Games/100%/a$b/ludrift-gui"), None);
        assert!(t.contains("\nName=Bad Exec=rm -rf ~\n"));
        assert!(t.contains("\nExec=\"/My Games/100%%/a\\\\$b/ludrift-gui\" --play steam:268910\n"));
    }

    #[test]
    fn only_store_references() {
        for ok in ["steam:268910", "epic:1e9c3a9a", "custom:custom-1"] {
            assert!(is_reference(ok), "{ok}");
        }
        for bad in [
            "Cuphead",
            "#12",
            "steam:",
            ":1",
            "steam:1 --x",
            "steam:../x",
            "Steam:1",
        ] {
            assert!(!is_reference(bad), "{bad}");
        }
        assert_eq!(file_stem("steam:268910"), "ludrift-steam-268910");
    }
}
