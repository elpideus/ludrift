//! Which game one without a store's page is (`game.known-as`): Ludrift looks up the information of your
//! own games, Twintail's and Epic's by their names. This dialog says what was found, and takes another name,
//! or a link to the game's page, when that's the wrong game or none.

use crate::controls::{self, Off as _};
use crate::data::{self, Library};
use crate::downloads::error_line;
use crate::i18n::{t, tf};
use crate::panels::modal;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, DismissEvent, Entity, EventEmitter, IntoElement, ParentElement,
    Render, Subscription, Window, div, prelude::*, px,
};
use serde_json::{Value, json};

/// The dialog.
pub struct Which {
    library: Entity<Library>,
    game: i64,
    name: String,
    /// The name or link typed.
    known_as: Entity<InputState>,
    /// It isn't looked up at all.
    off: bool,
    error: Option<String>,
    busy: bool,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for Which {}

impl Which {
    pub fn new(
        library: Entity<Library>,
        game: i64,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Which {
        let l = library.read(cx);
        let said = l
            .info
            .as_ref()
            .filter(|i| i.game.id == game)
            .and_then(|i| i.known_as.clone());
        let off = said.as_deref() == Some("");
        let shown = said.filter(|s| !s.is_empty()).unwrap_or(name.clone());
        let known_as = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game-info-hint"))
                .default_value(shown)
        });
        known_as.update(cx, |i, cx| i.focus(window, cx));
        // what the page's search finds shows here too
        let page = cx.observe(&library, |_, _, cx| cx.notify());
        let typed = cx.subscribe(&known_as, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.look_up(cx),
            _ => cx.notify(),
        });
        Which {
            library,
            game,
            name,
            known_as,
            off,
            error: None,
            busy: false,
            _subscriptions: [page, typed],
        }
    }

    /// What was found, in words: "Found: Silver Palace (App Store, PCGamingWiki)".
    fn found(&self, cx: &Context<Self>) -> String {
        if self.off && !self.busy {
            return t("game-info-off").into();
        }
        match self.library.read(cx).details.get(&self.game) {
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
                .to_string()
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
        let name = (typed != self.name).then_some(typed);
        self.say(name, cx);
    }

    /// Says what the game is (`None`: its own name; empty: it isn't looked up).
    fn say(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.notify();
        let off = name.as_deref() == Some("");
        let engine = self.library.read(cx).engine().clone();
        let game = self.game;
        data::call(
            &engine,
            "game.known-as",
            json!({ "game": format!("#{game}"), "name": name }),
            cx,
            move |this: &mut Which, r: Result<Value, String>, cx| {
                this.busy = false;
                match r {
                    Ok(_) => {
                        this.off = off;
                        this.library.update(cx, |l, cx| l.load_page_again(game, cx));
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }
}

impl Render for Which {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dim = |text: String| {
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(text)
                .into_any_element()
        };
        let empty = self.known_as.read(cx).value().trim().is_empty();
        let mut body = vec![
            dim(t("game-info-about").into()),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(t("game-info-name")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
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
                .into_any_element(),
        ];
        body.push(error_line(self.error.as_ref()).unwrap_or_else(|| dim(self.found(cx))));
        modal(
            520.,
            tf("game-info-title", &[("game", self.name.as_str().into())]),
            body,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::button("game-info-own-name")
                        .ghost()
                        .label(t("game-info-own-name"))
                        .off(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let name = this.name.clone();
                            this.known_as
                                .update(cx, |i, cx| i.set_value(name, window, cx));
                            this.say(None, cx);
                        })),
                )
                .child(
                    controls::button("game-info-stop")
                        .ghost()
                        .label(t("game-info-stop"))
                        .off(self.busy || self.off)
                        .on_click(cx.listener(|this, _, _, cx| this.say(Some(String::new()), cx))),
                )
                .child(div().flex_1())
                .child(
                    controls::button("game-info-done")
                        .primary()
                        .label(t("game-info-done"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .into_any_element(),
        )
    }
}
