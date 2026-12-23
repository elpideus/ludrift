//! The General tab of a game's settings: how it starts, how it was played, where it stands in the
//! library, and which game it is. Each part is a view of its own; this puts together those the game
//! has, and is the part about the library itself: its status, rating, collections and notes.

use crate::controls::{self, Off as _};
use crate::data::{self, GameInfo};
use crate::downloads::error_note;
use crate::game_about::{self, About, Fresh, InMenu, Part};
use crate::game_info::Which;
use crate::game_program::Program;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::play_times::PlayTimes;
use crate::shell::STATUSES;
use crate::theme;
use crate::ways::Ways;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, ElementId, Entity, IntoElement,
    ParentElement, Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// The tab's parts, made when it's first shown.
pub struct General {
    ways: Entity<Ways>,
    program: Entity<Program>,
    times: Entity<PlayTimes>,
    mine: Entity<Mine>,
    which: Entity<Which>,
}

impl General {
    pub fn new(about: &Entity<About>, window: &mut Window, cx: &mut App) -> General {
        General {
            ways: Ways::new(about, window, cx),
            program: Program::new(about, cx),
            times: PlayTimes::new(about, cx),
            mine: Mine::new(about, window, cx),
            which: Which::new(about, window, cx),
        }
    }

    /// The parts the game has. The ways to start come first: Play's menu leads here.
    pub fn parts(&self, info: Option<&GameInfo>, cx: &App) -> Vec<Part> {
        let installed = info.is_some_and(|i| i.game.installed);
        let own = info.is_some_and(|i| i.own.is_some());
        let looked_up = info.is_some_and(|i| data::looked_up(&i.game.stores));
        let mut parts = Vec::new();
        if installed {
            parts.push(Ways::part(&self.ways, cx));
        }
        if installed && own {
            parts.push(Program::part(&self.program, cx));
        }
        parts.push(PlayTimes::part(&self.times, cx));
        parts.push(Mine::part(&self.mine));
        if looked_up {
            parts.push(Which::part(&self.which));
        }
        parts
    }
}

/// A collection of the library (`collections.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Collection {
    name: String,
    /// It fills itself, by its rules.
    smart: bool,
}

/// How long the typing has to rest before the notes are kept.
const REST: Duration = Duration::from_millis(800);

/// The game in your library.
pub struct Mine {
    about: Entity<About>,
    collections: Vec<Collection>,
    /// The name of a new collection, while it's typed.
    naming: Option<(Entity<InputState>, Subscription)>,
    notes: Entity<TextareaState>,
    /// The notes as the library has them.
    kept: String,
    /// Keeps the notes once the typing rests.
    keeping: Option<gpui_kit::Task<()>>,
    error: Option<String>,
}

/// The rating a click on a half star gives: 1 to 10, and none on the one it has.
fn rating_after(now: Option<u8>, clicked: u8) -> Option<u8> {
    (now != Some(clicked)).then_some(clicked)
}

impl Mine {
    fn new(about: &Entity<About>, window: &mut Window, cx: &mut App) -> Entity<Mine> {
        let notes_of = |about: &Entity<About>, cx: &App| {
            let info = about.read(cx).info.as_ref();
            info.map(|i| i.notes.clone()).unwrap_or_default()
        };
        let kept = notes_of(about, cx);
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder(t("game-general-notes-hint"))
                .default_value(kept.clone())
        });
        game_about::part(about, cx, |cx| {
            cx.subscribe(&notes, |this: &mut Mine, _, e: &InputEvent, cx| match e {
                InputEvent::Change => this.keep_soon(cx),
                InputEvent::Blur => this.keep(cx),
                _ => {}
            })
            .detach();
            cx.subscribe_in(
                about,
                window,
                move |this: &mut Mine, about, _: &Fresh, window, cx| {
                    this.load(cx);
                    // written elsewhere: shown here, unless something is being typed
                    let now = notes_of(about, cx);
                    if now != this.kept && this.typed(cx) == this.kept {
                        this.kept = now.clone();
                        this.notes.update(cx, |n, cx| n.set_value(now, window, cx));
                    }
                },
            )
            .detach();
            // the window closes while something is typed
            cx.on_release(|this, cx| this.keep_at_last(cx)).detach();
            let mine = Mine {
                about: about.clone(),
                collections: Vec::new(),
                naming: None,
                notes,
                kept,
                keeping: None,
                error: None,
            };
            mine.load(cx);
            mine
        })
    }

    fn part(this: &Entity<Self>) -> Part {
        Part::new(
            this.clone(),
            10,
            &[
                t("game-general-library"),
                t("game-general-status"),
                t("game-general-rating"),
                t("game-general-favourite"),
                t("game-general-hidden"),
                t("game-general-menu"),
                t("game-general-collections"),
                t("game-general-notes"),
                t("game-general-find"),
            ],
        )
    }

    fn load(&self, cx: &mut Context<Self>) {
        let engine = self.about.read(cx).engine.clone();
        data::call(
            &engine,
            "collections.list",
            Value::Null,
            cx,
            |this: &mut Mine, r: Result<Vec<Collection>, String>, _| {
                if let Ok(list) = r {
                    this.collections = list;
                }
            },
        );
    }

    /// Changes something about the game.
    fn act(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.error = None;
        game_about::act(
            &self.about,
            action,
            input,
            cx,
            |this: &mut Mine, r: Result<Value, String>, _| this.error = r.err(),
        );
        cx.notify();
    }

    // ---- the notes ----

    fn typed(&self, cx: &App) -> String {
        self.notes.read(cx).value().to_string()
    }

    fn keep_soon(&mut self, cx: &mut Context<Self>) {
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| this.keep(cx)).ok();
        }));
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.keeping = None;
        let typed = self.typed(cx);
        if typed != self.kept {
            self.kept = typed.clone();
            self.act("game.note", json!({ "notes": typed }), cx);
        }
    }

    /// The same when there's no window left to say how it went.
    fn keep_at_last(&mut self, cx: &mut App) {
        let typed = self.typed(cx);
        if typed == self.kept {
            return;
        }
        let about = self.about.read(cx);
        let (engine, game) = (about.engine.clone(), data::reference(about.id));
        cx.background_executor()
            .spawn(async move {
                let input = json!({ "game": game, "notes": typed });
                let kept = engine.call(ludrift_core::Caller::Window, "game.note", input);
                if let Err(e) = kept {
                    log::warn!("a game's notes: {e}");
                }
            })
            .detach();
    }

    // ---- the collections ----

    /// Puts the game in a collection, made first when it's `new`.
    fn collect(&mut self, name: String, new: bool, cx: &mut Context<Self>) {
        let member = json!({ "collection": name });
        if !new {
            return self.act("collections.add", member, cx);
        }
        let engine = self.about.read(cx).engine.clone();
        data::call(
            &engine,
            "collections.create",
            json!({ "name": name }),
            cx,
            move |this: &mut Mine, r: Result<Value, String>, cx| match r {
                Ok(_) => {
                    this.naming = None;
                    this.act("collections.add", member, cx);
                }
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn ask_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game-general-collection-name")));
        let enter = cx.subscribe(&name, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.named(cx),
            _ => cx.notify(),
        });
        name.update(cx, |n, cx| n.focus(window, cx));
        self.error = None;
        self.naming = Some((name, enter));
        cx.notify();
    }

    fn named(&mut self, cx: &mut Context<Self>) {
        let Some((name, _)) = &self.naming else {
            return;
        };
        let name = name.read(cx).value().trim().to_string();
        if !name.is_empty() {
            self.collect(name, true, cx);
        }
    }

    // ---- what it shows ----

    fn status(&self, info: &GameInfo, cx: &mut Context<Self>) -> AnyElement {
        let now = info.game.status.clone();
        let label = STATUSES
            .iter()
            .find(|(key, _)| *key == now)
            .map_or(t("game-general-status-none"), |(_, word)| t(word));
        let this = cx.entity().downgrade();
        let menu = controls::button("game-general-status")
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                STATUSES.iter().fold(menu, |menu, (key, word)| {
                    let this = this.clone();
                    menu.item(controls::menu_choice(t(word), *key == now).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.act("game.status", json!({ "status": key }), cx)
                            })
                            .ok();
                        },
                    ))
                })
            });
        help::row(
            Label::new("game-general-status-label", t("game-general-status")),
            menu,
        )
    }

    /// Five stars, each clicked in halves.
    fn rating(&self, now: Option<u8>, cx: &mut Context<Self>) -> AnyElement {
        const STAR: f32 = 18.;
        let half = |n: u8, cx: &mut Context<Self>| {
            div()
                .id(ElementId::NamedInteger(
                    "game-general-star".into(),
                    n.into(),
                ))
                .h_full()
                .w(px(STAR / 2.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let rating = rating_after(now, n);
                    this.act("game.rate", json!({ "rating": rating }), cx)
                }))
        };
        let lit = now.unwrap_or(0);
        let stars = (1..=5u8).map(|star| {
            // how much of this star is filled: none, half, all
            let filled = lit.saturating_sub((star - 1) * 2).min(2);
            let icon = |i: IconName, color| Icon::new(i).size(px(STAR)).text_color(color);
            div()
                .relative()
                .flex_none()
                .size(px(STAR))
                .child(icon(IconName::Star, theme::text_dim()))
                .when(filled > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(px(STAR / 2. * f32::from(filled)))
                            .overflow_hidden()
                            .child(icon(IconName::StarFill, theme::accent())),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .child(half(star * 2 - 1, cx))
                        .child(half(star * 2, cx)),
                )
        });
        let stars: Vec<_> = stars.collect();
        let words = now.map_or(t("game-general-rating-none").to_string(), |r| {
            tf(
                "game-general-rating-of",
                &[("stars", (f64::from(r) / 2.).into())],
            )
        });
        help::row(
            Label::new("game-general-rating-label", t("game-general-rating"))
                .detail(words)
                .help(t("game-general-rating-help")),
            div().flex().gap_0p5().children(stars),
        )
    }

    /// Something that's on or off, by one action.
    fn flag(
        &self,
        id: &'static str,
        label: Label,
        on: bool,
        action: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        help::row(
            label,
            controls::switch(id).checked(on).on_click(
                cx.listener(move |this, on: &bool, _, cx| {
                    this.act(action, json!({ "on": on }), cx)
                }),
            ),
        )
    }

    /// Whether it's in the desktop's application menu: a game that's there, or could be.
    fn menu(&self, installed: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.about.read(cx).menu?;
        if !installed && menu != InMenu::There {
            return None;
        }
        let every = menu == InMenu::Every;
        let label = Label::new("game-general-menu-label", t("game-general-menu"))
            .detail(if every {
                t("game-general-menu-every")
            } else {
                ""
            })
            .help(t("game-general-menu-help"));
        let switch = controls::switch("game-general-menu")
            .checked(menu != InMenu::Not)
            .off(every)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                let action = match on {
                    true => "shortcuts.add",
                    false => "shortcuts.remove",
                };
                this.act(action, json!({}), cx)
            }));
        Some(help::row(label, switch))
    }

    fn collections(&self, info: &GameInfo, cx: &mut Context<Self>) -> AnyElement {
        let chips = info.collections.iter().map(|name| {
            let out = name.clone();
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .pl_2()
                .rounded_md()
                .bg(theme::control())
                .text_xs()
                .max_w(px(220.))
                .child(controls::line(
                    SharedString::from(format!("game-general-in-{name}")),
                    name.clone(),
                ))
                .child(
                    controls::button(SharedString::from(format!("game-general-out-{name}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(t("game-general-collection-out"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act("collections.remove", json!({ "collection": out }), cx)
                        })),
                )
        });
        let chips: Vec<_> = chips.collect();
        // the ones it can be put in: not those that fill themselves
        let others: Vec<String> = self
            .collections
            .iter()
            .filter(|c| !c.smart && !info.collections.contains(&c.name))
            .map(|c| c.name.clone())
            .collect();
        let this = cx.entity().downgrade();
        let add = controls::button("game-general-collect")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .label(t("game-general-collect"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let menu = others.iter().fold(menu, |menu, name| {
                    let (this, name) = (this.clone(), name.clone());
                    menu.item(controls::menu_choice(name.clone(), false).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.collect(name.clone(), false, cx))
                                .ok();
                        },
                    ))
                });
                let this = this.clone();
                menu.when(!others.is_empty(), |m| m.item(PopupMenuItem::separator()))
                    .item(
                        controls::menu_item(
                            IconName::Plus,
                            t("game-general-collection-new"),
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| this.ask_name(window, cx)).ok();
                        }),
                    )
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .text_sm()
                    .child(t("game-general-collections")),
            )
            .children(chips)
            .child(add)
            .into_any_element()
    }

    /// The name of a new collection.
    fn name_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (name, _) = self.naming.as_ref()?;
        let empty = name.read(cx).value().trim().is_empty();
        Some(help::plain(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(name).small()))
                .child(
                    controls::button("game-general-name-cancel")
                        .ghost()
                        .small()
                        .label(t("game-general-cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.naming = None;
                            this.error = None;
                            cx.notify();
                        })),
                )
                .child(
                    controls::button("game-general-name-add")
                        .primary()
                        .small()
                        .label(t("game-general-create"))
                        .off(empty)
                        .on_click(cx.listener(|this, _, _, cx| this.named(cx))),
                ),
        ))
    }

    fn rows(&self, info: &GameInfo, cx: &mut Context<Self>) -> AnyElement {
        let game = &info.game;
        help::rows()
            .child(self.status(info, cx))
            .child(self.rating(game.rating, cx))
            .child(self.flag(
                "game-general-favourite",
                Label::new("game-general-favourite-label", t("game-general-favourite")),
                game.favorite,
                "game.favorite",
                cx,
            ))
            .child(
                self.flag(
                    "game-general-hidden",
                    Label::new("game-general-hidden-label", t("game-general-hidden"))
                        .help(t("game-general-hidden-help")),
                    game.hidden,
                    "game.hide",
                    cx,
                ),
            )
            .children(self.menu(game.installed, cx))
            .child(self.collections(info, cx))
            .children(self.name_form(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .py_2p5()
                    .border_t_1()
                    .border_color(theme::edge())
                    .child(div().text_sm().child(t("game-general-notes")))
                    .child(Textarea::new(&self.notes)),
            )
            .children(error_note(self.error.as_ref()))
            .into_any_element()
    }
}

impl Render for Mine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let info = self.about.read(cx).info.clone();
        let rows = info.map(|i| self.rows(&i, cx));
        help::group(
            t("game-general-library"),
            crate::fade::swap("game-general-mine", rows, || game_about::bones(6)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_on_the_rating_it_has_clears_it() {
        assert_eq!(rating_after(None, 7), Some(7));
        assert_eq!(rating_after(Some(4), 7), Some(7));
        assert_eq!(rating_after(Some(7), 7), None);
    }
}
