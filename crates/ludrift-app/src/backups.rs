//! A game's Windows folder ("prefix"), in its settings: where it is, its backups, putting one back,
//! deleting one, and making it new with its saves kept (`prefix.info`, `prefix.backup`,
//! `prefix.backups`, `prefix.restore`, `prefix.delete-backup`, `prefix.reset`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::game_files::explained_row;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::menus;
use crate::pages::folder_link;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, IntoElement, ParentElement, Render,
    SharedString, WeakEntity, Window, div, prelude::*,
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
    /// When it was made, as its name says ("2026-12-15 01.45.09"), by the clock here.
    fn when(&self) -> String {
        let name = self.file.rsplit('/').next().unwrap_or(&self.file);
        let stamp = name.split(".tar").next().unwrap_or(name);
        // 2026-12-15 01.45.09 → 2026-12-15 01:45
        let time = stamp.replacen('.', ":", 1);
        let time = time.split('.').next().unwrap_or(&time);
        ludrift_core::local::parse(time).map_or_else(|| stamp.to_string(), data::when)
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
    /// The backup whose deletion was asked for (its file): it asks first.
    deleting: Option<String>,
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
                deleting: None,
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
        self.deleting = None;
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

    fn back_up_now(&mut self, cx: &mut Context<Self>) {
        self.act("prefix.backup", json!({}), "backups-made", cx)
    }

    fn put_back(&mut self, file: String, cx: &mut Context<Self>) {
        self.act(
            "prefix.restore",
            json!({ "backup": file }),
            "backups-restored",
            cx,
        )
    }

    /// Asks whether to make it new.
    fn ask_reset(&mut self, cx: &mut Context<Self>) {
        self.deleting = None;
        self.resetting = true;
        cx.notify();
    }

    /// Asks whether to delete a backup.
    fn ask_delete(&mut self, file: String, cx: &mut Context<Self>) {
        self.resetting = false;
        self.deleting = Some(file);
        cx.notify();
    }

    /// No new action is begun while one runs, or while the game does.
    fn off(&self, cx: &App) -> bool {
        self.busy || self.about.read(cx).busy()
    }

    /// Where it is. (When that can't be told, the reason stands under it.)
    fn folder(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.prefix.is_none() && self.error.is_some() {
            return None;
        }
        let this = cx.entity().downgrade();
        let row = self.prefix.as_ref().map(|p| match p.exists {
            true => {
                let help = match p.owner.as_str() {
                    "steam" => t("backups-folder-help-steam"),
                    _ => t("backups-folder-help"),
                };
                let row = explained_row(
                    Label::new("backups-folder-label", t("backups-folder")).help(help),
                    folder_link("backups-folder", &p.path),
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(data::size(p.size_bytes)),
                );
                menus::context(
                    div().id("backups-folder-row").child(row),
                    move |menu, _, cx| folder_menu(menu, &this, cx),
                )
                .into_any_element()
            }
            false => help::note(t("backups-no-folder"), theme::text_dim()),
        });
        Some(fade::swap("backups-where", row, || game_about::bones(1)).into_any_element())
    }

    fn row(&self, n: usize, b: &Backup, off: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let file = b.file.clone();
        let this = cx.entity().downgrade();
        let row = help::row(
            Label::new(format!("backup-{n}"), b.when()),
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .pr_1()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(data::size(b.size_bytes)),
                )
                .child(
                    controls::button(SharedString::from(format!("restore-{}", b.file)))
                        .ghost()
                        .small()
                        .label(t("backups-restore"))
                        .tooltip(t("backups-restore-hint"))
                        .off(off)
                        .on_click(cx.listener({
                            let file = file.clone();
                            move |this, _, _, cx| this.put_back(file.clone(), cx)
                        })),
                )
                .child(
                    controls::button(SharedString::from(format!("delete-{}", b.file)))
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Trash))
                        .tooltip(t("backups-delete-tip"))
                        .off(self.busy)
                        .on_click(cx.listener({
                            let file = file.clone();
                            move |this, _, _, cx| this.ask_delete(file.clone(), cx)
                        })),
                ),
        );
        let menu = menus::context(
            div()
                .id(ElementId::NamedInteger("backup-row".into(), n as u64))
                .child(row),
            {
                let file = file.clone();
                move |menu, _, cx| backup_menu(menu, &this, &file, cx)
            },
        )
        .into_any_element();
        let mut out = vec![menu];
        if self.deleting.as_ref() == Some(&file) {
            out.push(self.delete_question(b, cx));
        }
        out
    }

    /// A question under a row: what would happen, Cancel, and the button that does it.
    fn question(
        &self,
        id: &'static str,
        text: String,
        yes: &'static str,
        no: impl Fn(&mut Backups) + 'static,
        go: impl Fn(&mut Backups, &mut Context<Backups>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                        .child(text),
                )
                .child(
                    controls::button(SharedString::from(format!("{id}-no")))
                        .ghost()
                        .small()
                        .label(t("backups-cancel"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            no(this);
                            cx.notify();
                        })),
                )
                .child(
                    controls::button(SharedString::from(format!("{id}-yes")))
                        .danger()
                        .small()
                        .label(t(yes))
                        .on_click(cx.listener(move |this, _, _, cx| go(this, cx))),
                ),
        )
    }

    fn delete_question(&self, b: &Backup, cx: &mut Context<Self>) -> AnyElement {
        let file = b.file.clone();
        self.question(
            "backups-delete",
            tf("backups-delete-ask", &[("when", b.when().into())]),
            "backups-delete-yes",
            |this| this.deleting = None,
            move |this, cx| {
                let input = json!({ "backup": file });
                this.act("prefix.delete-backup", input, "backups-deleted", cx)
            },
            cx,
        )
    }

    /// Whether to make it new.
    fn reset_question(&self, cx: &mut Context<Self>) -> AnyElement {
        self.question(
            "backups-reset-ask",
            t("backups-reset-ask").into(),
            "backups-reset",
            |this| this.resetting = false,
            |this, cx| this.act("prefix.reset", json!({}), "backups-was-reset", cx),
            cx,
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
                .on_click(cx.listener(|this, _, _, cx| this.back_up_now(cx))),
        )
    }

    fn reset(&self, off: bool, cx: &mut Context<Self>) -> AnyElement {
        help::row(
            Label::new("backups-reset-label", t("backups-reset"))
                .detail(t("backups-reset-detail"))
                .help(t("backups-reset-help")),
            controls::button("backups-reset")
                .ghost()
                .small()
                .label(t("backups-reset-dots"))
                .off(off)
                .on_click(cx.listener(|this, _, _, cx| this.ask_reset(cx))),
        )
    }
}

impl Render for Backups {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let off = self.off(cx);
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
                .children(self.folder(cx))
                .children(back_up)
                .children(
                    list.iter()
                        .enumerate()
                        .flat_map(|(n, b)| self.row(n, b, off, cx))
                        .collect::<Vec<_>>(),
                )
                .children(reset)
                .children(self.note.map(|n| help::note(n, theme::text_dim())))
                .children(error_note(self.error.as_ref())),
        )
    }
}

/// The Windows folder's menu: open it, its path, a backup, making it new.
fn folder_menu(menu: PopupMenu, this: &WeakEntity<Backups>, cx: &App) -> PopupMenu {
    let Some(me) = this.upgrade() else {
        return menu;
    };
    let me = me.read(cx);
    let Some(p) = me.prefix.as_ref().filter(|p| p.exists) else {
        return menu;
    };
    let (off, ours) = (me.off(cx), p.owner == "ludrift");
    let menu = menu
        .item(menus::folder_item(p.path.clone()))
        .item(menus::copy_item(t("backups-copy-path"), p.path.clone()))
        .separator();
    let back = this.clone();
    let menu = menu.item(
        controls::menu_item(Icon::new(Lucide::Archive), t("backups-now"), false)
            .disabled(off)
            .on_click(move |_, _, cx| {
                back.update(cx, |b, cx| b.back_up_now(cx)).ok();
            }),
    );
    if !ours {
        return menu;
    }
    let reset = this.clone();
    menu.separator().item(
        controls::menu_item(Icon::new(Lucide::RotateCcw), t("backups-reset-dots"), true)
            .disabled(off)
            .on_click(move |_, _, cx| {
                reset.update(cx, |b, cx| b.ask_reset(cx)).ok();
            }),
    )
}

/// A backup's menu: put it back, its file, delete it.
fn backup_menu(menu: PopupMenu, this: &WeakEntity<Backups>, file: &str, cx: &App) -> PopupMenu {
    let Some(me) = this.upgrade() else {
        return menu;
    };
    let me = me.read(cx);
    let (off, busy) = (me.off(cx), me.busy);
    let (put, gone, a, b) = (
        this.clone(),
        this.clone(),
        file.to_string(),
        file.to_string(),
    );
    menu.item(
        controls::menu_item(
            Icon::new(Lucide::ArchiveRestore),
            t("backups-restore"),
            false,
        )
        .disabled(off)
        .on_click(move |_, _, cx| {
            put.update(cx, |p, cx| p.put_back(a.clone(), cx)).ok();
        }),
    )
    .item(menus::folder_item(file))
    .item(menus::copy_item(t("backups-copy-path"), file))
    .separator()
    .item(
        controls::menu_item(Icon::new(Lucide::Trash), t("backups-delete-dots"), true)
            .disabled(busy)
            .on_click(move |_, _, cx| {
                gone.update(cx, |g, cx| g.ask_delete(b.clone(), cx)).ok();
            }),
    )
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
        assert_eq!(b.when(), "15 Dec 2026, 01:45");
        let other = Backup {
            file: "/g/Backups/Prefixes/Doom/mine.tar.zst".into(),
            size_bytes: 1,
        };
        assert_eq!(other.when(), "mine");
    }
}
