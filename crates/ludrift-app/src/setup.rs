//! The first-start setup (SPEC.md section 8), in a first version: the stores Ludrift found, the
//! main Ludrift folder, and a system check. Choosing Ludrift-managed launchers and moving existing
//! games in come later (docs/QUESTIONS.md items 4 and 5).

use crate::data::{self, Library};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Context, DismissEvent, Entity, EventEmitter, FontWeight, IntoElement, ParentElement, Render,
    Subscription, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
struct Check {
    check: String,
    ok: bool,
    fix: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Status {
    folder: String,
}

pub struct Setup {
    engine: Arc<Engine>,
    library: Entity<Library>,
    folder: Entity<InputState>,
    /// The folder's text arrived and is in the box.
    folder_shown: bool,
    folder_text: Option<String>,
    checks: Vec<Check>,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for Setup {}

impl Setup {
    pub fn new(
        engine: Arc<Engine>,
        library: Entity<Library>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Setup {
        let folder = cx.new(|cx| InputState::new(window, cx).placeholder("~/Games/Ludrift"));
        let subscriptions = vec![cx.observe(&library, |_, _, cx| cx.notify())];
        data::call(
            &engine,
            "setup.status",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<Status, String>, _| {
                if let Ok(s) = r {
                    this.folder_text = Some(s.folder);
                }
            },
        );
        data::call(
            &engine,
            "system.check",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<Vec<Check>, String>, _| {
                this.checks = r.unwrap_or_default();
            },
        );
        Setup {
            engine,
            library,
            folder,
            folder_shown: false,
            folder_text: None,
            checks: Vec::new(),
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.read(cx).value().to_string();
        data::call(
            &self.engine,
            "setup.finish",
            json!({ "folder": folder }),
            cx,
            |this: &mut Setup, r: Result<Value, String>, cx| match r {
                Ok(_) => cx.emit(DismissEvent),
                Err(e) => this.error = Some(e),
            },
        );
    }
}

fn heading(text: &'static str) -> gpui_kit::Div {
    div()
        .pt_2()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::accent())
        .child(text)
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.folder_shown
            && let Some(f) = self.folder_text.clone()
        {
            self.folder.update(cx, |s, cx| s.set_value(f, window, cx));
            self.folder_shown = true;
        }
        // the stores found, by how many games each has
        let mut stores: BTreeMap<&'static str, usize> = BTreeMap::new();
        for g in &self.library.read(cx).games {
            for s in &g.stores {
                let name = match s.as_str() {
                    "steam" => "Steam",
                    "epic" => "Epic Games",
                    "gog" => "GOG",
                    "twintail" => "Twintail",
                    _ => continue,
                };
                *stores.entry(name).or_default() += 1;
            }
        }
        let store_rows: Vec<_> = if stores.is_empty() {
            vec![
                div()
                    .text_sm()
                    .text_color(theme::text_dim())
                    .child("None found yet."),
            ]
        } else {
            stores
                .iter()
                .map(|(name, n)| {
                    div()
                        .flex()
                        .text_sm()
                        .child(div().flex_1().child(*name))
                        .child(
                            div()
                                .text_color(theme::text_dim())
                                .child(format!("{} games", data::count(*n as u64))),
                        )
                })
                .collect()
        };
        let check_rows: Vec<_> =
            self.checks
                .iter()
                .map(|c| {
                    div()
                        .flex()
                        .gap_2()
                        .items_start()
                        .child(
                            Icon::new(if c.ok {
                                IconName::CircleCheck
                            } else {
                                IconName::CircleX
                            })
                            .small()
                            .text_color(if c.ok {
                                theme::accent()
                            } else {
                                theme::text()
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(div().text_sm().child(c.check.clone()))
                                .children(c.fix.clone().map(|f| {
                                    div().text_xs().text_color(theme::text_dim()).child(f)
                                })),
                        )
                })
                .collect();

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgba(0x00000099))
            .occlude()
            .child(
                div()
                    .w(px(520.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                gpui_kit::svg()
                                    .path(crate::assets::SYMBOL)
                                    .size(px(28.))
                                    .text_color(theme::accent()),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Set up Ludrift"),
                            ),
                    )
                    .child(heading("Stores found"))
                    .children(store_rows)
                    .child(heading("Main folder"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child("Launchers, games, prefixes, runtimes and clips go here."),
                    )
                    .child(Input::new(&self.folder))
                    .child(heading("System check"))
                    .children(check_rows)
                    .child(heading("AI assistants"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::text_dim())
                            .child("Ask: each change needs your approval. Change it in Settings."),
                    )
                    .children(self.error.clone().map(|e| div().text_sm().child(e)))
                    .child(
                        div().pt_3().flex().justify_end().child(
                            Button::new("setup-done")
                                .primary()
                                .label("Done")
                                .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                        ),
                    ),
            )
    }
}
