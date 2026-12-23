//! Installers made with Inno Setup (GOG's among them): what they offer is written in them.

use crate::{Choices, Kind, Language, Look, Part, PartKind, pe, plain_text};
use inno::Inno;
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
    let of_type = inno.type_entries().first().and_then(|t| t.name());
    let shown = shown_in(
        inno.components().iter().map(|c| (c.name(), c.languages())),
        &ids,
    );
    for (c, shown) in inno.components().iter().zip(shown) {
        let Some(id) = c.name() else { continue };
        let fixed = c.flags().bits() & component::FIXED != 0;
        let types = c.types().unwrap_or_default();
        let part = Part {
            id: format!("component:{id}"),
            kind: PartKind::Component,
            name: String::new(),
            languages: Vec::new(),
            level: c.level(),
            on: fixed || types.split_whitespace().any(|t| Some(t) == of_type),
            fixed,
            one_of: c.flags().bits() & component::EXCLUSIVE != 0,
            size_bytes: c.size(),
        };
        look.parts.extend(named(part, &shown, c.description()));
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
    Some(look)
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

/// The arguments for the user's choices. What's as the installer has it isn't told: it knows best
/// what goes with this Windows.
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
    if let Some(on) = &choices.parts {
        let now = |p: &Part| p.fixed || on.contains(&p.id);
        let of = |kind: PartKind| {
            let shown = look.parts.iter().filter(move |p| p.shows_in(language));
            shown.filter(move |p| p.kind == kind)
        };
        let bare = |p: &Part| p.id.split_once(':').map_or("", |(_, i)| i).to_string();
        if of(PartKind::Component).any(|p| now(p) != p.on) {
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
    fn only_changed_choices_are_told() {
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
        // a language it hasn't isn't told
        assert_eq!(told(Some(same), Some("fr")), ["/MERGETASKS=!desktopicon"]);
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
