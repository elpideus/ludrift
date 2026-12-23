//! The game a settings window is about, for the parts of the window that aren't the engine's settings
//! ([`crate::game_general`], [`crate::game_files`]). The window can be on its own, with Ludrift's at
//! another game or closed: so it keeps its own copy of what the library says of its game, and asks
//! again when that may have changed.

use crate::data::{self, GameInfo, Library};
use crate::play::State;
use crate::shell::Shell;
use crate::{fade, help, theme};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, EventEmitter, IntoElement,
    ParentElement, SharedString, Styled, Subscription, WeakEntity, div, px,
};
use ludrift_core::Engine;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

/// The game, as it is now.
pub struct About {
    pub engine: Arc<Engine>,
    pub id: i64,
    pub name: String,
    /// None: on its way.
    pub info: Option<GameInfo>,
    /// Why it couldn't be read.
    pub error: Option<String>,
    /// It was in the library, and isn't any more.
    pub gone: bool,
    /// What it's doing: played, worked on.
    pub state: State,
    /// What the last work on it came to, as its page says it.
    pub notice: Option<String>,
    /// Whether it's in the desktop's application menu; None: not known yet.
    pub menu: Option<InMenu>,
    /// There's another library it can move to.
    pub can_move: bool,
    /// Ludrift's window asks something about it: uninstall it, move it where?
    pub asking: bool,
    library: WeakEntity<Library>,
    pub shell: WeakEntity<Shell>,
    /// The library's list this was read from.
    listed: u64,
    /// The library itself told it (not only what the page showed when the window opened).
    told: bool,
    _library: Option<Subscription>,
}

/// Where a game stands in the desktop's application menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InMenu {
    /// Every installed game is there: nothing to pick.
    Every,
    There,
    Not,
}

/// It was read again: what belongs to it may have changed too.
pub struct Fresh;

impl EventEmitter<Fresh> for About {}

impl About {
    pub fn new(
        (id, name): (i64, String),
        library: &Entity<Library>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> About {
        let l = library.read(cx);
        let mut about = About {
            engine: l.engine().clone(),
            id,
            name,
            info: l.info.clone().filter(|i| i.game.id == id),
            error: None,
            gone: false,
            state: l.play.of(id, None),
            notice: None,
            menu: None,
            can_move: l.can_move(),
            asking: false,
            library: library.downgrade(),
            shell,
            listed: l.listed,
            told: false,
            _library: None,
        };
        about.menu = about.in_menu(library.read(cx));
        about._library = Some(cx.observe(library, |this, library, cx| this.follow(&library, cx)));
        about.load(cx);
        about
    }

    /// The library said something: about this game?
    fn follow(&mut self, library: &Entity<Library>, cx: &mut Context<Self>) {
        let l = library.read(cx);
        let state = l.play.of(self.id, None);
        let notice = l.notice.clone().filter(|_| l.selected == Some(self.id));
        let (listed, menu, can_move) = (l.listed, self.in_menu(l), l.can_move());
        // an answer being picked draws the question again
        let asking = self.asked(l);
        let was = (&self.state, &self.notice, self.menu, self.can_move);
        if (&state, &notice, menu, can_move) != was {
            self.state = state;
            self.notice = notice;
            self.menu = menu;
            self.can_move = can_move;
            cx.notify();
        }
        if asking || self.asking {
            self.asking = asking;
            cx.notify();
        }
        if listed != self.listed {
            self.listed = listed;
            self.load(cx);
        }
    }

    fn asked(&self, l: &Library) -> bool {
        let about = [
            l.confirm_uninstall,
            l.confirm_remove,
            l.choice.as_ref().map(|c| c.game),
        ];
        about.contains(&Some(self.id))
    }

    fn in_menu(&self, l: &Library) -> Option<InMenu> {
        let (menu, info) = l.menu.as_ref().zip(self.info.as_ref())?;
        Some(match (menu.every, menu.has(info)) {
            (true, _) => InMenu::Every,
            (_, true) => InMenu::There,
            _ => InMenu::Not,
        })
    }

    /// Asks the library about it again.
    pub fn load(&self, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": data::reference(self.id) });
        data::call(
            &self.engine,
            "game.info",
            game,
            cx,
            |this: &mut About, r: Result<GameInfo, String>, cx| {
                match r {
                    Ok(info) => {
                        this.name = info.game.name.clone();
                        this.info = Some(info);
                        this.error = None;
                        this.told = true;
                        // which of the menu's entries is its own is known by its copies
                        if let Some(l) = this.library.upgrade() {
                            this.menu = this.in_menu(l.read(cx));
                        }
                    }
                    Err(_) if this.told => this.gone = true,
                    // what the page showed stands
                    Err(_) if this.info.is_some() => {}
                    Err(e) => this.error = Some(e),
                }
                cx.emit(Fresh);
            },
        );
    }

    /// The folder it's installed in.
    pub fn folder(&self) -> Option<&str> {
        self.info.as_ref()?.folder()
    }

    /// What's done to its files now, and how far: "Moving… 42%".
    pub fn doing(&self) -> Option<String> {
        let State::Working(what, far) = &self.state else {
            return None;
        };
        let label = crate::jobs::label(what);
        Some(match far {
            Some(far) => format!("{label} {}%", (far * 100.).floor()),
            None => label.to_string(),
        })
    }

    /// Whether something is done with it now: played, or worked on.
    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }
}

/// Runs an action on the game (its input's `game` is filled in), then asks about the game again.
pub fn act<V: 'static, T: DeserializeOwned + Send + 'static>(
    about: &Entity<About>,
    action: &'static str,
    mut input: Value,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Result<T, String>, &mut Context<V>) + 'static,
) {
    let a = about.read(cx);
    let engine = a.engine.clone();
    input["game"] = data::reference(a.id).into();
    let about = about.downgrade();
    data::call(&engine, action, input, cx, move |this: &mut V, r, cx| {
        done(this, r, cx);
        about.update(cx, |a, cx| a.load(cx)).ok();
    });
}

/// Asks something about the game, that changes nothing.
pub fn ask<V: 'static, T: DeserializeOwned + Send + 'static>(
    about: &Entity<About>,
    action: &'static str,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Result<T, String>, &mut Context<V>) + 'static,
) {
    let a = about.read(cx);
    let engine = a.engine.clone();
    let game = serde_json::json!({ "game": data::reference(a.id) });
    data::call(&engine, action, game, cx, done);
}

/// Has Ludrift's window ask or do something about the game, at its page. With that window closed, it
/// opens there instead.
pub fn in_library(
    about: &Entity<About>,
    cx: &mut App,
    f: impl FnOnce(&mut Library, &mut Context<Library>),
) {
    let a = about.read(cx);
    let (id, info) = (a.id, a.info.clone());
    let there = a.library.clone().update(cx, |l, cx| {
        if let Some(info) = info {
            l.select_known(info, cx);
        }
        f(l, cx);
        cx.notify();
    });
    if there.is_err() {
        let at = crate::open::Open::game(Some(data::reference(id)));
        crate::app::show_window(at, cx);
    }
}

/// Opens something about the game over Ludrift's window (a dialog of its own); with that window
/// closed, the game's page.
pub fn in_shell(
    about: &Entity<About>,
    cx: &mut App,
    f: impl FnOnce(&mut Shell, &mut Context<Shell>),
) {
    let a = about.read(cx);
    let id = a.id;
    if a.shell.clone().update(cx, f).is_err() {
        let at = crate::open::Open::game(Some(data::reference(id)));
        crate::app::show_window(at, cx);
    }
}

/// The game's page in Ludrift's window asks everything again: it was said to be another game.
pub fn page_again(about: &Entity<About>, cx: &mut App) {
    let a = about.read(cx);
    let id = a.id;
    a.library
        .clone()
        .update(cx, |l, cx| l.load_page_again(id, cx))
        .ok();
}

/// One group of a tab: a view of its own.
pub struct Part {
    /// The words a search finds it by.
    pub words: String,
    /// How many rows it has, for laying the groups out in two columns.
    pub rows: usize,
    /// Under the others, set apart: it takes the game away.
    pub apart: bool,
    pub view: AnyView,
}

impl Part {
    pub fn new(view: impl Into<AnyView>, rows: usize, words: &[&str]) -> Part {
        Part {
            words: words.join(" "),
            rows,
            apart: false,
            view: view.into(),
        }
    }

    pub fn apart(mut self) -> Part {
        self.apart = true;
        self
    }
}

/// Makes a part's view, which draws itself again when the game changes.
pub fn part<V: 'static>(
    about: &Entity<About>,
    cx: &mut App,
    make: impl FnOnce(&mut Context<V>) -> V,
) -> Entity<V> {
    cx.new(|cx| {
        cx.observe(about, |_, _, cx| cx.notify()).detach();
        make(cx)
    })
}

/// A few quiet words before a row's button, such as a size.
pub fn aside(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(theme::text_dim())
        .child(text.into())
}

/// A row with something of its own under its name (a folder that opens, a path), and its control.
pub fn row(
    title: impl Into<SharedString>,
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
                .child(div().text_sm().child(title.into()))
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

/// Rows to come, on a card.
pub fn bones(rows: usize) -> AnyElement {
    help::rows()
        .children((0..rows).map(|_| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .h(px(48.))
                .px_3()
                .border_t_1()
                .border_color(theme::edge())
                .child(fade::bone().w(px(140.)).h(px(12.)))
                .child(fade::bone().w(px(72.)).h(px(12.)))
        }))
        .into_any_element()
}
