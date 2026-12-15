//! The window's words in the user's language (SPEC.md section 7: translations through Fluent).
//!
//! Each language has its folder of Fluent files, `locales/<language>/*.ftl`, one per part of the
//! window (`jobs.ftl`…), built into the program. Code asks for a message by its id: [`t`] for plain
//! words, [`tf`] for words with values in them. What a language lacks comes in English.
//!
//! The language: the one picked in Settings (`window.toml`), else the desktop's, else English.
//!
//! Messages are ids in kebab case, starting with their file's name (`jobs-installing`). The words
//! follow Ludrift's voice: short and quiet, the exact problem, no filler.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The languages there are: code and own name, English first.
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("it", "Italiano")];

type Bundle = FluentBundle<FluentResource>;

/// Each language's messages.
static BUNDLES: LazyLock<HashMap<&'static str, Bundle>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for (code, _) in LANGUAGES {
        let id: unic_langid::LanguageIdentifier = code.parse().expect("a language code");
        let mut bundle = Bundle::new_concurrent(vec![id]);
        // no invisible direction marks around values: these languages all read left to right
        bundle.set_use_isolating(false);
        for (_, text) in FILES.iter().filter(|(c, _)| *c == code) {
            match FluentResource::try_new(text.to_string()) {
                Ok(r) => {
                    if let Err(e) = bundle.add_resource(r) {
                        log::warn!("translations ({code}): {e:?}");
                    }
                }
                Err((r, e)) => {
                    log::warn!("translations ({code}): {e:?}");
                    let _ = bundle.add_resource(r);
                }
            }
        }
        out.insert(code, bundle);
    }
    out
});

/// The language in use (its code).
static LANGUAGE: RwLock<&'static str> = RwLock::new("en");
/// Plain messages already put in words, per language: they're given out as `&'static str`.
static WORDS: LazyLock<RwLock<HashMap<(&'static str, &'static str), &'static str>>> =
    LazyLock::new(Default::default);

/// The language in use.
pub fn language() -> &'static str {
    *LANGUAGE.read().unwrap_or_else(|e| e.into_inner())
}

/// Uses a language, by its code; `None`: the desktop's (English when Ludrift doesn't speak it).
pub fn set_language(code: Option<&str>) {
    let found = pick(
        code.map(str::to_string)
            .or_else(desktop_language)
            .as_deref(),
    );
    *LANGUAGE.write().unwrap_or_else(|e| e.into_inner()) = found;
}

/// The language Ludrift speaks for a wanted one (`it_IT.UTF-8`, `it`…): English when it speaks none.
fn pick(wanted: Option<&str>) -> &'static str {
    wanted
        .and_then(|w| {
            let w = w.split(['-', '_', '.']).next().unwrap_or(w).to_lowercase();
            LANGUAGES.iter().find(|(c, _)| *c == w)
        })
        .map_or("en", |(c, _)| *c)
}

/// The desktop's language: `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, then `LANG`.
fn desktop_language() -> Option<String> {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|v| v.split(':').next().unwrap_or_default().to_string())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
}

/// A message, in a language's words; `None` when that language lacks it.
fn words(code: &str, id: &str, args: Option<&FluentArgs>) -> Option<String> {
    let bundle = BUNDLES.get(code)?;
    let pattern = bundle.get_message(id)?.value()?;
    let mut errors = Vec::new();
    let text = bundle.format_pattern(pattern, args, &mut errors);
    if !errors.is_empty() {
        log::warn!("translation {id} ({code}): {errors:?}");
    }
    Some(text.into_owned())
}

/// A plain message (no values in it), in the user's language.
pub fn t(id: &'static str) -> &'static str {
    let code = language();
    if let Some(w) = WORDS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(code, id))
    {
        return w;
    }
    let text = words(code, id, None)
        .or_else(|| words("en", id, None))
        .unwrap_or_else(|| id.to_string());
    // a few hundred messages at most, once per language
    let text: &'static str = Box::leak(text.into_boxed_str());
    WORDS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert((code, id), text);
    text
}

/// A message with values in it (`{ $name }`), in the user's language.
pub fn tf(id: &str, values: &[(&str, Value)]) -> String {
    let mut args = FluentArgs::new();
    for (k, v) in values {
        match v {
            Value::Text(s) => args.set(*k, FluentValue::from(s.as_str())),
            Value::Number(n) => args.set(*k, FluentValue::from(*n)),
        }
    }
    let code = language();
    words(code, id, Some(&args))
        .or_else(|| words("en", id, Some(&args)))
        .unwrap_or_else(|| id.to_string())
}

/// A value in a message.
pub enum Value {
    Text(String),
    Number(f64),
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Text(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Text(s)
    }
}

impl From<&String> for Value {
    fn from(s: &String) -> Value {
        Value::Text(s.clone())
    }
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(n: $t) -> Value {
                Value::Number(n as f64)
            }
        }
    )*};
}
number!(u8, u16, u32, u64, usize, i32, i64, f32, f64);

#[cfg(test)]
mod tests {
    use super::*;
    use fluent_syntax::ast;
    use std::collections::BTreeMap;

    /// A language's messages: each id and the values it uses.
    fn messages(code: &str) -> BTreeMap<String, Vec<String>> {
        let mut out = BTreeMap::new();
        for (_, text) in FILES.iter().filter(|(c, _)| *c == code) {
            let r = fluent_syntax::parser::parse(*text).unwrap_or_else(|(_, e)| {
                panic!("a {code} file doesn't read: {e:?}");
            });
            for entry in r.body {
                if let ast::Entry::Message(m) = entry {
                    let mut values = Vec::new();
                    if let Some(p) = &m.value {
                        values_in(p, &mut values);
                    }
                    values.sort();
                    values.dedup();
                    let id = m.id.name.to_string();
                    assert!(
                        out.insert(id.clone(), values).is_none(),
                        "{code}: {id} twice"
                    );
                }
            }
        }
        out
    }

    /// The values (`$name`) a message's words use, its variants' too.
    fn values_in(p: &ast::Pattern<&str>, out: &mut Vec<String>) {
        fn inline(e: &ast::InlineExpression<&str>, out: &mut Vec<String>) {
            if let ast::InlineExpression::VariableReference { id } = e {
                out.push(id.name.to_string());
            }
        }
        for element in &p.elements {
            if let ast::PatternElement::Placeable { expression } = element {
                match expression {
                    ast::Expression::Inline(e) => inline(e, out),
                    ast::Expression::Select { selector, variants } => {
                        inline(selector, out);
                        for v in variants {
                            values_in(&v.value, out);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_language_says_everything_with_the_same_values() {
        let english = messages("en");
        assert!(!english.is_empty());
        for (code, _) in &LANGUAGES[1..] {
            let other = messages(code);
            for (id, values) in &english {
                let theirs = other.get(id).unwrap_or_else(|| panic!("{code} lacks {id}"));
                assert_eq!(theirs, values, "{code}: {id} has other values");
            }
            for id in other.keys() {
                assert!(english.contains_key(id), "{code} has {id}, English doesn't");
            }
        }
    }

    #[test]
    fn every_message_the_code_asks_for_is_there() {
        let english = messages("en");
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut asked = 0;
        // this file asks for one that isn't there, on purpose
        for f in std::fs::read_dir(&src)
            .unwrap()
            .flatten()
            .filter(|f| f.file_name() != "i18n.rs")
        {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for call in ["t(\"", "tf(\""] {
                let pieces: Vec<&str> = text.split(call).collect();
                for (before, piece) in pieces.iter().zip(pieces.iter().skip(1)) {
                    // a call of its own, not the end of another name (`input("…")`)
                    if before
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_')
                    {
                        continue;
                    }
                    let id = piece.split('"').next().unwrap_or_default();
                    // only ids: kebab case, starting with a file's name
                    if id.contains('-')
                        && id
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                    {
                        asked += 1;
                        assert!(
                            english.contains_key(id),
                            "{} asks for {id}, which isn't in locales/en",
                            f.path().display()
                        );
                    }
                }
            }
        }
        assert!(asked > 0);
    }

    #[test]
    fn words_come_in_the_chosen_language_else_in_english() {
        // (the language in use is the program's: tests only read it, others run meanwhile)
        assert_eq!(words("en", "jobs-installing", None).unwrap(), "Installing");
        assert_ne!(words("it", "jobs-installing", None).unwrap(), "Installing");
        assert_eq!(pick(Some("it_IT.UTF-8")), "it");
        assert_eq!(pick(Some("it")), "it");
        assert_eq!(pick(Some("fr")), "en", "a language Ludrift doesn't speak");
        assert_eq!(pick(None), "en");
        assert_eq!(t("no-such-message"), "no-such-message");
        let mut args = FluentArgs::new();
        args.set("percent", FluentValue::from(43));
        assert_eq!(
            words("en", "jobs-paused", Some(&args)).unwrap(),
            "Paused 43%"
        );
        assert_eq!(tf("jobs-paused", &[("percent", 43.into())]), "Paused 43%");
    }
}
