//! A game's menu: what the "⋯" of its page lists, and a right click on the game wherever it shows
//! ([`around`]). It acts on the game it was opened on, whichever is on the page.
//!
//! It opens at once with what the window knows. The rest (a game's folder, its ways to start) is
//! known only of the game on the page: it's asked for as the menu opens, and joins it. What depends
//! on it is left out until then, so no line speaks of another game.

use crate::controls::{self, menu_choice, menu_item};
use crate::data::{self, Game, GameInfo, Library};
use crate::game_about::InMenu;
use crate::i18n::{t, tf};
use crate::jobs::{Job, Jobs};
use crate::menus;
use crate::play::State;
use crate::shell::{STATUSES, Shell};
use crate::theme;
use crate::ways::Way;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::{ContextMenu, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    App, Context, InteractiveElement, ParentElement, SharedString, Styled, WeakEntity, Window, div,
    prelude::*, px, rems,
};
use ludrift_core::{Caller, Engine};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;

/// What there is to do with a game now: what its page's big button does, and its menu's first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Main {
    /// One of your own that nothing starts: its program is asked for.
    ChooseProgram,
    Play,
    Install,
    /// The user is done with its installer's own window.
    Continue,
    Resume,
    Stop,
}

impl Main {
    /// `None`: it's busy with something that ends by itself.
    pub(crate) fn of(state: &State, installed: bool, no_program: bool) -> Option<Main> {
        Some(match state {
            State::Idle if no_program => Main::ChooseProgram,
            State::Idle if installed => Main::Play,
            State::Idle => Main::Install,
            State::Running(..) => Main::Stop,
            State::Working("installer", _) => Main::Continue,
            State::Working("paused", _) => Main::Resume,
            _ => return None,
        })
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            Main::ChooseProgram => t("pages-choose-program"),
            Main::Play => t("pages-play"),
            Main::Install => t("pages-install"),
            Main::Continue => t("pages-continue"),
            Main::Resume => t("downloads-resume"),
            Main::Stop => t("pages-stop"),
        }
    }

    pub(crate) fn icon(self) -> Icon {
        match self {
            Main::Play | Main::Resume => Icon::new(IconName::Play),
            Main::Install => Icon::new(Lucide::Download),
            Main::Stop => Icon::new(Lucide::CircleStop),
            Main::ChooseProgram => Icon::new(Lucide::AppWindow),
            Main::Continue => Icon::new(Lucide::ChevronRight),
        }
    }

    /// Does it. `program`: what starts one of your own games now.
    pub(crate) fn take(
        self,
        game: (i64, String),
        program: Option<PathBuf>,
        shell: &mut Shell,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let id = game.0;
        if self == Main::ChooseProgram {
            return shell.program_of(game, program, window, cx);
        }
        shell.library.update(cx, |l, cx| match self {
            Main::Play => l.launch(id, cx),
            Main::Install => l.install(id, cx),
            Main::Continue => l.installer_done(id, cx),
            Main::Resume => l.in_line(id, "downloads.resume", cx),
            Main::Stop => {
                // Ludrift asks first: unsaved progress goes
                l.confirm_stop = Some(id);
                cx.notify();
            }
            Main::ChooseProgram => {}
        });
    }
}

/// What a game does now, and the download of its next version beside it (it can be played
/// meanwhile).
pub(crate) fn doing<'a>(
    game: &Game,
    library: &Library,
    jobs: &'a Jobs,
) -> (State, Option<&'a Job>) {
    let (beside, job) = match jobs.get(&game.name) {
        Some(j) if j.beside() => (Some(j), None),
        job => (None, job),
    };
    let job = job.map(|j| (j.doing(), (j.total > 0).then(|| j.fraction())));
    (library.play.of(game.id, job), beside)
}

/// A collection of the library (`collections.list`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Collection {
    name: String,
    /// It fills itself, by its rules.
    smart: bool,
}

/// What the menu knows of its game.
#[derive(Clone, Debug, PartialEq)]
struct Facts {
    game: Game,
    state: State,
    /// The version it can get before its release.
    ahead: Option<String>,
    /// None: not known yet.
    info: Option<GameInfo>,
    ways: Vec<Way>,
    /// The collections one puts games in by hand; none: not known yet.
    collections: Option<Vec<String>>,
    app_menu: Option<InMenu>,
    can_move: bool,
    /// A Windows folder is there to open: as the kind of game says, until it was looked for.
    windows_folder: bool,
    links: Vec<(SharedString, String)>,
}

/// Whether a game likely has a Windows folder. `native`: it runs on Linux by itself.
fn likely_windows(info: Option<&GameInfo>, native: Option<bool>) -> bool {
    match info {
        Some(info) => crate::pages::through_proton(info, native) != Some(false),
        None => native != Some(true),
    }
}

impl Facts {
    /// What the window knows at once.
    fn now(id: i64, library: &Library, jobs: &Jobs) -> Option<Facts> {
        let game = library.game(id)?.clone();
        let (state, beside) = doing(&game, library, jobs);
        let next = library.nexts.get(&id);
        let ahead = next
            .filter(|n| !n.ready && beside.is_none() && game.installed && game.update.is_none());
        let mut facts = Facts {
            ahead: ahead.map(|n| n.version.clone()),
            state,
            info: None,
            ways: library.ways.get(&id).cloned().unwrap_or_default(),
            collections: None,
            app_menu: None,
            can_move: library.can_move(),
            windows_folder: false,
            links: Vec::new(),
            game,
        };
        let info = library.info.clone().filter(|i| i.game.id == id);
        facts.learn(info, library);
        Some(facts)
    }

    /// The game's info came: what else rests on it.
    fn learn(&mut self, info: Option<GameInfo>, library: &Library) {
        let details = library.details.get(&self.game.id).and_then(|d| d.as_ref());
        let links = crate::pages::links_of(&self.game, info.as_ref(), details);
        self.links = links
            .into_iter()
            .map(|(_, name, url)| (name, url))
            .collect();
        self.app_menu =
            info.as_ref()
                .zip(library.menu.as_ref())
                .map(|(i, m)| match (m.every, m.has(i)) {
                    (true, _) => InMenu::Every,
                    (_, true) => InMenu::There,
                    _ => InMenu::Not,
                });
        let verdict = library.verdicts.get(&self.game.id).and_then(|v| v.as_ref());
        self.windows_folder = likely_windows(info.as_ref(), verdict.map(|v| v.native));
        self.info = info;
    }

    fn installed(&self) -> bool {
        self.game.installed
    }

    fn idle(&self) -> bool {
        self.state == State::Idle
    }

    fn main(&self) -> Option<Main> {
        let no_program = self.info.as_ref().is_some_and(GameInfo::needs_program);
        Main::of(&self.state, self.installed(), no_program)
    }
}

/// A line of the menu, in its order; the lines with more behind them open a menu of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Main(Main),
    Ways,
    Update,
    Ahead,
    Pause,
    /// Calls off its start, or what's done to its files.
    Cancel,
    Apart,
    Favourite,
    Status,
    Rating,
    Collections,
    Hide,
    Settings,
    Pictures,
    Files,
    Links,
    Copy,
    Uninstall,
    Remove,
}

/// The lines that apply: what can't be done isn't there.
fn lines(f: &Facts) -> Vec<Line> {
    let info = f.info.as_ref();
    let working = match f.state {
        State::Working(what, _) => Some(what),
        _ => None,
    };
    let of = |line: Line, there: bool| there.then_some(line);
    [
        f.main().map(Line::Main),
        of(Line::Ways, f.installed() && f.idle() && f.ways.len() > 1),
        of(
            Line::Update,
            f.installed() && f.idle() && f.game.update.is_some(),
        ),
        of(Line::Ahead, f.idle() && f.ahead.is_some()),
        of(Line::Pause, working.is_some_and(Job::pausable)),
        of(
            Line::Cancel,
            f.state == State::Starting || working.is_some_and(|w| w != "uninstall"),
        ),
        Some(Line::Apart),
        Some(Line::Favourite),
        Some(Line::Status),
        Some(Line::Rating),
        Some(Line::Collections),
        Some(Line::Apart),
        Some(Line::Settings),
        Some(Line::Pictures),
        of(Line::Files, !files(f).is_empty()),
        of(Line::Links, !f.links.is_empty()),
        Some(Line::Copy),
        Some(Line::Apart),
        Some(Line::Hide),
        of(Line::Uninstall, info.is_some_and(GameInfo::can_uninstall)),
        of(Line::Remove, info.is_some_and(GameInfo::can_remove)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What Files opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileLine {
    Folder,
    WindowsFolder,
    Repair,
    Move,
    Versions,
    Installers,
    ToAppMenu,
    FromAppMenu,
}

fn files(f: &Facts) -> Vec<FileLine> {
    let here = f.installed();
    let is = |what: fn(&GameInfo) -> bool| f.info.as_ref().is_some_and(what);
    let of = |line: FileLine, there: bool| there.then_some(line);
    [
        of(FileLine::Folder, is(|i| i.folder().is_some())),
        of(FileLine::WindowsFolder, here && f.windows_folder),
        of(FileLine::Repair, is(GameInfo::cared_for)),
        of(FileLine::Move, is(GameInfo::cared_for) && f.can_move),
        of(FileLine::Versions, is(GameInfo::has_versions)),
        of(FileLine::Installers, is(|i| i.id_on("gog").is_some())),
        of(FileLine::ToAppMenu, here && f.app_menu == Some(InMenu::Not)),
        of(FileLine::FromAppMenu, f.app_menu == Some(InMenu::There)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Gives what stands for a game its menu, on a right click. `el` needs an id of its own.
pub(crate) fn around<E>(el: E, id: i64, shell: WeakEntity<Shell>) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    menus::context(el, move |menu, window, cx| {
        let library = shell.read_with(cx, |s, _| s.library.downgrade());
        match library {
            Ok(library) => items(menu, id, &library, &shell, window, cx),
            Err(_) => menu,
        }
    })
}

/// The game's menu, into `menu`.
pub(crate) fn items(
    menu: PopupMenu,
    id: i64,
    library: &WeakEntity<Library>,
    shell: &WeakEntity<Shell>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(facts) = known(id, library, shell, cx) else {
        return menu;
    };
    ask(&facts, library, shell, window, cx);
    let at = Menu {
        facts,
        library: library.clone(),
        shell: shell.clone(),
    };
    at.fill(menu, window, cx)
}

fn known(
    id: i64,
    library: &WeakEntity<Library>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<Facts> {
    let (library, shell) = (library.upgrade()?, shell.upgrade()?);
    let jobs = shell.read(cx).jobs.read(cx);
    Facts::now(id, library.read(cx), jobs)
}

/// Asks the engine something; nothing when it can't say.
fn told<T: DeserializeOwned>(engine: &Engine, action: &str, input: &Value) -> Option<T> {
    let answer = engine.call(Caller::Window, action, input.clone()).ok()?;
    serde_json::from_value(answer).ok()
}

/// Asks what the window doesn't know of the game, and puts it in the open menu.
fn ask(
    facts: &Facts,
    library: &WeakEntity<Library>,
    shell: &WeakEntity<Shell>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) {
    let id = facts.game.id;
    let Ok(engine) = library.read_with(cx, |l, _| l.engine().clone()) else {
        return;
    };
    // what's in it is measured with it, which takes longer
    let folder = facts.installed().then(|| {
        let engine = engine.clone();
        cx.background_executor().spawn(async move {
            #[derive(Deserialize)]
            struct Prefix {
                exists: bool,
            }
            let game = json!({ "game": data::reference(id) });
            told::<Prefix>(&engine, "prefix.info", &game).map(|p| p.exists)
        })
    });
    let answers = cx.background_executor().spawn(async move {
        let game = json!({ "game": data::reference(id) });
        let collections: Option<Vec<Collection>> = told(&engine, "collections.list", &Value::Null);
        (
            told::<GameInfo>(&engine, "game.info", &game),
            told::<Vec<Way>>(&engine, "ways.list", &game),
            collections.map(|all| {
                let by_hand = all.into_iter().filter(|c| !c.smart);
                by_hand.map(|c| c.name).collect::<Vec<_>>()
            }),
        )
    });
    let (shown, library, shell) = (facts.clone(), library.clone(), shell.clone());
    cx.spawn_in(window, async move |menu, cx| {
        let (info, ways, collections) = answers.await;
        let told = menu.update_in(cx, |menu, window, cx| {
            if let Some(ways) = ways {
                // there at once the next time
                library.update(cx, |l, _| l.ways.insert(id, ways)).ok();
            }
            let mut facts = known(id, &library, &shell, cx)?;
            if let (Some(info), Some(l)) = (info, library.upgrade()) {
                facts.learn(Some(info), l.read(cx));
            }
            facts.collections = collections;
            // the same: an open line stays open
            if facts != shown {
                fill_again(menu, facts.clone(), &library, &shell, window, cx);
            }
            Some(facts)
        });
        let (Ok(Some(mut facts)), Some(folder)) = (told, folder) else {
            return;
        };
        let Some(there) = folder.await.filter(|there| *there != facts.windows_folder) else {
            return;
        };
        facts.windows_folder = there;
        menu.update_in(cx, |menu, window, cx| {
            fill_again(menu, facts, &library, &shell, window, cx)
        })
        .ok();
    })
    .detach();
}

/// Puts what's known now in the open menu.
fn fill_again(
    menu: &mut PopupMenu,
    facts: Facts,
    library: &WeakEntity<Library>,
    shell: &WeakEntity<Shell>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) {
    let at = Menu {
        facts,
        library: library.clone(),
        shell: shell.clone(),
    };
    menu.rebuild(window, cx, |menu, window, cx| at.fill(menu, window, cx));
}

/// An icon in the menu's own column, as far from the words as [`menu_item`]'s.
pub(crate) fn beside(icon: Icon) -> Icon {
    icon.small().mr_1()
}

/// A line with its icon in the menu's column of icons, where the lines that open another menu have
/// theirs ([`menu_item`] draws its own, which wouldn't stand under them).
pub(crate) fn line(
    icon: impl Into<Icon>,
    words: impl Into<SharedString>,
    danger: bool,
) -> PopupMenuItem {
    let words = words.into();
    let said = words.clone();
    let icon = beside(icon.into());
    PopupMenuItem::element(move |_, _| {
        div()
            .flex_1()
            .h(rems(1.625))
            .mr(px(-8.))
            .pr(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .when(danger, |d| d.text_color(theme::danger()))
            .child(div().whitespace_nowrap().child(words.clone()))
    })
    .accessibility_label(said)
    .icon(match danger {
        true => icon.text_color(theme::danger()),
        false => icon,
    })
}

/// An open menu: its game, and who does what's picked.
#[derive(Clone)]
struct Menu {
    facts: Facts,
    library: WeakEntity<Library>,
    shell: WeakEntity<Shell>,
}

impl Menu {
    fn id(&self) -> i64 {
        self.facts.game.id
    }

    fn game(&self) -> (i64, String) {
        (self.id(), self.facts.game.name.clone())
    }

    /// `item`, that has the library do something with the game.
    fn lib(
        &self,
        item: PopupMenuItem,
        act: impl Fn(&mut Library, i64, &mut Context<Library>) + 'static,
    ) -> PopupMenuItem {
        let (library, id) = (self.library.clone(), self.id());
        item.on_click(move |_, _, cx| {
            library.update(cx, |l, cx| act(l, id, cx)).ok();
        })
    }

    /// `item`, that opens the game's settings at a tab.
    fn settings(&self, item: PopupMenuItem, tab: &'static str) -> PopupMenuItem {
        let (shell, game) = (self.shell.clone(), self.game());
        item.on_click(move |_, _, cx| {
            shell
                .update(cx, |s, cx| s.settings_of(game.clone(), tab, cx))
                .ok();
        })
    }

    /// A line that opens on more.
    fn under(
        &self,
        menu: PopupMenu,
        (icon, words): (Icon, &'static str),
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        fill: impl Fn(&Menu, PopupMenu) -> PopupMenu + 'static,
    ) -> PopupMenu {
        let at = self.clone();
        menu.submenu_with_icon(Some(beside(icon)), words, window, cx, move |menu, _, _| {
            fill(&at, menu)
        })
    }

    fn fill(&self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        lines(&self.facts)
            .into_iter()
            .fold(menu.min_w(px(220.)), |menu, l| {
                self.add(menu, l, window, cx)
            })
    }

    fn add(
        &self,
        menu: PopupMenu,
        l: Line,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let f = &self.facts;
        match l {
            Line::Apart => menu.separator(),
            Line::Main(main) => {
                let (shell, game) = (self.shell.clone(), self.game());
                let own = f.info.as_ref().and_then(|i| i.own.as_ref());
                let program = own.and_then(|o| o.program.clone());
                menu.item(
                    line(main.icon(), main.words(), false).on_click(move |_, window, cx| {
                        let (game, program) = (game.clone(), program.clone());
                        shell
                            .update(cx, |s, cx| main.take(game, program, s, window, cx))
                            .ok();
                    }),
                )
            }
            Line::Ways => {
                let head = (Icon::new(Lucide::ListPlus), t("ways-title"));
                self.under(menu, head, window, cx, Menu::ways)
            }
            Line::Update => menu.item(self.lib(
                line(IconName::ArrowUp, t("pages-update"), false),
                |l, id, cx| l.update(id, cx),
            )),
            Line::Ahead => {
                let version = f.ahead.clone().unwrap_or_default();
                let words = tf("pages-ahead", &[("version", version.into())]);
                menu.item(self.lib(
                    line(Icon::new(Lucide::CalendarClock), words, false),
                    |l, id, cx| l.get_ahead(id, cx),
                ))
            }
            Line::Pause => menu.item(self.lib(
                line(IconName::Pause, t("downloads-pause"), false),
                |l, id, cx| l.in_line(id, "downloads.pause", cx),
            )),
            Line::Cancel => {
                let words = match f.state {
                    State::Working(what, _) => Job::stop_hint(what),
                    _ => t("pages-dont-start"),
                };
                menu.item(self.lib(line(IconName::Close, words, false), |l, id, cx| {
                    l.cancel(id, cx)
                }))
            }
            Line::Favourite => {
                let on = f.game.favorite;
                let (icon, words) = match on {
                    true => (IconName::StarOff, t("pages-unfavourite")),
                    false => (IconName::Star, t("pages-favourite")),
                };
                menu.item(self.lib(line(icon, words, false), move |l, id, cx| {
                    l.set_favorite(id, !on, cx)
                }))
            }
            Line::Status => {
                let head = (Icon::new(Lucide::Flag), t("game-menu-status"));
                self.under(menu, head, window, cx, Menu::status)
            }
            Line::Rating => {
                let head = (Icon::new(Lucide::Gauge), t("game-menu-rating"));
                self.under(menu, head, window, cx, Menu::rating)
            }
            Line::Collections => {
                let head = (Icon::new(Lucide::Tag), t("pages-collections"));
                self.under(menu, head, window, cx, Menu::collections)
            }
            Line::Settings => menu.item(self.settings(
                line(IconName::Settings, t("pages-settings"), false),
                "general",
            )),
            Line::Pictures => menu.item(self.settings(
                line(Icon::new(Lucide::Image), t("game-menu-pictures"), false),
                "pictures",
            )),
            Line::Files => {
                let head = (Icon::new(Lucide::HardDrive), t("game-menu-files"));
                self.under(menu, head, window, cx, |at, menu| {
                    files(&at.facts)
                        .into_iter()
                        .fold(menu, |menu, l| at.file(menu, l))
                })
            }
            Line::Links => {
                let head = (Icon::new(Lucide::Link), t("pages-links"));
                self.under(menu, head, window, cx, |at, menu| {
                    at.facts.links.iter().fold(menu, |menu, (name, url)| {
                        let url = url.clone();
                        menu.item(
                            menu_item(Icon::new(Lucide::ExternalLink), name.clone(), false)
                                .on_click(move |_, _, _| crate::pages::open(&url)),
                        )
                    })
                })
            }
            Line::Copy => {
                let head = (Icon::new(Lucide::Copy), t("game-menu-copy"));
                self.under(menu, head, window, cx, Menu::copy)
            }
            Line::Hide => {
                let on = f.game.hidden;
                let (icon, words) = match on {
                    true => (IconName::Eye, t("game-menu-show")),
                    false => (IconName::EyeOff, t("game-menu-hide")),
                };
                menu.item(self.lib(line(icon, words, false), move |l, id, cx| {
                    l.set_hidden(id, !on, cx)
                }))
            }
            Line::Uninstall => {
                let item = self.goes(Icon::new(Lucide::Trash), t("pages-uninstall"), true);
                menu.item(item)
            }
            Line::Remove => {
                let item = self.goes(Icon::new(Lucide::CircleMinus), t("pages-remove"), false);
                menu.item(item)
            }
        }
    }

    /// What takes the game away. The question comes first, over the window: what's deleted, and
    /// what stays. Not while something is done with the game.
    fn goes(&self, icon: Icon, words: &'static str, uninstall: bool) -> PopupMenuItem {
        let busy = !self.facts.idle();
        let info = self.facts.info.clone();
        self.lib(line(icon, words, !busy).disabled(busy), move |l, id, cx| {
            l.ask_to_go(id, uninstall, info.clone(), cx)
        })
    }

    fn ways(&self, menu: PopupMenu) -> PopupMenu {
        let menu = self.facts.ways.iter().fold(menu, |menu, w| {
            let way = w.id.clone();
            let choice = menu_choice(w.name.clone(), w.default);
            menu.item(self.lib(choice, move |l, id, cx| {
                l.launch_way(id, Some(way.clone()), cx)
            }))
        });
        menu.separator()
            .item(self.settings(menu_choice(t("pages-ways-to-start"), false), "general"))
    }

    fn status(&self, menu: PopupMenu) -> PopupMenu {
        let now = match self.facts.game.status.as_str() {
            "" => "not-played",
            s => s,
        };
        STATUSES.iter().fold(menu, |menu, (key, word)| {
            let choice = menu_choice(t(word), *key == now);
            menu.item(self.lib(choice, |l, id, cx| l.set_status(id, key, cx)))
        })
    }

    fn rating(&self, menu: PopupMenu) -> PopupMenu {
        let now = self.facts.game.rating;
        let menu = ratings(now).into_iter().fold(menu, |menu, r| {
            let choice = menu_choice(r.to_string(), now == Some(r));
            menu.item(self.lib(choice, move |l, id, cx| l.set_rating(id, Some(r), cx)))
        });
        let none = menu_choice(t("game-menu-rating-none"), now.is_none());
        menu.separator()
            .item(self.lib(none, |l, id, cx| l.set_rating(id, None, cx)))
    }

    fn collections(&self, menu: PopupMenu) -> PopupMenu {
        let info = self.facts.info.as_ref();
        let inside = |name: &String| info.is_some_and(|i| i.collections.contains(name));
        let all = self.facts.collections.iter().flatten();
        let menu = all.fold(menu, |menu, name| {
            let (on, name) = (inside(name), name.clone());
            let choice = menu_choice(name.clone(), on);
            menu.item(self.lib(choice, move |l, id, cx| {
                l.collect(id, name.clone(), !on, cx)
            }))
        });
        menu.separator().item(self.settings(
            menu_choice(t("game-general-collection-new"), false),
            "general",
        ))
    }

    fn file(&self, menu: PopupMenu, l: FileLine) -> PopupMenu {
        let busy = !self.facts.idle();
        let info = self.facts.info.as_ref();
        match l {
            FileLine::Folder => match info.and_then(GameInfo::folder) {
                Some(dir) => menu.item(menus::folder_item(dir)),
                None => menu,
            },
            FileLine::WindowsFolder => menu.item(self.lib(
                menu_item(IconName::FolderOpen, t("game-menu-windows-folder"), false),
                |l, id, cx| l.open_windows_folder(id, cx),
            )),
            FileLine::Repair => menu.item(
                self.lib(
                    menu_item(
                        Icon::new(Lucide::ShieldCheck),
                        t("game-files-repair"),
                        false,
                    )
                    .disabled(busy),
                    |l, id, cx| l.repair(id, cx),
                ),
            ),
            FileLine::Move => {
                let info = self.facts.info.clone();
                menu.item(
                    self.lib(
                        menu_item(
                            Icon::new(Lucide::FolderInput),
                            t("game-files-move-dots"),
                            false,
                        )
                        .disabled(busy),
                        move |l, id, cx| {
                            l.asked = info.clone();
                            l.ask_move(id, cx);
                        },
                    ),
                )
            }
            FileLine::Versions => menu.item(self.settings(
                menu_item(Icon::new(Lucide::Package), t("game-menu-versions"), false),
                "versions",
            )),
            FileLine::Installers => {
                let gog = info.and_then(|i| i.id_on("gog")).unwrap_or_default();
                let (shell, name, gog) = (
                    self.shell.clone(),
                    self.facts.game.name.clone(),
                    gog.to_string(),
                );
                menu.item(
                    menu_item(
                        Icon::new(Lucide::Download),
                        t("game-menu-installers"),
                        false,
                    )
                    .on_click(move |_, _, cx| {
                        let (name, gog) = (name.clone(), gog.clone());
                        shell.update(cx, |s, cx| s.installers(name, gog, cx)).ok();
                    }),
                )
            }
            FileLine::ToAppMenu | FileLine::FromAppMenu => {
                let to = l == FileLine::ToAppMenu;
                let words = match to {
                    true => t("game-menu-to-app-menu"),
                    false => t("game-menu-from-app-menu"),
                };
                menu.separator().item(self.lib(
                    menu_item(Icon::new(Lucide::LayoutGrid), words, false),
                    move |l, id, cx| l.set_in_app_menu(id, to, cx),
                ))
            }
        }
    }

    fn copy(&self, menu: PopupMenu) -> PopupMenu {
        let f = &self.facts;
        let menu = menu.item(menus::copy_item(
            t("game-menu-copy-name"),
            f.game.name.clone(),
        ));
        // (one of your own has only the number Ludrift gave it)
        let copies = f.info.iter().flat_map(|i| &i.copies);
        let menu = copies
            .filter(|c| c.store != "custom" && !c.store_id.is_empty())
            .fold(menu, |menu, c| {
                let store = data::store_label(&c.store);
                menu.item(menus::copy_item(
                    tf("game-menu-copy-id", &[("store", store.into())]),
                    c.store_id.clone(),
                ))
            });
        let menu = match f.info.as_ref().and_then(GameInfo::folder) {
            Some(dir) => menu.item(menus::copy_item(t("game-menu-copy-folder"), dir)),
            None => menu,
        };
        menu.item(self.lib(
            menu_item(Icon::new(Lucide::Copy), t("game-menu-copy-report"), false),
            |l, id, cx| l.copy_report(id, cx),
        ))
    }
}

/// The ratings to pick from: every ten, and the one it has.
fn ratings(now: Option<u8>) -> Vec<u8> {
    let mut all: Vec<u8> = (1..=10).map(|n| n * 10).chain(now).collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup();
    all
}

/// The "⋯" of the game's page: the same menu.
pub(crate) fn button(
    id: i64,
    library: WeakEntity<Library>,
    shell: WeakEntity<Shell>,
) -> impl IntoElement {
    controls::button("more")
        .ghost()
        .icon(IconName::Ellipsis)
        .tooltip(t("pages-more"))
        .dropdown_menu(move |menu, window, cx| items(menu, id, &library, &shell, window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(json: Value) -> Game {
        let mut all = json!({ "id": 7, "name": "Hades", "stores": ["steam"] });
        all.as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    }

    /// `more`: what `game.info` says besides what the list has.
    fn facts(g: Value, state: State, more: Option<Value>) -> Facts {
        let game = game(g.clone());
        let info = more.map(|more| {
            let mut all = json!({ "id": 7, "name": "Hades", "stores": ["steam"] });
            for part in [g, more] {
                all.as_object_mut()
                    .unwrap()
                    .extend(part.as_object().unwrap().clone());
            }
            serde_json::from_value(all).unwrap()
        });
        Facts {
            game,
            state,
            ahead: None,
            info,
            ways: Vec::new(),
            collections: None,
            app_menu: None,
            can_move: true,
            windows_folder: true,
            links: Vec::new(),
        }
    }

    fn steam(installed: bool) -> Value {
        json!({ "copies": [{ "store": "steam", "store_id": "1145360", "installed": installed,
            "install_dir": "/games/Hades", "cared_for": true }] })
    }

    #[test]
    fn the_first_line_is_what_the_big_button_does() {
        let first = |f: &Facts| lines(f)[0];
        let here = json!({ "installed": true });
        assert_eq!(
            first(&facts(here.clone(), State::Idle, None)),
            Line::Main(Main::Play)
        );
        assert_eq!(
            first(&facts(json!({}), State::Idle, None)),
            Line::Main(Main::Install)
        );
        let running = State::Running(0, ludrift_core::playing::Look::Fine);
        assert_eq!(
            first(&facts(here.clone(), running, None)),
            Line::Main(Main::Stop)
        );
        let own = json!({ "stores": ["custom"], "own": {}, "copies": [{ "store": "custom" }] });
        assert_eq!(
            first(&facts(json!({}), State::Idle, Some(own))),
            Line::Main(Main::ChooseProgram)
        );
        // it can only be waited for, or called off
        let busy = facts(here, State::Working("update", Some(0.5)), None);
        assert!(lines(&busy).contains(&Line::Cancel));
        assert!(!lines(&busy).iter().any(|l| matches!(l, Line::Main(_))));
    }

    #[test]
    fn nothing_is_offered_of_a_game_until_its_known() {
        let here = json!({ "installed": true });
        // asked for still: the game on the page can be uninstalled, this one can't be told
        let asked = facts(here.clone(), State::Idle, None);
        assert!(!lines(&asked).contains(&Line::Uninstall));
        assert!(!lines(&asked).contains(&Line::Remove));
        assert!(!files(&asked).contains(&FileLine::Folder));
        let known = facts(here, State::Idle, Some(steam(true)));
        assert!(lines(&known).contains(&Line::Uninstall));
        assert_eq!(
            files(&known),
            [
                FileLine::Folder,
                FileLine::WindowsFolder,
                FileLine::Repair,
                FileLine::Move,
                FileLine::Versions
            ]
        );
    }

    #[test]
    fn a_linux_game_has_no_windows_folder() {
        let info = |more: Value| facts(json!({}), State::Idle, Some(more)).info;
        let on_steam = info(steam(true));
        assert!(!likely_windows(on_steam.as_ref(), Some(true)));
        assert!(likely_windows(on_steam.as_ref(), Some(false)));
        // not known yet
        assert!(likely_windows(on_steam.as_ref(), None));
        let own = |program: &str| {
            info(
                json!({ "copies": [{ "store": "custom", "installed": true }],
                "own": { "program": program } }),
            )
        };
        assert!(!likely_windows(own("/g/Hades.x86_64").as_ref(), None));
        assert!(likely_windows(own("/g/Hades.EXE").as_ref(), None));
        let mut native = facts(json!({ "installed": true }), State::Idle, Some(steam(true)));
        native.windows_folder = false;
        assert!(!files(&native).contains(&FileLine::WindowsFolder));
        assert!(files(&native).contains(&FileLine::Folder));
    }

    #[test]
    fn a_game_that_isnt_here_has_no_files() {
        // (an uninstalled copy keeps the folder it had)
        let away = facts(json!({}), State::Idle, Some(steam(false)));
        assert_eq!(files(&away), []);
        assert!(!lines(&away).contains(&Line::Files));
        assert!(!lines(&away).contains(&Line::Uninstall));
        assert!(!lines(&away).contains(&Line::Update));
    }

    #[test]
    fn your_own_rating_is_among_those_to_pick() {
        assert_eq!(ratings(None).len(), 10);
        let odd = ratings(Some(87));
        assert_eq!(odd[..3], [100, 90, 87]);
        assert_eq!(ratings(Some(80)).len(), 10);
    }
}
