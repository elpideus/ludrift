//! A game's Windows folder ("prefix"), in its settings: where it is, its backups, putting one back,
//! and making it new with its saves kept (`prefix.info`, `prefix.backup`, `prefix.backups`,
//! `prefix.restore`, `prefix.reset`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::help::{self, Label};
use crate::i18n::t;
use crate::pages::folder_link;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, SharedString, Window,
    div, prelude::*,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Where it is (`prefix.info`).
#[derive(Clone, Debug, Deserialize)]
struct Prefix {
    path: String,
    /// `ludrift` or `steam`: whose it is.
    owner: String,
    exists: bool,
    size_bytes: u64,
}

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

/// The folder and its backups, on a card.
pub struct Backups {
    about: Entity<About>,
    /// None: on its way (its size is measured).
    prefix: Option<Prefix>,
    list: Option<Vec<Backup>>,
    /// The game was installed when they were asked for.
    installed: Option<bool>,
    /// Reset was pressed: it asks first.
    resetting: bool,
    busy: bool,
    note: Option<&'static str>,
    error: Option<String>,
}

impl Backups {
    pub fn new(about: &Entity<About>, cx: &mut App) -> Entity<Backups> {
        let installed = |about: &Entity<About>, cx: &App| {
            let info = about.read(cx).info.as_ref();
            info.map(|i| i.game.installed)
        };
        let now = installed(about, cx);
        game_about::part(about, cx, |cx| {
            // measuring the folder takes a while: only when it may be another one
            cx.subscribe(about, move |this: &mut Backups, about, _: &Fresh, cx| {
                let now = installed(&about, cx);
                if now != this.installed {
                    this.installed = now;
                    this.load(cx);
                }
            })
            .detach();
            let backups = Backups {
                about: about.clone(),
                prefix: None,
                list: None,
                installed: now,
                resetting: false,
                busy: false,
                note: None,
                error: None,
            };
            backups.load(cx);
            backups
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let backups = this.read(cx).list.as_ref().map_or(1, Vec::len);
        Part::new(
            this.clone(),
            backups + 3,
            &[
                t("backups-title"),
                t("backups-about"),
                t("backups-now"),
                t("backups-reset"),
                t("backups-find"),
            ],
        )
    }

    /// The game has one, or had one that was backed up.
    pub fn any(&self) -> bool {
        self.prefix.as_ref().is_some_and(|p| p.exists)
            || self.list.as_ref().is_some_and(|l| !l.is_empty())
    }

    fn load(&self, cx: &mut Context<Self>) {
        game_about::ask(
            &self.about,
            "prefix.info",
            cx,
            |this: &mut Backups, r: Result<Prefix, String>, _| match r {
                Ok(p) => this.prefix = Some(p),
                Err(e) => this.error = Some(e),
            },
        );
        game_about::ask(
            &self.about,
            "prefix.backups",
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
        self.busy = true;
        self.resetting = false;
        self.error = None;
        self.note = None;
        game_about::act(
            &self.about,
            action,
            input,
            cx,
            move |this: &mut Backups, r: Result<Value, String>, cx| {
                this.busy = false;
                match r {
                    Ok(_) => this.note = Some(t(done)),
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
            },
        );
        cx.notify();
    }

    /// Where it is. (When that can't be told, the reason stands under it.)
    fn folder(&self) -> Option<AnyElement> {
        if self.prefix.is_none() && self.error.is_some() {
            return None;
        }
        let row = self.prefix.as_ref().map(|p| match p.exists {
            true => game_about::row(
                t("backups-folder"),
                folder_link("backups-folder", &p.path),
                game_about::aside(data::size(p.size_bytes)),
            ),
            false => help::note(t("backups-no-folder"), theme::text_dim()),
        });
        Some(fade::swap("backups-where", row, || game_about::bones(1)).into_any_element())
    }

    fn row(&self, n: usize, b: &Backup, off: bool, cx: &mut Context<Self>) -> AnyElement {
        let file = b.file.clone();
        help::row(
            Label::new(format!("backup-{n}"), b.when()).detail(data::size(b.size_bytes)),
            controls::button(SharedString::from(format!("restore-{}", b.file)))
                .ghost()
                .small()
                .label(t("backups-restore"))
                .tooltip(t("backups-restore-hint"))
                .off(off)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let input = json!({ "backup": file });
                    this.act("prefix.restore", input, "backups-restored", cx)
                })),
        )
    }

    /// Whether to make it new.
    fn reset_question(&self, cx: &mut Context<Self>) -> AnyElement {
        help::plain(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(gpui_kit::px(180.))
                        .text_sm()
                        .child(t("backups-reset-ask")),
                )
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
                ),
        )
    }

    fn back_up(&self, off: bool, cx: &mut Context<Self>) -> AnyElement {
        help::row(
            Label::new("backups-now-label", t("backups-back-up")).detail(t("backups-about")),
            controls::button("backups-now")
                .ghost()
                .small()
                .label(t("backups-now"))
                .loading(self.busy)
                .off(off)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.act("prefix.backup", json!({}), "backups-made", cx)
                })),
        )
    }

    fn reset(&self, off: bool, cx: &mut Context<Self>) -> AnyElement {
        help::row(
            Label::new("backups-reset-label", t("backups-reset")).detail(t("backups-reset-detail")),
            controls::button("backups-reset")
                .ghost()
                .small()
                .label(t("backups-reset-dots"))
                .off(off)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.resetting = true;
                    cx.notify();
                })),
        )
    }
}

impl Render for Backups {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let off = self.busy || self.about.read(cx).busy();
        let list = self.list.clone().unwrap_or_default();
        let prefix = self.prefix.as_ref().filter(|p| p.exists);
        // Steam makes and keeps its own
        let ours = prefix.is_some_and(|p| p.owner == "ludrift");
        let back_up = prefix.is_some().then(|| self.back_up(off, cx));
        let reset = ours.then(|| match self.resetting {
            true => self.reset_question(cx),
            false => self.reset(off, cx),
        });
        help::group(
            t("backups-title"),
            help::rows()
                .children(self.folder())
                .children(back_up)
                .children(
                    list.iter()
                        .enumerate()
                        .map(|(n, b)| self.row(n, b, off, cx)),
                )
                .children(reset)
                .children(self.note.map(|n| help::note(n, theme::text_dim())))
                .children(error_note(self.error.as_ref())),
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
