//! The voice languages of a game that has them as downloads of their own (HoYoverse's games):
//! ticked before it's installed ([`crate::libraries`]), and in the Files tab of its settings
//! (`game.voices`, `game.choose-voices`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::game_about::{self, About, Fresh, Part};
use crate::help;
use crate::i18n::t;
use crate::picture_filters::language_name;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, Window, div, prelude::*,
};
use serde::Deserialize;

/// One language (`game.voices`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Voice {
    /// `en-us`.
    pub id: String,
    pub bytes: u64,
    /// The game has it, or is to have it.
    pub wanted: bool,
    /// The game downloaded it by itself: Ludrift leaves it alone.
    pub games_own: bool,
}

/// What `game.voices` answers.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub voices: Vec<Voice>,
}

/// The ones that are ticked, as `game.choose-voices` takes them.
pub fn ticked(voices: &[Voice]) -> Vec<String> {
    let wanted = voices.iter().filter(|v| v.wanted);
    wanted.map(|v| v.id.clone()).collect()
}

/// A language's line: its box, and how much it is.
pub fn line(
    voice: &Voice,
    off: bool,
    turn: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let aside = match voice.games_own {
        true => t("voices-games-own").to_string(),
        false => data::size(voice.bytes),
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div().flex_1().min_w_0().child(
                controls::checkbox(gpui_kit::SharedString::from(format!("voice-{}", voice.id)))
                    .label(language_name(&voice.id))
                    .checked(voice.wanted || voice.games_own)
                    .off(off || voice.games_own)
                    .on_click(turn),
            ),
        )
        .child(game_about::aside(aside))
        .into_any_element()
}

/// The languages of an installed game, on a card.
pub struct Voices {
    about: Entity<About>,
    /// As the game has them.
    has: Vec<Voice>,
    /// As they're ticked here.
    picked: Vec<Voice>,
}

impl Voices {
    pub fn new(about: &Entity<About>, cx: &mut App) -> Entity<Voices> {
        game_about::part(about, cx, |cx| {
            cx.subscribe(about, |this: &mut Voices, _, _: &Fresh, cx| this.load(cx))
                .detach();
            let voices = Voices {
                about: about.clone(),
                has: Vec::new(),
                picked: Vec::new(),
            };
            voices.load(cx);
            voices
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let words = [t("voices-title"), t("voices-find")];
        Part::new(this.clone(), this.read(cx).has.len() + 1, &words)
    }

    /// The game has some to choose from.
    pub fn any(&self) -> bool {
        !self.has.is_empty()
    }

    fn load(&self, cx: &mut Context<Self>) {
        game_about::ask(
            &self.about,
            "game.voices",
            cx,
            |this: &mut Voices, r: Result<Answer, String>, cx| {
                // without them there's no card to say why on
                let now = r.unwrap_or_default().voices;
                if now == this.has {
                    return;
                }
                this.picked = now.clone();
                this.has = now;
                // the tab lists its cards again
                this.about.update(cx, |_, cx| cx.notify());
            },
        );
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let (id, voices) = (self.about.read(cx).id, ticked(&self.picked));
        game_about::in_library(&self.about, cx, |l, cx| l.choose_voices(id, voices, cx));
    }
}

impl Render for Voices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = self.about.read(cx);
        let busy = about.busy();
        let changed = self.picked != self.has;
        let lines: Vec<_> = (self.picked.iter().enumerate())
            .map(|(n, v)| {
                let turn = cx.listener(move |this: &mut Voices, on: &bool, _, cx| {
                    this.picked[n].wanted = *on;
                    cx.notify();
                });
                help::plain(line(v, busy, turn).into_any_element())
            })
            .collect();
        let apply = help::row(
            help::Label::new("voices-apply-label", t("voices-change"))
                .detail(t("voices-change-detail")),
            controls::button("voices-apply")
                .primary()
                .small()
                .label(t("voices-apply"))
                .off(busy)
                .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
        );
        help::group(
            t("voices-title"),
            help::rows()
                .child(help::note(t("voices-about"), theme::text_dim()))
                .children(lines)
                .when(changed, |d| d.child(apply)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_the_game_keeps_itself_isnt_asked_for() {
        let voice = |id: &str, wanted, games_own| Voice {
            id: id.into(),
            wanted,
            games_own,
            ..Default::default()
        };
        let all = [voice("en-us", false, true), voice("ja-jp", true, false)];
        assert_eq!(ticked(&all), ["ja-jp"]);
        assert_eq!(language_name("ja-jp"), "Japanese");
        assert_eq!(language_name("zh-cn"), "Chinese");
    }
}
