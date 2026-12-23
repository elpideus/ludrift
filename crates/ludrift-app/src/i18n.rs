//! The window's words (SPEC.md section 7: through Fluent). Ludrift speaks English for now.
//!
//! Every word the window says is in `locales/en/*.ftl`, one file per part of the window (`jobs.ftl`…),
//! built into the program: none is written in the code, so another language can come later as a
//! folder beside it. Code asks for a message by its id: [`t`] for plain words, [`tf`] for words with
//! values in them.
//!
//! Messages are ids in kebab case, starting with their file's name (`jobs-installing`). The words
//! follow Ludrift's voice: short and quiet, the exact problem, no filler.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The language the window speaks.
const LANGUAGE: &str = "en";

type Bundle = FluentBundle<FluentResource>;

/// The messages.
static BUNDLE: LazyLock<Bundle> = LazyLock::new(|| {
    let id: unic_langid::LanguageIdentifier = LANGUAGE.parse().expect("a language code");
    let mut bundle = Bundle::new_concurrent(vec![id]);
    // no invisible direction marks around values: English reads left to right
    bundle.set_use_isolating(false);
    for (_, text) in FILES.iter().filter(|(c, _)| *c == LANGUAGE) {
        match FluentResource::try_new(text.to_string()) {
            Ok(r) => {
                if let Err(e) = bundle.add_resource(r) {
                    log::warn!("the window's words: {e:?}");
                }
            }
            Err((r, e)) => {
                log::warn!("the window's words: {e:?}");
                let _ = bundle.add_resource(r);
            }
        }
    }
    bundle
});

/// Plain messages already put in words: they're given out as `&'static str`.
static WORDS: LazyLock<RwLock<HashMap<&'static str, &'static str>>> =
    LazyLock::new(Default::default);

/// A message in words; `None` when there's no such message.
fn words(id: &str, args: Option<&FluentArgs>) -> Option<String> {
    let pattern = BUNDLE.get_message(id)?.value()?;
    let mut errors = Vec::new();
    let text = BUNDLE.format_pattern(pattern, args, &mut errors);
    if !errors.is_empty() {
        log::warn!("the window's words, {id}: {errors:?}");
    }
    Some(text.into_owned())
}

/// A plain message (no values in it).
pub fn t(id: &'static str) -> &'static str {
    if let Some(w) = WORDS.read().unwrap_or_else(|e| e.into_inner()).get(id) {
        return w;
    }
    let text = words(id, None).unwrap_or_else(|| id.to_string());
    // a few hundred messages at most, once each
    let text: &'static str = Box::leak(text.into_boxed_str());
    WORDS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, text);
    text
}

/// A message with values in it (`{ $name }`).
pub fn tf(id: &str, values: &[(&str, Value)]) -> String {
    let mut args = FluentArgs::new();
    for (k, v) in values {
        match v {
            Value::Text(s) => args.set(*k, FluentValue::from(s.as_str())),
            Value::Number(n) => args.set(*k, FluentValue::from(*n)),
        }
    }
    words(id, Some(&args)).unwrap_or_else(|| id.to_string())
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
    fn every_message_is_there_once() {
        assert!(!messages("en").is_empty());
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
    fn messages_come_in_words() {
        assert_eq!(words("jobs-installing", None).unwrap(), "Installing");
        assert_eq!(t("no-such-message"), "no-such-message");
        assert_eq!(
            tf("downloads-minutes", &[("minutes", 43.into())]),
            "43 min"
        );
    }
}
