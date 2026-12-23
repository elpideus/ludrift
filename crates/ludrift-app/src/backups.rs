//! A game's Windows folder ("prefix"): its backups, putting one back, and making it new with its saves
//! kept (`prefix.backup`, `prefix.backups`, `prefix.restore`, `prefix.reset`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_line;
use crate::i18n::{t, tf};
use crate::panels::modal;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, Context, DismissEvent, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// A backup (`prefix.backups`).
#[derive(Clone, Debug, Deserialize)]
struct Backup {
    file: String,
    size_bytes: u64,
}

impl Backup {
    /// When it was made, as its name says: "2026-12-15 01.45.09".
    fn when(&self) -> String {
        let name = self.file.rsplit('/').next().unwrap_or(&self.file);
        let stamp = name.split(".tar").next().unwrap_or(name);
        // 2026-12-15 01.45.09 → 2026-12-15 01:45
        match stamp.split_once(' ') {
            Some((day, time)) => format!(
                "{day} {}",
                time.replacen('.', ":", 1).split('.').next().unwrap_or(time)
            ),
            None => stamp.to_string(),
        }
    }
}

/// The dialog.
pub struct Backups {
    engine: Arc<Engine>,
    game: i64,
    name: String,
    list: Option<Vec<Backup>>,
    /// Reset was pressed: it asks first.
    resetting: bool,
    busy: bool,
    note: Option<String>,
    error: Option<String>,
}

impl EventEmitter<DismissEvent> for Backups {}

impl Backups {
    pub fn new(engine: Arc<Engine>, game: i64, name: String, cx: &mut Context<Self>) -> Backups {
        let b = Backups {
            engine,
            game,
            name,
            list: None,
            resetting: false,
            busy: false,
            note: None,
            error: None,
        };
        b.load(cx);
        b
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "prefix.backups",
            json!({ "game": format!("#{}", self.game) }),
            cx,
            |this: &mut Backups, r: Result<Vec<Backup>, String>, _| match r {
                Ok(l) => this.list = Some(l),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn act(
        &mut self,
        action: &'static str,
        input: Value,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut input = input;
        input["game"] = format!("#{}", self.game).into();
        self.busy = true;
        self.resetting = false;
        self.error = None;
        self.note = None;
        data::call(
            &self.engine,
            action,
            input,
            cx,
            move |this: &mut Backups, r: Result<Value, String>, cx| {
                this.busy = false;
                match r {
                    Ok(_) => this.note = Some(t(done).into()),
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
            },
        );
        cx.notify();
    }

    fn row(&self, b: &Backup, cx: &mut Context<Self>) -> AnyElement {
        let file = b.file.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_lg()
            .border_1()
            .border_color(theme::edge())
            .child(div().flex_1().text_sm().child(b.when()))
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(data::size(b.size_bytes)),
            )
            .child(
                controls::button(SharedString::from(format!("restore-{}", b.file)))
                    .ghost()
                    .small()
                    .label(t("backups-restore"))
                    .tooltip(t("backups-restore-hint"))
                    .off(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(
                            "prefix.restore",
                            json!({ "backup": file }),
                            "backups-restored",
                            cx,
                        )
                    })),
            )
            .into_any_element()
    }
}

impl Render for Backups {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list: AnyElement = match &self.list {
            None => div().into_any_element(),
            Some(l) if l.is_empty() => div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t("backups-none"))
                .into_any_element(),
            Some(l) => {
                let l = l.clone();
                div()
                    .id("backups-list")
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(l.iter().map(|b| self.row(b, cx))),
                    )
                    .into_any_element()
            }
        };
        let mut body = vec![
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(t("backups-about"))
                .into_any_element(),
            list,
        ];
        if self.resetting {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .rounded_lg()
                    .bg(theme::card())
                    .child(div().flex_1().text_sm().child(t("backups-reset-ask")))
                    .child(
                        controls::button("backups-reset-no")
                            .ghost()
                            .small()
                            .label(t("backups-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.resetting = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        controls::button("backups-reset-yes")
                            .danger()
                            .small()
                            .label(t("backups-reset"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.act("prefix.reset", json!({}), "backups-was-reset", cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        body.extend(self.note.clone().map(|n| {
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(n)
                .into_any_element()
        }));
        body.extend(error_line(self.error.as_ref()));
        modal(
            520.,
            tf("backups-title", &[("game", self.name.as_str().into())]),
            body,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::button("backups-now")
                        .ghost()
                        .label(t("backups-now"))
                        .loading(self.busy)
                        .off(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.act("prefix.backup", json!({}), "backups-made", cx)
                        })),
                )
                .child(
                    controls::button("backups-reset")
                        .ghost()
                        .label(t("backups-reset-dots"))
                        .off(self.busy || self.resetting)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.resetting = true;
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    controls::button("backups-done")
                        .primary()
                        .label(t("backups-done"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_tells_when_it_was_made() {
        let b = Backup {
            file: "/g/Backups/Prefixes/Doom/2026-12-15 01.45.09.tar.zst".into(),
            size_bytes: 1,
        };
        assert_eq!(b.when(), "2026-12-15 01:45");
    }
}
