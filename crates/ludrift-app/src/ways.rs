//! The ways a game can be started (`ways.*`): the arrow beside Play lists them, and this part of the
//! game's settings says which one Play takes and adds one's own: another program, other arguments.

use crate::controls::{self, Off as _};
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::help;
use crate::i18n::{t, tf};
use crate::panels::radio;
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement,
    Render, SharedString, Window, div, prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};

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

/// The ways of one game, on a card.
pub struct Ways {
    about: Entity<About>,
    /// None: on their way.
    ways: Option<Vec<Way>>,
    /// The form to add one is open.
    adding: bool,
    new_name: Entity<InputState>,
    program: Entity<InputState>,
    args: Entity<InputState>,
    error: Option<String>,
    busy: bool,
}

impl Ways {
    pub fn new(about: &Entity<About>, window: &mut Window, cx: &mut App) -> Entity<Ways> {
        let mut input =
            |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (new_name, program, args) = (
            input(t("ways-name-hint")),
            input(t("ways-program-hint")),
            // an argument, as typed
            input("-skipintro"),
        );
        game_about::part(about, cx, |cx| {
            // the button waits for a name
            cx.observe(&new_name, |_, _, cx| cx.notify()).detach();
            cx.subscribe(about, |this: &mut Ways, _, _: &Fresh, cx| this.load(cx))
                .detach();
            let ways = Ways {
                about: about.clone(),
                ways: None,
                adding: false,
                new_name,
                program,
                args,
                error: None,
                busy: false,
            };
            ways.load(cx);
            ways
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let rows = this.read(cx).ways.as_ref().map_or(1, Vec::len) + 1;
        Part::new(
            this.clone(),
            rows,
            &[t("ways-title"), t("ways-pick"), t("ways-find")],
        )
    }

    fn load(&self, cx: &mut Context<Self>) {
        game_about::ask(&self.about, "ways.list", cx, |this: &mut Ways, r, _| {
            this.took(r, false)
        });
    }

    /// Runs one of the actions; each gives the list as it is then.
    fn act(&mut self, action: &'static str, input: Value, adds: bool, cx: &mut Context<Self>) {
        self.busy = true;
        game_about::act(
            &self.about,
            action,
            input,
            cx,
            move |this: &mut Ways, r, _| this.took(r, adds),
        );
        cx.notify();
    }

    fn took(&mut self, r: Result<Vec<Way>, String>, adds: bool) {
        self.busy = false;
        match r {
            Ok(w) => {
                self.ways = Some(w);
                self.adding &= !adds;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let (name, program, args) = (text(&self.new_name), text(&self.program), text(&self.args));
        self.act(
            "ways.add",
            json!({
                "name": name,
                "program": (!program.is_empty()).then_some(program),
                "args": ludrift_core::text::words(&args),
            }),
            true,
            cx,
        );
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
                            .about
                            .read(cx)
                            .folder()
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

    fn row(&self, w: &Way, alone: bool, cx: &mut Context<Self>) -> AnyElement {
        let (pick, gone) = (w.id.clone(), w.id.clone());
        div()
            .id(ElementId::from(SharedString::from(format!("way-{}", w.id))))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            // nothing to pick when it's the only one
            .when(!alone, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .child(radio(w.default))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act("ways.default", json!({ "way": pick }), false, cx)
                    }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        controls::line(
                            SharedString::from(format!("way-name-{}", w.id)),
                            w.name.clone(),
                        )
                        .text_sm(),
                    )
                    .when(!w.detail.is_empty(), |d| {
                        d.child(
                            controls::line(
                                SharedString::from(format!("way-detail-{}", w.id)),
                                w.detail.clone(),
                            )
                            .path()
                            .text_xs()
                            .font_family(theme::mono_font())
                            .text_color(theme::text_dim()),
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
                            this.act("ways.remove", json!({ "way": gone }), false, cx)
                        })),
                )
            })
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
            .border_t_1()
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
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("ways-runs-with")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        controls::button("way-cancel")
                            .ghost()
                            .small()
                            .label(t("ways-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adding = false;
                                this.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        controls::button("way-add")
                            .primary()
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
        let list = self.ways.clone().map(|ways| {
            let alone = ways.len() == 1;
            help::rows()
                .when(!alone, |d| {
                    d.child(help::note(t("ways-pick"), theme::text_dim()))
                })
                .children(ways.iter().map(|w| self.row(w, alone, cx)))
                .into_any_element()
        });
        let end = match self.adding {
            true => self.form(cx),
            false => help::plain(
                controls::button("way-new")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .label(t("ways-add-own"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.adding = true;
                        this.new_name.update(cx, |n, cx| n.focus(window, cx));
                        cx.notify();
                    })),
            ),
        };
        help::group(
            t("ways-title"),
            div()
                .flex()
                .flex_col()
                // (a list that didn't come has the reason in its place)
                .when(list.is_some() || self.error.is_none(), |d| {
                    d.child(fade::swap("ways", list, || game_about::bones(1)))
                })
                .child(end)
                .children(error_note(self.error.as_ref())),
        )
    }
}
