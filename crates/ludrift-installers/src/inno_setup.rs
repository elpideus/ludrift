//! Installers made with Inno Setup (GOG's among them): what they offer is written in them.

use crate::{Choices, Kind, Language, Look, Part, PartKind, pe, plain_text, programs, repack};
use inno::Inno;
use inno::entry::RunFlags;
use inno::header::HeaderFlags;
use std::collections::BTreeSet;
use std::path::Path;

/// What every Inno Setup installer carries, before its version.
const MARK: &[u8] = b"Inno Setup Setup Data (";

/// Inno's marks on a component and on a task, as they're written (`inno` keeps their names to itself).
mod component {
    pub const FIXED: u8 = 1;
    pub const EXCLUSIVE: u8 = 1 << 3;
}
mod task {
    pub const EXCLUSIVE: u8 = 1;
    pub const UNCHECKED: u8 = 1 << 1;
}

/// `None`: it isn't one. One of a version too new to read still installs by itself, without
/// choices.
pub fn look(file: &Path, bytes: &[u8]) -> Option<Look> {
    let inno = match Inno::open(file) {
        Ok(i) => i,
        Err(_) => {
            pe::find(bytes, MARK)?;
            return Some(Look::new(file, Kind::Inno, String::new()));
        }
    };
    let header = inno.header();
    let mut look = Look::new(file, Kind::Inno, String::new());
    // one that asks for a password is asked in its own window
    look.by_itself = !header.flags.contains(HeaderFlags::PASSWORD);
    let files = inno.file_entries().iter();
    if repack::is_one(files.filter_map(|f| f.destination())) {
        look.repack = true;
    }
    let offered = inno.run_entries().iter();
    look.starts = starts(
        inno.icon_entries()
            .iter()
            .filter_map(|i| i.filename())
            .chain(
                offered
                    .filter(|r| r.options().contains(RunFlags::POST_INSTALL))
                    .filter_map(|r| r.name()),
            ),
    );
    look.languages = inno
        .languages()
        .iter()
        .map(|l| Language {
            id: l.name().to_string(),
            name: language_name(l.language_name()),
        })
        .collect();
    let first = preferred(
        &inno
            .languages()
            .iter()
            .map(|l| l.id() as u16)
            .collect::<Vec<_>>(),
        &std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_default(),
    );
    look.language = look.languages.get(first).map(|l| l.id.clone());
    let text_in = |language: usize, t: Option<&str>| {
        fill_in(t?, &|name| {
            // the language's own words, else those of every language
            [language as i32, -1].into_iter().find_map(|l| {
                inno.message_entries()
                    .iter()
                    .find(|m| m.language_index() == l && m.name() == Some(name))
                    .and_then(|m| m.value())
                    .map(str::to_string)
            })
        })
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
    };
    let text = |t: Option<&str>| text_in(first, t);
    look.name = text(header.app_name())
        .or_else(|| text(header.app_versioned_name()))
        .map(|n| crate::clean_name(&n))
        .unwrap_or_default();
    look.publisher = text(header.app_publisher());
    look.version = text(header.app_version());
    look.license = header
        .license_text()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| Some(inno.languages().get(first)?.license_text()))
        .map(plain_text)
        .filter(|t| !t.is_empty());
    look.size_bytes = size(&inno);

    // a part once for each name it has, with the languages that call it so
    let ids: Vec<String> = look.languages.iter().map(|l| l.id.clone()).collect();
    let every = ids.len();
    let named = |part: Part, shown: &[usize], description: Option<&str>| {
        let mut names: Vec<(String, Vec<String>)> = Vec::new();
        for l in shown {
            let Some(name) = text_in(*l, description) else {
                continue;
            };
            let id = ids.get(*l).cloned();
            match names.iter_mut().find(|(n, _)| *n == name) {
                Some((_, languages)) => languages.extend(id),
                None => names.push((name, id.into_iter().collect())),
            }
        }
        names.into_iter().map(move |(name, languages)| Part {
            name,
            languages: if languages.len() == every {
                Vec::new()
            } else {
                languages
            },
            ..part.clone()
        })
    };
    // the kinds of install it offers: Setup starts from the first, and goes over to the custom one
    // once it's told what to install. Without a custom one nothing of it can be chosen.
    let types = inno.type_entries();
    let type_in = |language: Option<&usize>, custom: bool| {
        let language = language
            .and_then(|l| ids.get(*l))
            .map_or("", String::as_str);
        types
            .iter()
            .filter(|t| t.is_custom() || !custom)
            .find(|t| is_for(t.languages().unwrap_or_default(), language))
            .and_then(|t| t.name())
    };
    let components: &[_] = if types.is_empty() || types.iter().any(|t| t.is_custom()) {
        inno.components()
    } else {
        &[]
    };
    let shown = shown_in(components.iter().map(|c| (c.name(), c.languages())), &ids);
    let ticks = ticks(
        &components
            .iter()
            .zip(&shown)
            .map(|(c, shown)| {
                let language = shown.iter().find(|l| **l == first).or(shown.first());
                let fixed = c.flags().bits() & component::FIXED != 0;
                Tick {
                    name: c.name().unwrap_or_default().to_lowercase(),
                    shown,
                    on: type_in(language, fixed)
                        .is_some_and(|t| is_of_type(c.types().unwrap_or_default(), t)),
                    bare: !c.used(),
                }
            })
            .collect::<Vec<_>>(),
    );
    for ((c, shown), on) in components.iter().zip(&shown).zip(ticks) {
        let Some(id) = c.name() else { continue };
        let part = Part {
            id: format!("component:{id}"),
            kind: PartKind::Component,
            name: String::new(),
            languages: Vec::new(),
            level: c.level(),
            on,
            fixed: c.flags().bits() & component::FIXED != 0,
            one_of: c.flags().bits() & component::EXCLUSIVE != 0,
            size_bytes: c.size(),
        };
        look.parts.extend(named(part, shown, c.description()));
    }
    let shown = shown_in(inno.tasks().iter().map(|t| (t.name(), t.languages())), &ids);
    for (t, shown) in inno.tasks().iter().zip(shown) {
        let Some(id) = t.name() else { continue };
        let part = Part {
            id: format!("task:{id}"),
            kind: PartKind::Task,
            name: String::new(),
            languages: Vec::new(),
            level: t.level(),
            on: t.flags().bits() & task::UNCHECKED == 0,
            fixed: false,
            one_of: t.flags().bits() & task::EXCLUSIVE != 0,
            size_bytes: 0,
        };
        look.parts.extend(named(part, &shown, t.description()));
    }
    // Ludrift makes the shortcuts: icons in a prefix are seen by nobody
    look.parts
        .retain(|p| !(p.kind == PartKind::Task && is_shortcut(&p.id)));
    if look.repack {
        look.parts
            .retain(|p| p.fixed || !repack::is_runtime(&p.name));
    }
    Some(look)
}

/// Whether a component is of a type: its types are written with commas between them.
fn is_of_type(types: &str, wanted: &str) -> bool {
    types
        .split(|c: char| c == ',' || c.is_whitespace())
        .any(|t| t.eq_ignore_ascii_case(wanted))
}

/// A component as Setup first ticks it.
struct Tick<'a> {
    /// In lower case; `main\\help` is under `main`.
    name: String,
    /// The places of the languages it shows in.
    shown: &'a [usize],
    /// The type of the install has it.
    on: bool,
    /// It has nothing of its own to install, only what's under it.
    bare: bool,
}

/// Which components are on, as Setup's list has them: one with something on under it is on too, and
/// one with nothing of its own goes off when all that's under it is off.
fn ticks(all: &[Tick]) -> Vec<bool> {
    let mut on: Vec<bool> = all.iter().map(|t| t.on).collect();
    for (n, t) in all.iter().enumerate().rev() {
        let mut under = all.iter().zip(&on).filter(|(u, _)| {
            u.name.rsplit_once('\\').is_some_and(|(p, _)| p == t.name)
                && (u.shown.iter().any(|l| t.shown.contains(l)))
        });
        let some = under.clone().next().is_some();
        let now = under.any(|(_, on)| *on) || (t.on && !(some && t.bare));
        on[n] = now;
    }
    on
}

/// For each part (its name, and the languages it's for as the installer writes them), the places of
/// the languages it shows in. One under another (`main\\help`) shows only where that one does.
fn shown_in<'a>(
    parts: impl Iterator<Item = (Option<&'a str>, Option<&'a str>)>,
    languages: &[String],
) -> Vec<Vec<usize>> {
    let mut there: Vec<BTreeSet<String>> = vec![BTreeSet::new(); languages.len().max(1)];
    parts
        .map(|(name, wanted)| {
            let name = name.unwrap_or_default().to_lowercase();
            let mut shown = Vec::new();
            for (n, there) in there.iter_mut().enumerate() {
                let under = name
                    .rsplit_once('\\')
                    .is_none_or(|(p, _)| there.contains(p));
                let language = languages.get(n).map_or("", String::as_str);
                if under && is_for(wanted.unwrap_or_default(), language) {
                    there.insert(name.clone());
                    shown.push(n);
                }
            }
            shown
        })
        .collect()
}

/// Whether what an installer says of an entry's languages takes this one in: `en`, `en french`,
/// `not (en or french)`. What can't be read takes in all of them.
fn is_for(wanted: &str, language: &str) -> bool {
    /// Any of the terms: `or` between them may be left out.
    fn any(words: &mut std::iter::Peekable<std::vec::IntoIter<String>>, l: &str) -> Option<bool> {
        let mut yes = all(words, l)?;
        while let Some(w) = words.peek() {
            match w.as_str() {
                ")" => break,
                "or" => drop(words.next()),
                _ => {}
            }
            yes |= all(words, l)?;
        }
        Some(yes)
    }
    fn all(words: &mut std::iter::Peekable<std::vec::IntoIter<String>>, l: &str) -> Option<bool> {
        let mut yes = one(words, l)?;
        while words.next_if(|w| w == "and").is_some() {
            yes &= one(words, l)?;
        }
        Some(yes)
    }
    fn one(words: &mut std::iter::Peekable<std::vec::IntoIter<String>>, l: &str) -> Option<bool> {
        match words.next()?.as_str() {
            "not" => Some(!one(words, l)?),
            "(" => {
                let yes = any(words, l)?;
                words.next_if(|w| w == ")").map(|_| yes)
            }
            ")" | "and" | "or" => None,
            name => Some(name == l),
        }
    }
    let words: Vec<String> = wanted
        .to_lowercase()
        .replace('(', " ( ")
        .replace(')', " ) ")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut words = words.into_iter().peekable();
    match any(&mut words, &language.to_lowercase()) {
        Some(yes) if words.peek().is_none() => yes,
        _ => true,
    }
}

/// The game's programs among what an installer's shortcuts and last page start (`{app}\\game.exe`),
/// from the game's folder, in its order.
fn starts<'a>(all: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for t in all {
        let t = t.trim_matches('"').replace('/', "\\");
        let inside = t
            .get(..6)
            .filter(|s| s.eq_ignore_ascii_case("{app}\\"))
            .map(|_| t[6..].trim_start_matches('\\'));
        let Some(rest) = inside.filter(|r| {
            r.to_lowercase().ends_with(".exe") && !r.contains('{') && !programs::is_extra(r)
        }) else {
            continue;
        };
        if !found.iter().any(|f| f.eq_ignore_ascii_case(rest)) {
            found.push(rest.to_string());
        }
    }
    found
}

fn is_shortcut(id: &str) -> bool {
    let id = id.to_lowercase();
    ["desktop", "quicklaunch", "startmenu"]
        .iter()
        .any(|w| id.contains(w))
}

/// The bytes it installs: its files' sizes. Those it only unpacks to work with don't count, unless
/// it's most of it (GOG's put the game together from pieces).
fn size(inno: &Inno<std::io::BufReader<std::fs::File>>) -> Option<u64> {
    let (mut own, mut passing) = (0u64, 0u64);
    let mut seen = BTreeSet::new();
    for f in inno.file_entries() {
        let bytes = match inno.file_locations().get(f.location() as usize) {
            Some(l) if seen.insert(f.location()) => l.uncompressed_size(),
            Some(_) => 0,
            None => f.external_size(),
        };
        let to = f.destination().unwrap_or_default().to_lowercase();
        if to.starts_with("{tmp}") {
            passing = passing.saturating_add(bytes);
        } else {
            own = own.saturating_add(bytes);
        }
    }
    let files = if own.saturating_mul(4) < passing {
        passing
    } else {
        own
    };
    let told = inno
        .header()
        .uninstall_display_size()
        .max(inno.header().extra_disk_space_required());
    Some(files.max(told)).filter(|n| *n > 0)
}

/// "Fran<00E7>ais" → "Français": older versions write letters as codes.
fn language_name(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let code = rest
            .get(i + 1..i + 5)
            .filter(|_| rest[i..].find('>') == Some(5));
        match code.and_then(|c| char::from_u32(u32::from_str_radix(c, 16).ok()?)) {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 6..];
            }
            None => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The language offered first: the system's (`it_IT.UTF-8`), else English, else the first. `ids`
/// are Windows's language numbers.
fn preferred(ids: &[u16], system: &str) -> usize {
    const KNOWN: [(&str, u16); 26] = [
        ("ar", 0x01),
        ("bg", 0x02),
        ("ca", 0x03),
        ("zh", 0x04),
        ("cs", 0x05),
        ("da", 0x06),
        ("de", 0x07),
        ("el", 0x08),
        ("en", 0x09),
        ("es", 0x0a),
        ("fi", 0x0b),
        ("fr", 0x0c),
        ("he", 0x0d),
        ("hu", 0x0e),
        ("it", 0x10),
        ("ja", 0x11),
        ("ko", 0x12),
        ("nl", 0x13),
        ("nb", 0x14),
        ("pl", 0x15),
        ("pt", 0x16),
        ("ro", 0x18),
        ("ru", 0x19),
        ("sv", 0x1d),
        ("tr", 0x1f),
        ("uk", 0x22),
    ];
    let code = system.get(..2).unwrap_or_default();
    // the lower ten bits are the language, the rest its country
    let place = |n: u16| ids.iter().position(|id| id & 0x3ff == n);
    KNOWN
        .iter()
        .find(|(c, _)| *c == code)
        .and_then(|(_, n)| place(*n))
        .or_else(|| place(0x09))
        .unwrap_or(0)
}

/// A text with Inno's constants: `{cm:Name}` is one of its messages (`{cm:Name,Doom}` with "Doom"
/// in place of %1), `{{` a bracket. `None` when it has one only the running installer knows.
fn fill_in(text: &str, message: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('{') {
            out.push('{');
            rest = r;
            continue;
        }
        let end = rest.find('}')?;
        let mut parts = rest[..end].strip_prefix("cm:")?.split(',');
        let mut found = message(parts.next()?.trim())?;
        for (n, with) in parts.enumerate() {
            found = found.replace(&format!("%{}", n + 1), with.trim());
        }
        out.push_str(&found);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    // Windows's mark for the letter to press
    Some(
        out.replace("%n", " ")
            .replace("&&", "\0")
            .replace('&', "")
            .replace('\0', "&"),
    )
}

/// The arguments for the user's choices. Once the user has chosen, what to install is told in full:
/// just what was ticked is installed. Of the tasks only those changed are told.
pub fn choices(look: &Look, choices: &Choices) -> Vec<String> {
    let mut args = Vec::new();
    let language = choices
        .language
        .as_ref()
        .or(look.language.as_ref())
        .filter(|l| look.languages.iter().any(|x| x.id == **l));
    if let Some(l) = language {
        args.push(format!("/LANG={l}"));
    }
    // no icon on a desktop nobody sees
    let mut tasks = vec!["!desktopicon".to_string()];
    // a repack's own choice has runtimes that aren't shown, as they're there already
    let usual = look.repack.then(|| {
        let on = look.parts.iter().filter(|p| p.on);
        on.map(|p| p.id.clone()).collect()
    });
    if let Some(on) = choices.parts.as_ref().or(usual.as_ref()) {
        let now = |p: &Part| if p.fixed { p.on } else { on.contains(&p.id) };
        let of = |kind: PartKind| {
            let shown = look.parts.iter().filter(move |p| p.shows_in(language));
            shown.filter(move |p| p.kind == kind)
        };
        let bare = |p: &Part| p.id.split_once(':').map_or("", |(_, i)| i).to_string();
        if of(PartKind::Component).next().is_some() {
            let list: Vec<_> = of(PartKind::Component)
                .filter(|p| now(p))
                .map(bare)
                .collect();
            args.push(format!("/COMPONENTS={}", list.join(",")));
        }
        tasks.extend(
            of(PartKind::Task)
                .filter(|p| now(p) != p.on)
                .map(|p| format!("{}{}", if now(p) { "" } else { "!" }, bare(p))),
        );
    }
    args.push(format!("/MERGETASKS={}", tasks.join(",")));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_filled_in() {
        let m = |n: &str| match n {
            "Icon" => Some("Create a &desktop icon".to_string()),
            "Run" => Some("Run %1".to_string()),
            _ => None,
        };
        assert_eq!(
            fill_in("{cm:Icon}", &m).as_deref(),
            Some("Create a desktop icon")
        );
        assert_eq!(fill_in("{cm:Run,Doom}!", &m).as_deref(), Some("Run Doom!"));
        assert_eq!(fill_in("a {{b} && c", &m).as_deref(), Some("a {b} & c"));
        assert_eq!(fill_in("{code:GetName}", &m), None);
        assert_eq!(fill_in("{cm:Gone}", &m), None);
        assert_eq!(language_name("Fran<00E7>ais <x>"), "Français <x>");
    }

    #[test]
    fn the_systems_language_comes_first() {
        // German, American English, Italian
        let ids = [0x407, 0x409, 0x410];
        assert_eq!(preferred(&ids, "it_IT.UTF-8"), 2);
        assert_eq!(preferred(&ids, "sv_SE.UTF-8"), 1);
        assert_eq!(preferred(&[0x407], "C"), 0);
        assert_eq!(preferred(&[], ""), 0);
    }

    #[test]
    fn parts_show_in_their_languages() {
        for (wanted, en, fr, ru) in [
            ("", true, true, true),
            ("EN", true, false, false),
            ("en french", true, true, false),
            ("en or french", true, true, false),
            ("not russian", true, true, false),
            ("not (en or french)", false, false, true),
            ("not en and not french", false, false, true),
            // not to be read: it shows
            ("en or (", true, true, true),
        ] {
            let told = ["en", "french", "russian"].map(|l| is_for(wanted, l));
            assert_eq!(told, [en, fr, ru], "{wanted}");
        }
        let ids = ["en".to_string(), "russian".to_string()];
        let parts = [
            (Some("Main"), Some("russian")),
            (Some("main"), Some("en")),
            (Some("extra"), Some("en")),
            // under one that's in both, and one that's in English alone
            (Some("main\\maps"), None),
            (Some("extra\\art"), None),
        ];
        assert_eq!(
            shown_in(parts.into_iter(), &ids),
            [vec![1], vec![0], vec![0], vec![0, 1], vec![0]]
        );
        // an installer without languages
        assert_eq!(shown_in([(Some("a"), None)].into_iter(), &[]), [vec![0]]);
    }

    #[test]
    fn parts_are_ticked_as_setup_does() {
        assert!(is_of_type("full,custom", "custom"));
        assert!(is_of_type("full compact", "Full"));
        assert!(!is_of_type("full,custom", "cust"));
        assert!(!is_of_type("", "full"));
        let tick = |name: &str, shown: &'static [usize], on, bare| Tick {
            name: name.into(),
            shown,
            on,
            bare,
        };
        let all = [
            // on for what's under it
            tick("game", &[0, 1], false, false),
            tick("game\\maps", &[0, 1], false, false),
            tick("game\\maps\\big", &[0, 1], true, false),
            // nothing of its own, and nothing on under it
            tick("extras", &[0, 1], true, true),
            tick("extras\\art", &[0, 1], false, false),
            // nothing under it: it's as its type has it
            tick("directx", &[0, 1], true, true),
            // what's under it is of another language
            tick("voices", &[0], false, false),
            tick("voices", &[1], false, false),
            tick("voices\\ru", &[1], true, false),
        ];
        assert_eq!(
            ticks(&all),
            [true, true, true, false, false, true, false, true, true]
        );
    }

    #[test]
    fn only_the_languages_parts_are_told() {
        let mut l = Look::new(Path::new("/x.exe"), Kind::Inno, "X".into());
        l.languages = ["en", "ru"]
            .map(|i| Language {
                id: i.into(),
                name: i.into(),
            })
            .into();
        l.language = Some("en".into());
        l.parts = [("a", "ru"), ("a", "en"), ("b", "ru")]
            .map(|(id, language)| Part {
                id: format!("component:{id}"),
                kind: PartKind::Component,
                name: id.into(),
                languages: vec![language.into()],
                level: 0,
                on: false,
                fixed: false,
                one_of: false,
                size_bytes: 0,
            })
            .into();
        let told = |language: &str| {
            let parts = Some(vec!["component:a".into(), "component:b".into()]);
            choices(
                &l,
                &Choices {
                    language: Some(language.into()),
                    parts,
                },
            )[1]
            .clone()
        };
        assert_eq!(told("en"), "/COMPONENTS=a");
        assert_eq!(told("ru"), "/COMPONENTS=a,b");
    }

    #[test]
    fn shortcuts_tell_the_games_programs() {
        let all = [
            "{app}\\bf1.exe",
            "{app}\\BF1.exe",
            "\"{app}/bin\\editor.exe\"",
            "{app}\\unins000.exe",
            "{app}\\_Redist\\QuickSFV.exe",
            "{app}\\_Redist\\check.exe",
            "{app}\\manual.pdf",
            "{app}\\{code:Which}.exe",
            "{sys}\\cmd.exe",
            "http://example.com",
            "",
        ];
        assert_eq!(starts(all.into_iter()), ["bf1.exe", "bin\\editor.exe"]);
    }

    #[test]
    fn choices_are_told() {
        let mut l = Look::new(Path::new("/x.exe"), Kind::Inno, "X".into());
        let part = |id: &str, kind, on, fixed| Part {
            id: id.into(),
            kind,
            name: id.into(),
            languages: Vec::new(),
            level: 0,
            on,
            fixed,
            one_of: false,
            size_bytes: 0,
        };
        l.parts = vec![
            part("component:main", PartKind::Component, true, true),
            part("component:main\\maps", PartKind::Component, true, false),
            part("component:music", PartKind::Component, false, false),
            part("task:codec", PartKind::Task, true, false),
            part("task:dx", PartKind::Task, false, false),
        ];
        l.languages = vec![Language {
            id: "it".into(),
            name: "Italiano".into(),
        }];
        l.language = Some("it".into());
        let told = |parts: Option<Vec<&str>>, language: Option<&str>| {
            choices(
                &l,
                &Choices {
                    language: language.map(str::to_string),
                    parts: parts.map(|p| p.into_iter().map(str::to_string).collect()),
                },
            )
        };
        assert_eq!(told(None, None), ["/LANG=it", "/MERGETASKS=!desktopicon"]);
        let same = vec!["component:main", "component:main\\maps", "task:codec"];
        // what's ticked is told even when it's as the installer has it; a language it hasn't isn't
        assert_eq!(
            told(Some(same), Some("fr")),
            ["/COMPONENTS=main,main\\maps", "/MERGETASKS=!desktopicon"]
        );
        assert_eq!(
            told(Some(vec!["component:music", "task:dx"]), None),
            [
                "/LANG=it",
                "/COMPONENTS=main,music",
                "/MERGETASKS=!desktopicon,!codec,dx"
            ]
        );
    }
}
