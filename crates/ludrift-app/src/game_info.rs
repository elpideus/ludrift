//! Which game one without a store's page is (`game.known-as`), in its settings: Ludrift looks up the
//! information of your own games, ones straight from their makers and Epic's by their names. This part says what was found,
//! and takes another name, or a link to the game's page, when that's the wrong game or none.

use crate::controls::{self, Off as _};
use crate::downloads::error_note;
use crate::game_about::{self, About, Fresh, Part};
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Window, div,
    prelude::*,
};
use ludrift_core::GameDetails;
use serde_json::{Value, json};

pub struct Which {
    about: Entity<About>,
    /// The name or link typed.
    known_as: Entity<InputState>,
    /// What was found, once it was looked for: its page, and the sites that have it.
    found: Option<Option<GameDetails>>,
    /// What the game was said to be when this was looked for.
    said: Option<String>,
    error: Option<String>,
    busy: bool,
}

impl Which {
    pub fn new(about: &Entity<About>, window: &mut Window, cx: &mut App) -> Entity<Which> {
        let a = about.read(cx);
        let said = a.info.as_ref().and_then(|i| i.known_as.clone());
        let shown = said
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or(a.name.clone());
        let known_as = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game-info-hint"))
                .default_value(shown)
        });
        game_about::part(about, cx, |cx| {
            cx.subscribe(
                &known_as,
                |this: &mut Which, _, e: &InputEvent, cx| match e {
                    InputEvent::PressEnter { .. } => this.look_up(cx),
                    _ => cx.notify(),
                },
            )
            .detach();
            // it was said to be another game, elsewhere
            cx.subscribe(about, |this: &mut Which, about, _: &Fresh, cx| {
                let info = about.read(cx).info.as_ref();
                let said = info.and_then(|i| i.known_as.clone());
                if said != this.said && !this.busy {
                    this.said = said;
                    this.look(cx);
                }
            })
            .detach();
            let mut which = Which {
                about: about.clone(),
                known_as,
                found: None,
                said,
                error: None,
                busy: false,
            };
            which.look(cx);
            which
        })
    }

    pub fn part(this: &Entity<Self>) -> Part {
        Part::new(
            this.clone(),
            3,
            &[
                t("game-info-title"),
                t("game-info-about"),
                t("game-info-name"),
                t("game-info-find-words"),
            ],
        )
    }

    /// It isn't looked up at all.
    fn off(&self) -> bool {
        self.said.as_deref() == Some("")
    }

    /// Asks what is found for the game as it's said to be now.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.found = None;
        if self.off() {
            return;
        }
        game_about::ask(
            &self.about,
            "game.details",
            cx,
            |this: &mut Which, r: Result<Option<GameDetails>, String>, _| match r {
                Ok(d) => this.found = Some(d),
                Err(e) => {
                    this.found = Some(None);
                    this.error = Some(e);
                }
            },
        );
    }

    /// What was found, in words: "Found: Silver Palace (App Store, PCGamingWiki)".
    fn found(&self) -> String {
        if self.off() && !self.busy {
            return t("game-info-off").into();
        }
        match &self.found {
            // without a page, it's only what its store says
            Some(Some(d)) if !self.busy && !d.pages.is_empty() => {
                let sites: Vec<&str> = d.pages.iter().map(|p| p.name.as_str()).collect();
                tf(
                    "game-info-found",
                    &[
                        ("title", d.title.clone().unwrap_or_default().into()),
                        ("sites", sites.join(", ").into()),
                    ],
                )
            }
            Some(_) if !self.busy => t("game-info-none").into(),
            _ => t("game-info-looking").into(),
        }
    }

    fn look_up(&mut self, cx: &mut Context<Self>) {
        let typed = self.known_as.read(cx).value().trim().to_string();
        if typed.is_empty() || self.busy {
            return;
        }
        // its own name needs no saying
        let name = (typed != self.about.read(cx).name).then_some(typed);
        self.say(name, cx);
    }

    /// Says what the game is (`None`: its own name; empty: it isn't looked up).
    fn say(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.notify();
        let said = name.clone();
        game_about::act(
            &self.about,
            "game.known-as",
            json!({ "name": name }),
            cx,
            move |this: &mut Which, r: Result<Value, String>, cx| {
                this.busy = false;
                match r {
                    Ok(_) => {
                        this.said = said;
                        this.look(cx);
                        // its page shows the other game too
                        game_about::page_again(&this.about, cx);
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }
}

impl Render for Which {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let off = self.off();
        let empty = self.known_as.read(cx).value().trim().is_empty();
        let own = self.about.read(cx).name.clone();
        let look_it_up = help::row(
            Label::new("game-info-on", t("game-info-look-up"))
                .detail(self.found())
                .help(t("game-info-about")),
            controls::switch("game-info-on")
                .checked(!off)
                .off(self.busy)
                .on_click(cx.listener(|this, on: &bool, _, cx| match on {
                    true => this.look_up(cx),
                    false => this.say(Some(String::new()), cx),
                })),
        );
        let name = help::plain(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().flex_none().text_sm().child(t("game-info-name")))
                .child(
                    div()
                        .flex_1()
                        .min_w(gpui_kit::px(140.))
                        .child(Input::new(&self.known_as).small()),
                )
                .child(
                    controls::button("game-info-find")
                        .small()
                        .label(t("game-info-find"))
                        .loading(self.busy)
                        .off(self.busy || empty)
                        .on_click(cx.listener(|this, _, _, cx| this.look_up(cx))),
                )
                .when(self.said.is_some(), |d| {
                    d.child(
                        controls::button("game-info-own-name")
                            .ghost()
                            .small()
                            .label(t("game-info-own-name"))
                            .off(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let name = own.clone();
                                this.known_as
                                    .update(cx, |i, cx| i.set_value(name, window, cx));
                                this.say(None, cx);
                            })),
                    )
                }),
        );
        help::group(
            t("game-info-title"),
            help::rows()
                .child(look_it_up)
                .when(!off, |d| d.child(name))
                .children(error_note(self.error.as_ref())),
        )
    }
}
