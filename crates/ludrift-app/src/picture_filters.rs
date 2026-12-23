//! What narrows the pictures to choose from ([`crate::pictures`]): for each kind its style, its size,
//! the language of its words and the order, kept while the window is open; and what's a matter of
//! taste (still or animated, the kinds left out from the start), kept between games and starts with
//! the window's own preferences ([`crate::looks`]).

use crate::i18n::{t, tf};
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A kind of picture a game has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cover,
    Hero,
    Logo,
    Icon,
}

/// A size to ask for: its name, and SteamGridDB's sizes it stands for.
pub struct Size {
    pub name: String,
    pub ask: &'static [&'static str],
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Cover, Kind::Hero, Kind::Logo, Kind::Icon];

    /// As the engine names it.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Cover => "cover",
            Kind::Hero => "hero",
            Kind::Logo => "logo",
            Kind::Icon => "icon",
        }
    }

    /// SteamGridDB's styles for it.
    pub fn styles(self) -> &'static [&'static str] {
        match self {
            Kind::Cover => &["alternate", "white_logo", "no_logo", "blurred", "material"],
            Kind::Hero => &["alternate", "blurred", "material"],
            Kind::Logo => &["official", "white", "black", "custom"],
            Kind::Icon => &["official", "custom"],
        }
    }

    /// Its sizes, the largest first. A logo has none: each has a shape of its own.
    pub fn sizes(self) -> Vec<Size> {
        let exact = |list: &'static [&'static [&'static str]]| {
            list.iter()
                .map(|&ask| Size {
                    name: ask[0].replace('x', " × "),
                    ask,
                })
                .collect()
        };
        match self {
            Kind::Cover => exact(&[&["660x930"], &["600x900"], &["342x482"]]),
            Kind::Hero => exact(&[&["3840x1240"], &["1920x620"], &["1600x650"]]),
            Kind::Logo => Vec::new(),
            // an icon has one side, and many sizes of it: at least so large
            Kind::Icon => {
                const SIDES: &[&str] = &[
                    "128", "144", "150", "152", "160", "180", "192", "194", "256", "310", "512",
                    "768", "1024",
                ];
                [10, 8, 0]
                    .into_iter()
                    .map(|from| Size {
                        name: tf("picture-filters-at-least", &[("side", SIDES[from].into())]),
                        ask: &SIDES[from..],
                    })
                    .collect()
            }
        }
    }
}

/// Still pictures, animated ones, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Moving {
    #[default]
    Still,
    Animated,
    Both,
}

impl Moving {
    pub const ALL: [Moving; 3] = [Moving::Still, Moving::Animated, Moving::Both];

    pub fn name(self) -> &'static str {
        t(match self {
            Moving::Still => "picture-filters-still",
            Moving::Animated => "picture-filters-animated",
            Moving::Both => "picture-filters-both",
        })
    }

    fn types(self) -> &'static [&'static str] {
        match self {
            Moving::Still => &["static"],
            Moving::Animated => &["animated"],
            Moving::Both => &["static", "animated"],
        }
    }
}

/// The kinds of pictures left out unless they're asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    Adult,
    Jokes,
    Flashing,
}

impl Hidden {
    pub const ALL: [Hidden; 3] = [Hidden::Adult, Hidden::Jokes, Hidden::Flashing];

    pub fn key(self) -> &'static str {
        match self {
            Hidden::Adult => "adult",
            Hidden::Jokes => "jokes",
            Hidden::Flashing => "flashing",
        }
    }

    pub fn name(self) -> &'static str {
        t(match self {
            Hidden::Adult => "picture-filters-adult",
            Hidden::Jokes => "picture-filters-jokes",
            Hidden::Flashing => "picture-filters-flashing",
        })
    }
}

/// What the user likes to be shown, whichever game it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tastes {
    pub moving: Moving,
    pub adult: bool,
    pub jokes: bool,
    pub flashing: bool,
}

impl Tastes {
    pub fn shows(&self, hidden: Hidden) -> bool {
        match hidden {
            Hidden::Adult => self.adult,
            Hidden::Jokes => self.jokes,
            Hidden::Flashing => self.flashing,
        }
    }

    pub fn set(&mut self, hidden: Hidden, on: bool) {
        *match hidden {
            Hidden::Adult => &mut self.adult,
            Hidden::Jokes => &mut self.jokes,
            Hidden::Flashing => &mut self.flashing,
        } = on;
    }

    /// The menu of what's left out, as its button says it: "Also adult, jokes".
    pub fn hidden_label(&self) -> SharedString {
        let shown: Vec<String> = Hidden::ALL
            .into_iter()
            .filter(|h| self.shows(*h))
            .map(|h| h.name().to_lowercase())
            .collect();
        match shown.is_empty() {
            true => t("picture-filters-hidden").into(),
            false => tf(
                "picture-filters-also",
                &[("kinds", shown.join(", ").into())],
            )
            .into(),
        }
    }
}

/// What narrows one kind's pictures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Narrow {
    pub style: Option<&'static str>,
    /// Which of [`Kind::sizes`].
    pub size: Option<usize>,
    /// A language's code.
    pub language: Option<String>,
    /// The newest first, else the best rated.
    pub newest: bool,
}

/// What a list of pictures was asked with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub narrow: Narrow,
    pub tastes: Tastes,
}

impl Wanted {
    /// Whether anything leaves out pictures that are there from the start. (The hidden kinds, once
    /// shown, only add some, as animated ones beside the still ones do.)
    pub fn narrows(&self) -> bool {
        let n = &self.narrow;
        n.style.is_some()
            || n.size.is_some()
            || n.language.is_some()
            || self.tastes.moving == Moving::Animated
    }

    /// Whether what's found has every language there is: neither a style nor a size leaves some out.
    /// (The language asked for doesn't: the answer names the others.)
    pub fn every_language(&self) -> bool {
        self.narrow.style.is_none() && self.narrow.size.is_none()
    }

    /// Lets everything through again; the order stays.
    pub fn clear(&mut self) {
        self.narrow = Narrow {
            newest: self.narrow.newest,
            ..Narrow::default()
        };
        if self.tastes.moving == Moving::Animated {
            self.tastes.moving = Moving::Still;
        }
    }

    /// The input of `art.options` for a page of them.
    pub fn input(&self, game: i64, kind: Kind, page: usize) -> Value {
        let (n, tastes) = (&self.narrow, &self.tastes);
        let sizes = kind.sizes();
        json!({
            "game": format!("#{game}"),
            "kind": kind.key(),
            "styles": n.style.as_slice(),
            "dimensions": n.size.and_then(|s| sizes.get(s)).map_or(&[][..], |s| s.ask),
            "types": tastes.moving.types(),
            "languages": n.language.as_slice(),
            "nsfw": tastes.adult,
            "humor": tastes.jokes,
            "epilepsy": tastes.flashing,
            "order": if n.newest { "newest" } else { "best" },
            "page": page,
        })
    }
}

/// SteamGridDB's name for a style, in words.
pub fn style_name(style: &str) -> SharedString {
    let key = match style {
        "alternate" => "picture-filters-alternate",
        "blurred" => "picture-filters-blurred",
        "white_logo" => "picture-filters-white-logo",
        "material" => "picture-filters-material",
        "no_logo" => "picture-filters-no-logo",
        "official" => "picture-filters-official",
        "white" => "picture-filters-white",
        "black" => "picture-filters-black",
        "custom" => "picture-filters-custom",
        other => return other.replace('_', " ").into(),
    };
    t(key).into()
}

/// A language by its code ("it"); one without a name here is its code.
pub fn language_name(code: &str) -> SharedString {
    let key = match code.split(['-', '_']).next().unwrap_or(code) {
        "en" => "picture-filters-english",
        "ar" => "picture-filters-arabic",
        "bg" => "picture-filters-bulgarian",
        "ca" => "picture-filters-catalan",
        "fa" => "picture-filters-persian",
        "he" => "picture-filters-hebrew",
        "hi" => "picture-filters-hindi",
        "hr" => "picture-filters-croatian",
        "id" => "picture-filters-indonesian",
        "lt" => "picture-filters-lithuanian",
        "sk" => "picture-filters-slovak",
        "sr" => "picture-filters-serbian",
        "it" => "data-language-italian",
        "de" => "data-language-german",
        "fr" => "data-language-french",
        "es" => "data-language-spanish",
        "pt" => "data-language-portuguese",
        "ru" => "data-language-russian",
        "pl" => "data-language-polish",
        "nl" => "data-language-dutch",
        "sv" => "data-language-swedish",
        "fi" => "data-language-finnish",
        "da" => "data-language-danish",
        "no" | "nb" | "nn" => "data-language-norwegian",
        "tr" => "data-language-turkish",
        "uk" => "data-language-ukrainian",
        "cs" => "data-language-czech",
        "hu" => "data-language-hungarian",
        "ro" => "data-language-romanian",
        "el" => "data-language-greek",
        "ja" => "data-language-japanese",
        "ko" => "data-language-korean",
        "zh" => "data-language-chinese",
        "th" => "data-language-thai",
        "vi" => "data-language-vietnamese",
        _ => return code.to_uppercase().into(),
    };
    t(key).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> Wanted {
        Wanted {
            narrow: Narrow::default(),
            tastes: Tastes::default(),
        }
    }

    #[test]
    fn nothing_chosen_asks_for_still_pictures_and_no_hidden_kind() {
        let input = wanted().input(7, Kind::Cover, 0);
        assert_eq!(
            input,
            json!({ "game": "#7", "kind": "cover", "styles": [], "dimensions": [],
                "types": ["static"], "languages": [], "nsfw": false, "humor": false,
                "epilepsy": false, "order": "best", "page": 0 })
        );
        assert!(!wanted().narrows());
    }

    #[test]
    fn what_is_chosen_is_asked_for() {
        let mut w = wanted();
        w.narrow = Narrow {
            style: Some("official"),
            size: Some(1),
            language: Some("it".into()),
            newest: true,
        };
        w.tastes = Tastes {
            moving: Moving::Both,
            jokes: true,
            ..Tastes::default()
        };
        let input = w.input(7, Kind::Icon, 2);
        assert_eq!(input["styles"], json!(["official"]));
        assert_eq!(
            input["dimensions"],
            json!(["256", "310", "512", "768", "1024"])
        );
        assert_eq!(input["types"], json!(["static", "animated"]));
        assert_eq!(input["languages"], json!(["it"]));
        assert_eq!(
            (&input["humor"], &input["nsfw"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(
            (&input["order"], &input["page"]),
            (&json!("newest"), &json!(2))
        );
        assert!(w.narrows() && !w.every_language());
        // clearing lets all of them through; the order and what was added stay
        w.clear();
        assert!(!w.narrows() && w.every_language());
        assert!(w.narrow.newest && w.tastes.jokes && w.tastes.moving == Moving::Both);
        w.tastes.moving = Moving::Animated;
        assert!(w.narrows());
        w.clear();
        assert_eq!(w.tastes.moving, Moving::Still);
    }

    #[test]
    fn everything_offered_has_a_name() {
        for kind in Kind::ALL {
            for style in kind.styles() {
                assert_ne!(style_name(style).as_ref(), *style);
            }
            assert!(kind.sizes().iter().all(|s| !s.ask.is_empty()));
        }
        assert_eq!(Kind::Cover.sizes()[1].name, "600 × 900");
        assert!(Kind::Icon.sizes()[0].name.contains("512"));
        assert_eq!(language_name("en").as_ref(), "English");
        assert_eq!(language_name("pt-br").as_ref(), "Portuguese");
        assert_eq!(language_name("eo").as_ref(), "EO");
        let mut tastes = Tastes::default();
        assert_eq!(tastes.hidden_label().as_ref(), "Hidden kinds");
        tastes.set(Hidden::Adult, true);
        tastes.set(Hidden::Jokes, true);
        assert_eq!(tastes.hidden_label().as_ref(), "Also adult, jokes");
    }
}
