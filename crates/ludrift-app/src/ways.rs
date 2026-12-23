//! The ways a game can be started (`ways.*`): the arrow beside Play lists them, and this dialog says
//! which one Play takes and adds one's own: another program, other arguments.

use crate::controls::{self, Off as _};
use crate::data;
use crate::i18n::{t, tf};
use crate::panels::{modal, radio};
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, DismissEvent, ElementId, Entity, EventEmitter,
    IntoElement, ParentElement, Render, SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// One way to start a game (`ways.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Way {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub own: bool,
    pub default: bool,
}

/// The dialog.
pub struct Ways {
    engine: Arc<Engine>,
    game: i64,
    name: String,
    folder: Option<String>,
    ways: Vec<Way>,
    /// The form to add one is open.
    adding: bool,
    new_name: Entity<InputState>,
    program: Entity<InputState>,
    args: Entity<InputState>,
    error: Option<String>,
    busy: bool,
}

impl EventEmitter<DismissEvent> for Ways {}

impl Ways {
    pub fn new(
        engine: Arc<Engine>,
        game: i64,
        name: String,
        folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Ways {
        let mut input =
            |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (new_name, program, args) = (
            input(t("ways-name-hint")),
            input(t("ways-program-hint")),
            // an argument, as typed
            input("-skipintro"),
        );
        let dialog = Ways {
            engine,
            game,
            name,
            folder,
            ways: Vec::new(),
            adding: false,
            new_name,
            program,
            args,
            error: None,
            busy: false,
        };
        dialog.ask("ways.list", json!({}), false, cx);
        dialog
    }

    /// Runs one of the actions; each gives the list as it is then.
    fn ask(&self, action: &'static str, input: Value, adds: bool, cx: &mut Context<Self>) {
        let mut input = input;
        input["game"] = format!("#{}", self.game).into();
        data::call(
            &self.engine,
            action,
            input,
            cx,
            move |this: &mut Ways, r: Result<Vec<Way>, String>, _| {
                this.busy = false;
                match r {
                    Ok(w) => {
                        this.ways = w;
                        this.adding &= !adds;
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let (name, program, args) = (text(&self.new_name), text(&self.program), text(&self.args));
        self.busy = true;
        self.ask(
            "ways.add",
            json!({
                "name": name,
                "program": (!program.is_empty()).then_some(program),
                "args": ludrift_core::text::words(&args),
            }),
            true,
            cx,
        );
        cx.notify();
    }

    /// Takes the program from the desktop's file picker, as seen from the game's folder when it's in
    /// there.
    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("ways-choose-prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(Some(paths)) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        let inside = this
                            .folder
                            .as_ref()
                            .and_then(|f| path.strip_prefix(f).ok())
                            .map(|p| p.display().to_string());
                        let shown = inside.unwrap_or_else(|| path.display().to_string());
                        this.program
                            .update(cx, |p, cx| p.set_value(shown, window, cx));
                        // a name to begin with
                        if this.new_name.read(cx).value().trim().is_empty() {
                            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                            this.new_name
                                .update(cx, |n, cx| n.set_value(stem.to_string(), window, cx));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        this.error =
                            Some(tf("ways-picker-failed", &[("error", e.to_string().into())]))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn row(&self, w: &Way, cx: &mut Context<Self>) -> AnyElement {
        let (pick, gone) = (w.id.clone(), w.id.clone());
        div()
            .id(ElementId::from(SharedString::from(format!("way-{}", w.id))))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_lg()
            .cursor_pointer()
            .border_1()
            .border_color(if w.default {
                theme::accent()
            } else {
                theme::edge()
            })
            .when(w.default, |d| d.bg(theme::card()))
            .hover(|s| s.bg(theme::hover()))
            .child(radio(w.default))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_sm().truncate().child(w.name.clone()))
                    .when(!w.detail.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .font_family(theme::mono_font())
                                .text_color(theme::text_dim())
                                .truncate()
                                .child(w.detail.clone()),
                        )
                    }),
            )
            .when(w.own, |d| {
                d.child(
                    controls::button(SharedString::from(format!("way-gone-{}", w.id)))
                        .ghost()
                        .small()
                        .icon(IconName::Delete)
                        .tooltip(t("ways-remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.ask("ways.remove", json!({ "way": gone }), false, cx)
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ask("ways.default", json!({ "way": pick }), false, cx)
            }))
            .into_any_element()
    }

    /// The form that adds one.
    fn form(&self, cx: &mut Context<Self>) -> AnyElement {
        let line = |label: &'static str, field: AnyElement| {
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
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(field))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme::edge())
            .child(line(
                t("ways-name"),
                Input::new(&self.new_name).small().into_any_element(),
            ))
            .child(
                line(
                    t("ways-program"),
                    Input::new(&self.program).small().into_any_element(),
                )
                .child(
                    controls::button("way-choose")
                        .ghost()
                        .small()
                        .label(t("ways-choose"))
                        .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx))),
                ),
            )
            .child(line(
                t("ways-arguments"),
                Input::new(&self.args).small().into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(t("ways-runs-with")),
                    )
                    .child(
                        controls::button("way-add")
                            .small()
                            .label(t("ways-add"))
                            .loading(self.busy)
                            .off(self.busy || self.new_name.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Ways {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ways = self.ways.clone();
        let rows: Vec<AnyElement> = ways.iter().map(|w| self.row(w, cx)).collect();
        let mut body = vec![
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t("ways-pick"))
                .into_any_element(),
            div()
                .id("ways-list")
                .max_h(px(320.))
                .overflow_y_scrollbar()
                .child(div().flex().flex_col().gap_2().children(rows))
                .into_any_element(),
        ];
        if self.adding {
            body.push(self.form(cx));
        }
        body.extend(self.error.clone().map(|e| {
            div()
                .text_sm()
                .text_color(theme::danger())
                .child(e)
                .into_any_element()
        }));
        modal(
            520.,
            tf("ways-title", &[("game", self.name.as_str().into())]),
            body,
            div()
                .flex()
                .items_center()
                .child(
                    controls::button("way-new")
                        .ghost()
                        .icon(IconName::Plus)
                        .label(t("ways-add-own"))
                        .off(self.adding)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.adding = true;
                            this.new_name.update(cx, |n, cx| n.focus(window, cx));
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    controls::button("ways-done")
                        .primary()
                        .label(t("ways-done"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .into_any_element(),
        )
    }
}
