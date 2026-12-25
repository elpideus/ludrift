//! Which program starts one of your own games (`game.program`), in its settings: the one that does,
//! and the likely ones to pick from, or any other file.

use crate::add_game::Program as Likely;
use crate::add_game::short_paths;
use crate::controls::{self, Off as _};
use crate::downloads::{error_note, pick};
use crate::fade;
use crate::game_about::{self, About, Part};
use crate::game_files::explained_row;
use crate::help::{self, Label};
use crate::i18n::t;
use crate::libraries::shown;
use crate::menus;
use crate::panels::radio;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, ParentElement, Render, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Program {
    about: Entity<About>,
    /// Another one is being picked, among these (none: still looked for).
    picking: Option<Option<Vec<Likely>>>,
    error: Option<String>,
    busy: bool,
}

impl Program {
    pub fn new(about: &Entity<About>, cx: &mut App) -> Entity<Program> {
        game_about::part(about, cx, |_| Program {
            about: about.clone(),
            picking: None,
            error: None,
            busy: false,
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let likely = this
            .read(cx)
            .picking
            .as_ref()
            .map_or(0, |p| p.as_ref().map_or(1, Vec::len) + 1);
        Part::new(
            this.clone(),
            1 + likely,
            &[t("game-program-title"), t("game-program-find")],
        )
    }

    /// The program that starts the game now.
    fn now(&self, cx: &App) -> Option<PathBuf> {
        let info = self.about.read(cx).info.as_ref()?;
        info.own.as_ref()?.program.clone()
    }

    /// Looks for the programs that may start it.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.picking = Some(None);
        self.error = None;
        game_about::ask(
            &self.about,
            "game.programs",
            cx,
            |this: &mut Program, r: Result<Vec<Likely>, String>, _| {
                if this.picking.is_none() {
                    return;
                }
                this.picking = Some(Some(r.unwrap_or_else(|e| {
                    this.error = Some(e);
                    Vec::new()
                })));
            },
        );
        cx.notify();
    }

    fn set(&mut self, program: &Path, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        game_about::act(
            &self.about,
            "game.program",
            json!({ "program": program }),
            cx,
            |this: &mut Program, r: Result<Value, String>, _| {
                this.busy = false;
                match r {
                    Ok(_) => this.picking = None,
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }

    /// `short`: its path without the folders all of them share.
    fn row(
        &self,
        n: usize,
        p: &Likely,
        short: String,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = p.path.clone();
        let (this, menu_path) = (cx.entity().downgrade(), p.path.clone());
        let row = div()
            .id(ElementId::NamedInteger("game-program".into(), n as u64))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover()))
            .child(radio(on))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().truncate().child(p.name.clone()))
                    .child(
                        controls::line(SharedString::from(format!("game-program-path-{n}")), short)
                            .path()
                            .text_xs()
                            .text_color(theme::text_dim()),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set(&path, cx)));
        menus::context(row, move |menu, _, _| row_menu(menu, &this, &menu_path, on))
            .into_any_element()
    }

    /// The likely ones, and any other file.
    fn choices(&self, now: Option<&Path>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let likely = self.picking.as_ref()?.clone();
        let rows = likely.map(|list| {
            let paths: Vec<&Path> = list.iter().map(|p| p.path.as_path()).collect();
            let rows = list.iter().zip(short_paths(&paths)).enumerate();
            help::rows()
                .children(rows.map(|(n, (p, short))| {
                    self.row(n, p, short, now == Some(p.path.as_path()), cx)
                }))
                .into_any_element()
        });
        let other = controls::button("game-program-other")
            .small()
            .label(t("game-program-other"))
            .off(self.busy)
            .on_click(cx.listener(|_, _, _, cx| {
                pick(
                    true,
                    t("game-program-prompt"),
                    cx,
                    |this: &mut Program, r, cx| match r {
                        Ok(file) => this.set(&file, cx),
                        Err(e) => this.error = Some(e),
                    },
                )
            }));
        let close = controls::button("game-program-cancel")
            .ghost()
            .small()
            .label(t("game-program-cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.picking = None;
                this.error = None;
                cx.notify();
            }));
        Some(
            div()
                .flex()
                .flex_col()
                .when(rows.is_some() || self.error.is_none(), |d| {
                    d.child(fade::swap("game-programs", rows, || game_about::bones(2)))
                })
                .child(help::plain(
                    div()
                        .w_full()
                        .flex()
                        .justify_between()
                        .child(other)
                        .child(close),
                ))
                .into_any_element(),
        )
    }
}

impl Render for Program {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now(cx);
        let path = match &now {
            Some(p) => shown(&p.display().to_string()),
            None => t("game-program-none").to_string(),
        };
        let change = controls::button("game-program-change")
            .small()
            .label(t("game-program-change"))
            .loading(self.busy)
            .off(self.busy || self.picking.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.look(cx)));
        let starts = explained_row(
            Label::new("game-program-starts", t("game-program-starts"))
                .help(t("game-program-starts-help")),
            controls::line("game-program-now", path).path(),
            change,
        );
        let this = cx.entity().downgrade();
        let program = now.clone();
        let starts = menus::context(
            div().id("game-program-starts-row").child(starts),
            move |menu, _, cx| starts_menu(menu, &this, program.as_deref(), cx),
        );
        help::group(
            t("game-program-title"),
            help::rows()
                .child(starts)
                .children(self.choices(now.as_deref(), cx))
                .children(error_note(self.error.as_ref())),
        )
    }
}

/// The menu of what starts it now: its folder, its path, another one.
fn starts_menu(
    menu: PopupMenu,
    this: &WeakEntity<Program>,
    now: Option<&Path>,
    cx: &App,
) -> PopupMenu {
    let Some(me) = this.upgrade() else {
        return menu;
    };
    let me = me.read(cx);
    let menu = match now {
        Some(p) => {
            let path = p.display().to_string();
            menu.item(menus::folder_item(path.clone()))
                .item(menus::copy_item(t("game-program-copy-path"), path))
                .separator()
        }
        None => menu,
    };
    let change = this.clone();
    menu.item(
        controls::menu_item(Icon::new(Lucide::Pencil), t("game-program-change"), false)
            .disabled(me.busy || me.picking.is_some())
            .on_click(move |_, _, cx| {
                change.update(cx, |p, cx| p.look(cx)).ok();
            }),
    )
}

/// The menu of a likely program: take it, its folder, its path.
fn row_menu(menu: PopupMenu, this: &WeakEntity<Program>, path: &Path, on: bool) -> PopupMenu {
    let menu = match on {
        true => menu,
        false => {
            let (take, file) = (this.clone(), path.to_path_buf());
            menu.item(
                controls::menu_item(Icon::new(Lucide::Check), t("game-program-use"), false)
                    .on_click(move |_, _, cx| {
                        take.update(cx, |p, cx| p.set(&file, cx)).ok();
                    }),
            )
        }
    };
    let text = path.display().to_string();
    menu.item(menus::folder_item(text.clone()))
        .item(menus::copy_item(t("game-program-copy-path"), text))
}
