//! A game's pictures, chosen by hand (`art.*`): for each kind (cover, background, logo, icon),
//! SteamGridDB's to pick from (with a key), a picture file of one's own, or the store's again. A
//! picture picked here stays, whatever the stores or an update bring.

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::{error_line, pick};
use crate::i18n::t;
use crate::panels::modal;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, Context, DismissEvent, EventEmitter, IntoElement, ObjectFit, ParentElement, Render,
    SharedString, Window, div, img, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The kinds, how they're named, and how big a choice is drawn (width, height).
const KINDS: [(&str, &str, (f32, f32)); 4] = [
    ("cover", "pictures-cover", (96., 144.)),
    ("hero", "pictures-background", (240., 78.)),
    ("logo", "pictures-logo", (180., 70.)),
    ("icon", "pictures-icon", (64., 64.)),
];

/// A picture to choose from (`art.options`).
#[derive(Clone, Debug, Deserialize)]
struct Picture {
    url: String,
    thumb: String,
}

/// The dialog.
pub struct Pictures {
    engine: Arc<Engine>,
    game: i64,
    name: String,
    kind: &'static str,
    /// The choices of each kind, once asked (an error: none to show, and why).
    options: HashMap<&'static str, Result<Vec<Picture>, String>>,
    /// The small pictures fetched so far: address → file.
    thumbs: HashMap<String, PathBuf>,
    note: Option<&'static str>,
    error: Option<String>,
    busy: bool,
}

impl EventEmitter<DismissEvent> for Pictures {}

impl Pictures {
    pub fn new(engine: Arc<Engine>, game: i64, name: String, cx: &mut Context<Self>) -> Pictures {
        let mut p = Pictures {
            engine,
            game,
            name,
            kind: "cover",
            options: HashMap::new(),
            thumbs: HashMap::new(),
            note: None,
            error: None,
            busy: false,
        };
        p.show(KINDS[0].0, cx);
        p
    }

    /// The same as a tab of the game's settings: no frame, title or Close of its own.
    pub fn embedded(
        engine: Arc<Engine>,
        game: i64,
        name: String,
        cx: &mut Context<Self>,
    ) -> Pictures {
        Pictures::new(engine, game, name, cx)
    }

    /// Shows a kind's choices, asking for them the first time.
    fn show(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        self.kind = kind;
        self.note = None;
        if self.options.contains_key(kind) {
            cx.notify();
            return;
        }
        data::call(
            &self.engine,
            "art.options",
            json!({ "game": format!("#{}", self.game), "kind": kind }),
            cx,
            move |this: &mut Pictures, r: Result<Vec<Picture>, String>, cx| {
                if let Ok(list) = &r {
                    for p in list {
                        this.fetch(p.thumb.clone(), cx);
                    }
                }
                this.options.insert(kind, r);
            },
        );
        cx.notify();
    }

    /// Fetches a small picture into the art cache, to draw it.
    fn fetch(&self, url: String, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Fetched {
            path: PathBuf,
        }
        data::call(
            &self.engine,
            "art.fetch",
            json!({ "url": url }),
            cx,
            move |this: &mut Pictures, r: Result<Fetched, String>, _| {
                if let Ok(f) = r {
                    this.thumbs.insert(url, f.path);
                }
            },
        );
    }

    fn act(
        &mut self,
        action: &'static str,
        input: Value,
        note: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut input = input;
        input["game"] = format!("#{}", self.game).into();
        input["kind"] = self.kind.into();
        self.busy = true;
        self.error = None;
        data::call(
            &self.engine,
            action,
            input,
            cx,
            move |this: &mut Pictures, r: Result<Value, String>, _| {
                this.busy = false;
                match r {
                    Ok(_) => this.note = Some(note),
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }

    fn choice(&self, p: &Picture, (w, h): (f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let url = p.url.clone();
        div()
            .id(SharedString::from(format!("picture-{}", p.url)))
            .w(px(w))
            .h(px(h))
            .flex_none()
            .rounded_lg()
            .overflow_hidden()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            .cursor_pointer()
            .hover(|s| s.border_color(theme::accent()))
            .children(
                self.thumbs
                    .get(&p.thumb)
                    .map(|f| img(f.clone()).size_full().object_fit(ObjectFit::Contain)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.act(
                    "art.choose",
                    json!({ "picture": url }),
                    "pictures-chosen",
                    cx,
                )
            }))
            .into_any_element()
    }
}

impl Render for Pictures {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = div()
            .flex()
            .gap_1()
            .children(KINDS.iter().map(|&(kind, label, _)| {
                controls::button(SharedString::from(format!("pictures-{kind}")))
                    .small()
                    .label(t(label))
                    .when(self.kind == kind, |b| b.primary())
                    .when(self.kind != kind, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| this.show(kind, cx)))
            }));
        let size = KINDS
            .iter()
            .find(|(k, _, _)| *k == self.kind)
            .map_or((96., 144.), |(_, _, s)| *s);
        let choices: AnyElement = match self.options.get(self.kind) {
            None => div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t("pictures-loading"))
                .into_any_element(),
            // a key to give, say: a button that goes there
            Some(Err(e)) => div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(e.clone()),
                )
                .children(crate::goto::fix_button("pictures-fix", e))
                .into_any_element(),
            Some(Ok(list)) if list.is_empty() => div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t("pictures-none"))
                .into_any_element(),
            Some(Ok(list)) => {
                let list = list.clone();
                div()
                    .id("pictures-list")
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(list.iter().map(|p| self.choice(p, size, cx))),
                    )
                    .into_any_element()
            }
        };
        let mut body = vec![tabs.into_any_element(), choices];
        body.extend(self.note.map(|n| {
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t(n))
                .into_any_element()
        }));
        body.extend(error_line(self.error.as_ref()));
        modal(
            620.,
            crate::i18n::tf("pictures-title", &[("game", self.name.as_str().into())]),
            body,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::button("pictures-file")
                        .ghost()
                        .label(t("pictures-file"))
                        .off(self.busy)
                        .on_click(cx.listener(|_, _, _, cx| {
                            pick(
                                true,
                                t("pictures-file-prompt"),
                                cx,
                                |this: &mut Pictures, r, cx| match r {
                                    Ok(file) => this.act(
                                        "art.choose",
                                        json!({ "picture": file.display().to_string() }),
                                        "pictures-chosen",
                                        cx,
                                    ),
                                    Err(e) => this.error = Some(e),
                                },
                            )
                        })),
                )
                .child(
                    controls::button("pictures-store")
                        .ghost()
                        .label(t("pictures-store"))
                        .off(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.act("art.unchoose", json!({}), "pictures-back", cx)
                        })),
                )
                .child(div().flex_1())
                .child(
                    controls::button("pictures-done")
                        .primary()
                        .label(t("pictures-done"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .into_any_element(),
        )
    }
}
