//! The Files tab of a game's settings: where it's installed, moving, checking and repairing it, its
//! Windows folder ([`crate::backups`]), and taking it away.

use crate::backups::Backups;
use crate::controls::{self, Off as _};
use crate::data::{self, GameInfo};
use crate::downloads::error_note;
use crate::game_about::{self, About, Part};
use crate::help::{self, Label};
use crate::i18n::t;
use crate::menus;
use crate::pages::folder_link;
use crate::theme;
use crate::voices::Voices;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement, Render, Window, div,
    prelude::*, px,
};
use serde_json::Value;

/// The tab's parts, made when it's first shown.
pub struct Files {
    folder: Entity<Folder>,
    voices: Entity<Voices>,
    trouble: Entity<Trouble>,
    windows: Entity<Backups>,
    leave: Entity<Leave>,
}

impl Files {
    pub fn new(about: &Entity<About>, cx: &mut App) -> Files {
        Files {
            folder: game_about::part(about, cx, |_| Folder(about.clone())),
            voices: Voices::new(about, cx),
            trouble: game_about::part(about, cx, |_| Trouble {
                about: about.clone(),
                asked: false,
                said: None,
            }),
            windows: Backups::new(about, cx),
            leave: game_about::part(about, cx, |_| Leave(about.clone())),
        }
    }

    /// The parts the game has: none for one that has nothing on this computer.
    pub fn parts(&self, info: Option<&GameInfo>, cx: &App) -> Vec<Part> {
        let Some(info) = info else {
            return Vec::new();
        };
        let mut parts = Vec::new();
        let folders = folders(info).count();
        let installers = info.id_on("gog").is_some();
        if folders > 0 || installers {
            let mut words = Vec::new();
            if folders > 0 {
                words.extend([
                    t("game-files-where"),
                    t("game-files-folder"),
                    t("game-files-move"),
                    t("game-files-find"),
                ]);
            }
            if installers {
                words.extend([
                    t("game-files-installers"),
                    t("game-files-installers-detail"),
                ]);
            }
            let rows = folders + usize::from(installers);
            parts.push(Part::new(self.folder.clone(), rows, &words));
        }
        let installed = info.game.installed;
        if installed && self.voices.read(cx).any() {
            parts.push(Voices::part(&self.voices, cx));
        }
        if installed || self.windows.read(cx).any() {
            parts.push(Backups::part(&self.windows, cx));
        }
        if installed {
            parts.push(Part::new(
                self.trouble.clone(),
                2,
                &[
                    t("game-files-trouble"),
                    if info.cared_for() {
                        t("game-files-repair")
                    } else {
                        ""
                    },
                    t("game-files-report"),
                    t("game-files-trouble-find"),
                ],
            ));
        }
        if info.can_uninstall() || info.can_remove() {
            let what = [
                (info.can_uninstall(), t("game-files-uninstall")),
                (info.can_remove(), t("game-files-remove")),
            ];
            let words = what.map(|(can, word)| if can { word } else { "" });
            let words = [words[0], words[1], t("game-files-leave-find")];
            parts.push(Part::new(self.leave.clone(), 1, &words).apart());
        }
        parts
    }
}

/// The folders it's installed in, and how large each is. (An uninstalled copy keeps the path it had.)
fn folders(info: &GameInfo) -> impl Iterator<Item = &data::Copy> {
    let here = |c: &&data::Copy| c.installed && c.install_dir.is_some();
    info.copies.iter().filter(here)
}

/// [`game_about::row`] with a name that explains itself.
pub(crate) fn explained_row(
    label: Label,
    under: impl IntoElement,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(48.))
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(label)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(under),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(control),
        )
        .into_any_element()
}

fn small(id: &'static str, label: &'static str) -> Button {
    controls::button(id).ghost().small().label(label)
}

/// Asks which library it goes to.
fn ask_move(about: &Entity<About>, cx: &mut App) {
    let id = about.read(cx).id;
    game_about::in_library(about, cx, |l, cx| l.ask_move(id, cx));
}

/// Asks whether to uninstall it.
fn ask_uninstall(about: &Entity<About>, cx: &mut App) {
    let id = about.read(cx).id;
    game_about::in_library(about, cx, |l, cx| {
        l.confirm_uninstall = Some(id);
        l.ask_rest(id, cx);
    });
}

/// Asks whether to take it out of the library.
fn ask_remove(about: &Entity<About>, cx: &mut App) {
    let id = about.read(cx).id;
    game_about::in_library(about, cx, |l, cx| {
        l.confirm_remove = Some(id);
        l.ask_rest(id, cx);
    });
}

/// A game folder's menu: open it, its path, moving it, taking the game away.
fn folder_menu(
    menu: PopupMenu,
    about: &Entity<About>,
    dir: &str,
    movable: bool,
    cx: &App,
) -> PopupMenu {
    let a = about.read(cx);
    let busy = a.busy();
    let (uninstall, remove) = (
        a.info.as_ref().is_some_and(GameInfo::can_uninstall),
        a.info.as_ref().is_some_and(GameInfo::can_remove),
    );
    let mut menu = menu
        .item(menus::folder_item(dir))
        .item(menus::copy_item(t("game-files-copy-path"), dir));
    let act =
        |icon: Lucide, words: &'static str, danger: bool, run: fn(&Entity<About>, &mut App)| {
            let about = about.clone();
            controls::menu_item(Icon::new(icon), t(words), danger)
                .disabled(busy)
                .on_click(move |_, _, cx| run(&about, cx))
        };
    if movable {
        menu = menu.item(act(
            Lucide::FolderInput,
            "game-files-move-dots",
            false,
            ask_move,
        ));
    }
    if uninstall || remove {
        menu = menu.separator();
    }
    if uninstall {
        menu = menu.item(act(
            Lucide::Trash,
            "game-files-uninstall-dots",
            true,
            ask_uninstall,
        ));
    }
    if remove {
        menu = menu.item(act(
            Lucide::CircleMinus,
            "game-files-remove-dots",
            true,
            ask_remove,
        ));
    }
    menu
}

/// Where it's installed, and what GOG lets one keep of it.
struct Folder(Entity<About>);

impl Folder {
    fn folder(
        &self,
        copy: &data::Copy,
        only: bool,
        movable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let about = self.0.read(cx);
        let title = match only {
            true => t("game-files-folder").to_string(),
            false => data::store_label(&copy.store),
        };
        let dir = copy.install_dir.as_deref().unwrap_or_default();
        // moving, or something else is done to it; else how large it is
        let doing = about.doing().map(game_about::aside);
        let size = copy.size_bytes.filter(|_| doing.is_none()).map(|b| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(data::size(b))
        });
        let busy = about.busy();
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .children(doing)
            .children(size)
            .when(movable, |d| {
                d.child(
                    small("game-files-move", t("game-files-move-dots"))
                        .tooltip(t("game-files-move-tip"))
                        .off(busy)
                        .on_click(cx.listener(|this, _, _, cx| ask_move(&this.0, cx))),
                )
            });
        game_about::row(title, folder_link("game-files-folder", dir), control)
    }

    fn installers(&self, gog: String, cx: &mut Context<Self>) -> AnyElement {
        help::row(
            Label::new("game-files-installers-label", t("game-files-installers"))
                .detail(t("game-files-installers-detail"))
                .help(t("game-files-installers-help")),
            small("game-files-installers", t("game-files-installers-get")).on_click(cx.listener(
                move |this, _, _, cx| {
                    let (name, gog) = (this.0.read(cx).name.clone(), gog.clone());
                    game_about::in_shell(&this.0, cx, |s, cx| s.installers(name, gog, cx))
                },
            )),
        )
    }
}

impl Render for Folder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = self.0.read(cx);
        let can_move = about.can_move;
        let info = about.info.clone();
        let copies: Vec<data::Copy> = info.iter().flat_map(folders).cloned().collect();
        let movable = can_move && info.as_ref().is_some_and(GameInfo::cared_for);
        let gog = info.as_ref().and_then(|i| i.id_on("gog"));
        let gog = gog.map(|id| self.installers(id.to_string(), cx));
        let only = copies.len() == 1;
        let title = match copies.is_empty() {
            true => data::store_label("gog"),
            false => t("game-files-where").into(),
        };
        help::group(
            title,
            help::rows()
                .children(copies.iter().enumerate().map(|(n, c)| {
                    // the first is the one that moves
                    let movable = movable && n == 0;
                    let row = self.folder(c, only, movable, cx);
                    let about = self.0.clone();
                    let dir = c.install_dir.clone().unwrap_or_default();
                    menus::context(div().id(n).child(row), move |menu, _, cx| {
                        folder_menu(menu, &about, &dir, movable, cx)
                    })
                }))
                .children(gog),
        )
    }
}

/// For when it doesn't work.
struct Trouble {
    about: Entity<About>,
    /// A check was asked for here: what it came to is said here.
    asked: bool,
    /// What the last report came to: copied, or why not.
    said: Option<Result<&'static str, String>>,
}

impl Trouble {
    fn repair(&self, cx: &mut Context<Self>) -> AnyElement {
        let about = self.about.read(cx);
        let detail = about.doing().filter(|_| self.asked);
        let busy = about.busy();
        help::row(
            Label::new("game-files-repair-label", t("game-files-repair"))
                .detail(detail.unwrap_or(t("game-files-repair-detail").into()))
                .help(t("game-files-repair-help")),
            small("game-files-repair", t("game-files-repair-now"))
                .off(busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.asked = true;
                    let id = this.about.read(cx).id;
                    game_about::in_library(&this.about, cx, |l, cx| l.repair(id, cx));
                })),
        )
    }

    fn report(&self, cx: &mut Context<Self>) -> AnyElement {
        help::row(
            Label::new("game-files-report-label", t("game-files-report"))
                .detail(t("game-files-report-detail"))
                .help(t("game-files-report-help")),
            small("game-files-report", t("game-files-report-copy")).on_click(cx.listener(
                |this, _, _, cx| {
                    game_about::ask(
                        &this.about,
                        "game.report",
                        cx,
                        |this: &mut Trouble, r: Result<Value, String>, cx| {
                            this.said = Some(r.map(|v| {
                                let text = v["report"].as_str().unwrap_or_default().to_string();
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                                t("data-report-copied")
                            }));
                        },
                    )
                },
            )),
        )
    }
}

impl Render for Trouble {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = self.about.read(cx);
        let cared_for = about.info.as_ref().is_some_and(GameInfo::cared_for);
        let came = about.notice.clone().filter(|_| self.asked && !about.busy());
        let (note, error) = match &self.said {
            Some(Ok(said)) => (Some(*said), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, None),
        };
        help::group(
            t("game-files-trouble"),
            help::rows()
                .when(cared_for, |d| d.child(self.repair(cx)))
                .children(came.map(|n| help::note(n, theme::text_dim())))
                .child(self.report(cx))
                .children(note.map(|n| help::note(n, theme::text_dim())))
                .children(error_note(error)),
        )
    }
}

/// Taking it away: its files, or itself.
struct Leave(Entity<About>);

impl Render for Leave {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = self.0.read(cx);
        let busy = about.busy();
        let info = about.info.as_ref();
        let (uninstall, remove) = (
            info.is_some_and(GameInfo::can_uninstall),
            info.is_some_and(GameInfo::can_remove),
        );
        let danger = |id, label| {
            controls::button(id)
                .danger()
                .outline()
                .small()
                .label(label)
                .off(busy)
        };
        let uninstall = uninstall.then(|| {
            help::row(
                Label::new("game-files-uninstall-label", t("game-files-uninstall"))
                    .detail(t("game-files-uninstall-detail")),
                danger("game-files-uninstall", t("game-files-uninstall-dots"))
                    .on_click(cx.listener(|this, _, _, cx| ask_uninstall(&this.0, cx))),
            )
        });
        let remove = remove.then(|| {
            help::row(
                Label::new("game-files-remove-label", t("game-files-remove"))
                    .detail(t("game-files-remove-detail")),
                danger("game-files-remove", t("game-files-remove-dots"))
                    .on_click(cx.listener(|this, _, _, cx| ask_remove(&this.0, cx))),
            )
        });
        help::card().child(help::rows().children(uninstall).children(remove))
    }
}
