//! What a file a game comes in is ([`look`]): a program that starts as it is, or an installer. The
//! usual kinds of installer can be run by themselves, with their questions asked by Ludrift instead:
//! Inno Setup, NSIS and Windows Installer packages (.msi). [`command`] tells how to run one, and
//! [`programs::find`] what to start once it's done.
//!
//! Nothing here runs or changes anything: files are only read.

mod inno_setup;
pub mod links;
mod msi_package;
mod nullsoft;
mod pe;
pub mod programs;
pub mod repack;

use serde::{Deserialize, Serialize};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

/// What kind of file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A program or script for Linux.
    Linux,
    /// A Windows program: the game itself.
    Windows,
    /// An installer made with Inno Setup.
    Inno,
    /// An installer made with NSIS.
    Nsis,
    /// A Windows Installer package.
    Msi,
    /// An installer of another make: it only installs through its own window.
    Installer,
}

impl Kind {
    pub fn installs(self) -> bool {
        !matches!(self, Kind::Linux | Kind::Windows)
    }

    /// It takes the folder to install to from its command line.
    pub fn takes_a_folder(self) -> bool {
        matches!(self, Kind::Inno | Kind::Nsis | Kind::Msi)
    }
}

/// A language an installer offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Language {
    pub id: String,
    pub name: String,
}

/// What a part of an installer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    /// Something to install.
    Component,
    /// Something to do besides.
    Task,
}

/// Something an installer lets the user choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    /// `component:main\help`, `task:codec`.
    pub id: String,
    pub kind: PartKind,
    pub name: String,
    /// The languages of the installer it shows in, by their ids; none: in all of them. One part has
    /// an entry for each name it goes by.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// How deep it is under the ones before it (0: at the top).
    pub level: u32,
    /// The installer turns it on by itself.
    pub on: bool,
    /// It stays as it is: the installer lets nobody change it.
    pub fixed: bool,
    /// Only one of those beside it can be on.
    pub one_of: bool,
    pub size_bytes: u64,
}

impl Part {
    fn shows_in(&self, language: Option<&String>) -> bool {
        self.languages.is_empty() || language.is_none_or(|l| self.languages.contains(l))
    }
}

/// What [`look`] sees in a file.
#[derive(Clone, Debug, Serialize)]
pub struct Look {
    pub file: PathBuf,
    pub kind: Kind,
    /// Ludrift can install it without its window.
    pub by_itself: bool,
    /// Its own script unpacks the game, on its window ([`repack`]).
    pub repack: bool,
    /// The game's name, as far as the file tells.
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// How much it takes once installed.
    pub size_bytes: Option<u64>,
    pub languages: Vec<Language>,
    /// The language offered first.
    pub language: Option<String>,
    pub parts: Vec<Part>,
    /// The license installing it accepts.
    pub license: Option<String>,
    /// What its shortcuts start, from the game's folder (`bin\\game.exe`): the game's programs.
    #[serde(skip)]
    pub starts: Vec<String>,
    /// The property of a Windows Installer package that takes the folder.
    #[serde(skip)]
    folder_property: Option<String>,
}

impl Look {
    fn new(file: &Path, kind: Kind, name: String) -> Look {
        Look {
            file: file.to_path_buf(),
            kind,
            by_itself: kind.takes_a_folder(),
            repack: false,
            name,
            publisher: None,
            version: None,
            size_bytes: None,
            languages: Vec::new(),
            language: None,
            parts: Vec::new(),
            license: None,
            starts: Vec::new(),
            folder_property: None,
        }
    }
}

/// What the user chose in an installer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub language: Option<String>,
    /// The ids of the parts that are on; none: as the installer has them.
    pub parts: Option<Vec<String>>,
}

/// What a file is. An error when it's nothing that starts or installs.
pub fn look(file: &Path) -> Result<Look, String> {
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    let mut f = std::fs::File::open(file).map_err(told)?;
    if !f.metadata().map_err(told)?.is_file() {
        return Err(format!("{} isn't a file.", file.display()));
    }
    let mut head = [0u8; 8];
    let n = f.read(&mut head).map_err(told)?;
    f.seek(SeekFrom::Start(0)).map_err(told)?;
    let head = &head[..n];
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if head.starts_with(b"MZ") {
        // SAFETY: read only; another program changing the file meanwhile gives wrong bytes, which
        // the readers take as a damaged file
        let map = unsafe { memmap2::Mmap::map(&f) }.map_err(told)?;
        return Ok(windows(file, &map));
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) && ext == "msi" {
        return msi_package::look(file);
    }
    if head.starts_with(b"\x7fELF") || head.starts_with(b"#!") || ext == "appimage" {
        return Ok(Look::new(file, Kind::Linux, clean_name(&stem(file))));
    }
    if ["bat", "cmd", "lnk"].contains(&ext.as_str()) {
        return Ok(Look::new(file, Kind::Windows, clean_name(&stem(file))));
    }
    Err(format!(
        "{} is neither a program nor an installer.",
        file.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// What a Windows program (.exe) is.
fn windows(file: &Path, bytes: &[u8]) -> Look {
    let info = pe::version_info(bytes);
    let named = info
        .product
        .clone()
        .or_else(|| info.description.clone())
        .map(|n| clean_name(&n))
        .filter(|n| !n.is_empty() && !is_installer_word(n) && !is_archive(&info));
    let from_file = clean_name(&stem(file));
    let mut look = if let Some(found) = inno_setup::look(file, bytes) {
        found
    } else if let Some(found) = nullsoft::look(file, bytes) {
        found
    } else if is_other_installer(file, bytes, &info) {
        Look::new(file, Kind::Installer, String::new())
    } else {
        // the game itself: its folder often has a better name than "game.exe"
        let mut l = Look::new(file, Kind::Windows, String::new());
        let folder = file.parent().and_then(Path::file_name);
        l.name = named.clone().unwrap_or_else(|| {
            match folder.map(|f| clean_name(&f.to_string_lossy())) {
                Some(f) if is_plain_word(&from_file) && !f.is_empty() => f,
                _ => from_file.clone(),
            }
        });
        l
    };
    if look.name.trim().is_empty() {
        look.name = named.unwrap_or(from_file);
    }
    if !is_archive(&info) {
        look.publisher = look.publisher.or(info.company);
        look.version = look.version.or(info.version);
    }
    look
}

/// Whether an unknown .exe is an installer: its make's mark, or what it calls itself.
fn is_other_installer(file: &Path, bytes: &[u8], info: &pe::VersionInfo) -> bool {
    if pe::has_section(bytes, ".wixburn") || is_archive(info) {
        return true;
    }
    let words = [
        Some(stem(file)),
        info.description.clone(),
        info.original_name.clone(),
        info.internal_name.clone(),
        info.product.clone(),
    ];
    words.into_iter().flatten().any(|w| is_installer_word(&w))
}

/// An archive that unpacks itself: what it says about itself is about the archiver.
fn is_archive(info: &pe::VersionInfo) -> bool {
    [&info.product, &info.description]
        .into_iter()
        .flatten()
        .any(|t| {
            let t = t.to_lowercase();
            t == "7-zip" || t.contains("sfx") || t.contains("self-extract")
        })
}

/// "Setup", "Install Doom", "doom_setup_1.2"; not "Uninstall".
fn is_installer_word(text: &str) -> bool {
    words(text).any(|w| {
        matches!(
            w.as_str(),
            "setup" | "install" | "installer" | "installation" | "installshield"
        )
    })
}

/// The words of a name, in lower case: split at anything that isn't a letter, and at a capital
/// after a small letter ("FishaoSetup").
fn words(text: &str) -> impl Iterator<Item = String> {
    let mut all = vec![String::new()];
    let mut small = false;
    for c in text.chars() {
        if !c.is_alphabetic() || (small && c.is_uppercase()) {
            all.push(String::new());
        }
        if c.is_alphabetic()
            && let Some(w) = all.last_mut()
        {
            w.extend(c.to_lowercase());
        }
        small = c.is_lowercase();
    }
    all.into_iter().filter(|w| !w.is_empty())
}

/// A file name that says nothing about the game.
fn is_plain_word(name: &str) -> bool {
    ["game", "launcher", "start", "main", "play", "launch", "run"]
        .contains(&name.to_lowercase().as_str())
}

fn stem(file: &Path) -> String {
    file.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// A name without what installers' names add: "setup_doom_1.2_(64bit)" → "doom", "Doom Setup" →
/// "Doom", "Doom version 1.2" → "Doom".
pub fn clean_name(name: &str) -> String {
    let spaced: String = name
        .chars()
        .map(|c| if c == '_' { ' ' } else { c })
        .filter(|c| !matches!(c, '®' | '™' | '©') && !c.is_control())
        .collect();
    let mut out: Vec<&str> = Vec::new();
    for word in spaced.split_whitespace() {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        let low = bare.to_lowercase();
        // what comes after a version is about the file ("1.2 (64bit) (55555)")
        let version = {
            let digits = low.strip_prefix('v').unwrap_or(&low);
            digits.contains('.')
                && digits.starts_with(|c: char| c.is_ascii_digit())
                && digits
                    .split('.')
                    .all(|p| p.chars().take(1).all(|c| c.is_ascii_digit()))
        };
        if !out.is_empty() && (version || low == "version" || word.starts_with("(64")) {
            break;
        }
        if matches!(
            low.as_str(),
            "setup" | "installer" | "install" | "x64" | "x86" | "win64" | "win32" | "64bit"
        ) {
            continue;
        }
        out.push(word);
    }
    let out = out.join(" ");
    let out = out.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | ',' | ':'));
    // "FishaoSetup-2.5.1": one word with all of it
    let lower = out.to_lowercase();
    for tail in ["setup", "installer", "-setup", "-installer"] {
        if let Some(i) = lower.find(tail)
            && i > 0
            && out.is_char_boundary(i)
            && lower.len() == out.len()
            && !lower[i + tail.len()..].starts_with(|c: char| c.is_alphabetic())
        {
            return out[..i].trim_end_matches(['-', '_', ' ', '.']).to_string();
        }
    }
    out.to_string()
}

/// How an installer is run: the program for Windows, and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// The installer itself, or `msiexec`.
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Where a repack's Setup writes what it does, on the prefix's own drive.
pub const SETUP_LOG: &str = "ludrift-setup.log";

/// How to run an installer, into `folder` (its path as Windows sees it): by itself with the user's
/// choices, or (`own_window`) with its own window, which then offers that folder. A repack's window
/// has the choices made too.
pub fn command(look: &Look, choices: &Choices, folder: &str, own_window: bool) -> Command {
    let own_window = own_window || !look.by_itself;
    let mut args = Vec::new();
    match look.kind {
        Kind::Inno => {
            if !own_window {
                // a repack's script draws on the window: it's there, on a screen nobody sees
                let silent = match look.repack {
                    true => "/SILENT",
                    false => "/VERYSILENT",
                };
                args.extend([silent, "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"].map(String::from));
                if look.repack {
                    args.push(format!("/LOG=C:\\{SETUP_LOG}"));
                }
            }
            if !own_window || look.repack {
                args.extend(inno_setup::choices(look, choices));
            }
            args.push(format!("/DIR={folder}"));
        }
        Kind::Nsis => {
            if !own_window {
                args.push("/S".into());
            }
            // the last one, and never in quotes: NSIS takes the rest of the line
            args.push(format!("/D={folder}"));
        }
        Kind::Msi => {
            args.extend(["/i".to_string(), windows_path(&look.file)]);
            if let Some(p) = &look.folder_property {
                args.push(format!("{p}={folder}"));
            }
            if !own_window {
                args.extend(["/qn", "/norestart"].map(String::from));
            }
            return Command {
                program: "msiexec".into(),
                args,
            };
        }
        Kind::Installer | Kind::Linux | Kind::Windows => {}
    }
    Command {
        program: look.file.clone(),
        args,
    }
}

/// A path as Windows programs see it: Wine's Z: is the whole system.
pub fn windows_path(p: &Path) -> String {
    format!("Z:{}", p.display().to_string().replace('/', "\\"))
}

/// A license as plain text: many are RTF.
fn plain_text(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').trim();
    if !text.starts_with("{\\rtf") {
        return text.replace("\r\n", "\n");
    }
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    // whether each open group is text (fonts, colours and styles aren't)
    let mut groups = vec![true];
    while let Some(c) = chars.next() {
        let shown = groups.last().copied().unwrap_or(true);
        match c {
            '{' => groups.push(shown),
            '}' => {
                groups.pop();
            }
            '\r' | '\n' => {}
            '\\' => match chars.next() {
                Some('\'') => {
                    let hex: String = chars.by_ref().take(2).collect();
                    if let (true, Ok(b)) = (shown, u8::from_str_radix(&hex, 16)) {
                        // Windows-1252, near enough to Latin-1
                        out.push(match b {
                            0x91 | 0x92 => '’',
                            0x93 | 0x94 => '"',
                            0x96 | 0x97 => '–',
                            b => b as char,
                        });
                    }
                }
                Some('*') => {
                    if let Some(g) = groups.last_mut() {
                        *g = false;
                    }
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    let mut word = String::from(c);
                    while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
                        word.push(c);
                    }
                    let mut number = String::new();
                    while let Some(c) = chars.next_if(|c| c.is_ascii_digit() || *c == '-') {
                        number.push(c);
                    }
                    chars.next_if_eq(&' ');
                    match word.as_str() {
                        "par" | "line" | "sect" | "page" if shown => out.push('\n'),
                        "tab" if shown => out.push(' '),
                        "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header"
                        | "footer" | "listtable" | "listoverridetable" => {
                            if let Some(g) = groups.last_mut() {
                                *g = false;
                            }
                        }
                        "u" => {
                            let code = number.parse::<i32>().unwrap_or(0);
                            let code = if code < 0 { code + 65536 } else { code };
                            if let (true, Some(c)) = (shown, char::from_u32(code as u32)) {
                                out.push(c);
                            }
                            // the letter for readers without Unicode
                            if chars.next_if_eq(&'?').is_none() && chars.peek() == Some(&'\\') {
                                let mut ahead = chars.clone();
                                ahead.next();
                                if ahead.next() == Some('\'') {
                                    for _ in 0..4 {
                                        chars.next();
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some(c @ ('\\' | '{' | '}')) if shown => out.push(c),
                Some('~') if shown => out.push(' '),
                _ => {}
            },
            c if shown => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_what_installers_add() {
        for (from, to) in [
            ("setup_doom_1.2_(64bit)_(55555)", "doom"),
            ("Doom Setup", "Doom"),
            ("Doom version 1.2", "Doom"),
            ("FishaoSetup-2.5.1", "Fishao"),
            ("Charpick-Setup", "Charpick"),
            ("Half-Life 2", "Half-Life 2"),
            ("S.T.A.L.K.E.R.", "S.T.A.L.K.E.R."),
            ("Portal® 2", "Portal 2"),
            ("Setup", ""),
            ("Civilization V", "Civilization V"),
        ] {
            assert_eq!(clean_name(from), to, "{from}");
        }
    }

    #[test]
    fn installers_are_told_by_their_words() {
        for yes in ["Setup", "doom_setup_1.2", "FishaoSetup", "Install Doom"] {
            assert!(is_installer_word(yes), "{yes}");
        }
        for no in ["Uninstall", "Doom", "unins000", "Setups", "Installed"] {
            assert!(!is_installer_word(no), "{no}");
        }
    }

    #[test]
    fn files_are_told_apart() {
        let d = tempfile::tempdir().unwrap();
        let put = |name: &str, bytes: &[u8]| {
            let p = d.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let l = look(&put("Doom.sh", b"#!/bin/sh\n")).unwrap();
        assert_eq!((l.kind, l.name.as_str()), (Kind::Linux, "Doom"));
        assert_eq!(
            look(&put("a/Doom", b"\x7fELF....")).unwrap().kind,
            Kind::Linux
        );
        // a program that says nothing about itself has its folder's name
        let l = look(&put("Cave Story/Game.exe", b"MZ")).unwrap();
        assert_eq!((l.kind, l.name.as_str()), (Kind::Windows, "Cave Story"));
        let l = look(&put("setup_cave_story_1.0.exe", b"MZ")).unwrap();
        assert_eq!((l.kind, l.by_itself), (Kind::Installer, false));
        assert_eq!(l.name, "cave story");
        assert!(look(&put("notes.txt", b"hello")).is_err());
        assert!(look(d.path()).is_err());
        assert!(look(&d.path().join("gone.exe")).is_err());
    }

    #[test]
    fn installers_get_the_folder_their_own_way() {
        let mut l = Look::new(Path::new("/dl/My Game.exe"), Kind::Nsis, "x".into());
        let run = |l: &Look, own| command(l, &Choices::default(), "Z:\\g\\X", own);
        assert_eq!(run(&l, false).args, ["/S", "/D=Z:\\g\\X"]);
        assert_eq!(run(&l, true).args, ["/D=Z:\\g\\X"]);
        l.kind = Kind::Inno;
        assert_eq!(run(&l, true).args, ["/DIR=Z:\\g\\X"]);
        assert_eq!(run(&l, false).args.last().unwrap(), "/DIR=Z:\\g\\X");
        assert_eq!(run(&l, false).args[0], "/VERYSILENT");
        // a repack's own window has the choices made; by itself it has a window nobody sees
        l.repack = true;
        let choices = ["/MERGETASKS=!desktopicon", "/DIR=Z:\\g\\X"];
        assert_eq!(run(&l, true).args, choices);
        let args = run(&l, false).args;
        assert_eq!(args[0], "/SILENT");
        assert_eq!(args[4], "/LOG=C:\\ludrift-setup.log");
        assert_eq!(args[5..], choices);
        l.repack = false;
        l.kind = Kind::Msi;
        l.folder_property = Some("INSTALLDIR".into());
        let c = run(&l, false);
        assert_eq!(c.program, Path::new("msiexec"));
        assert_eq!(
            c.args,
            [
                "/i",
                "Z:\\dl\\My Game.exe",
                "INSTALLDIR=Z:\\g\\X",
                "/qn",
                "/norestart"
            ]
        );
        l.kind = Kind::Installer;
        assert!(run(&l, false).args.is_empty());
    }

    #[test]
    fn licenses_are_plain_text() {
        let rtf = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator Word;}\f0\fs20 You \b may\b0  play.\par It\'92s yours \{really\}.\u8364?}";
        assert_eq!(plain_text(rtf), "You may play.\nIt’s yours {really}.€");
        assert_eq!(plain_text("One\r\nTwo\r\n"), "One\nTwo");
    }
}
