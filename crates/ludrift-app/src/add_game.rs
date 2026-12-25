//! Adding your own game: a file is chosen or dropped, and Ludrift tells what it is. A program goes in
//! the library as it is; an installer is run (`installer.run`), with what it lets one choose asked
//! here, so its own window shows only when it has to. At the end, which program starts the game.
//! Each step says what comes next, and a name already in the library says what adding does then.
//! The chosen file and each program found have a right-click menu.
//!
//! The dialog can be closed while it installs: Downloads and the game's page follow it.

use crate::controls::{self, Off as _};
use crate::data;
use crate::fade;
use crate::help;
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::libraries::Place;
use crate::menus;
use crate::panels::{modal, radio};
use crate::proton_picker::{For, Picked, ProtonPicker};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DismissEvent, ElementId, Entity, EventEmitter,
    ExternalPaths, IntoElement, ParentElement, Render, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use ludrift_core::{Caller, Engine};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a file is (`installer.look`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Look {
    pub file: PathBuf,
    /// `linux`, `windows`, or an installer: `inno`, `nsis`, `msi`, `installer` (of another make).
    pub kind: String,
    pub by_itself: bool,
    /// Its own script unpacks the game: its own window has what's chosen here too.
    pub repack: bool,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub size_bytes: Option<u64>,
    pub languages: Vec<Language>,
    pub language: Option<String>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Language {
    pub id: String,
    pub name: String,
}

/// Something an installer lets one choose.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Part {
    pub id: String,
    /// `component` or `task`.
    pub kind: String,
    pub name: String,
    /// The installer's languages it shows in; none: all of them.
    pub languages: Vec<String>,
    pub level: u32,
    pub on: bool,
    pub fixed: bool,
    pub one_of: bool,
    pub size_bytes: u64,
}

/// A program that may start a game (`game.programs`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Program {
    pub path: PathBuf,
    pub name: String,
}

/// How an install ended (`installer.run`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Installed {
    id: i64,
    game: String,
    programs: Vec<Program>,
}

/// A game already in the library (`library.list`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Known {
    id: i64,
    name: String,
    stores: Vec<String>,
    /// Any copy of it is.
    installed: bool,
    /// Your own copy was uninstalled: adding it brings it back.
    #[serde(skip)]
    gone: bool,
}

impl Known {
    fn own(&self) -> bool {
        self.stores.iter().any(|s| s == "custom")
    }

    /// The list doesn't tell of your own copy: a store's may be the installed one, and one on a
    /// drive that isn't there isn't uninstalled.
    fn unsure(&self) -> bool {
        self.own() && (!self.installed || self.stores.len() > 1)
    }
}

/// Whether your own copy of a game was uninstalled, of all its copies.
fn own_gone(copies: &[data::Copy]) -> bool {
    copies
        .iter()
        .any(|c| c.store == "custom" && !c.installed && c.install_dir.is_none())
}

/// What adding a game called `name` does when the library has one: names match however they're
/// written, as the library itself matches them.
fn known_note(library: &[Known], name: &str) -> Option<String> {
    let key = |n: &str| -> String {
        n.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let wanted = key(name);
    let found = library
        .iter()
        .find(|g| !wanted.is_empty() && key(&g.name) == wanted)?;
    let game = found.name.as_str().into();
    Some(match (found.own(), found.gone) {
        (true, false) => tf("add-game-known-own", &[("game", game)]),
        (true, true) => tf("add-game-known-gone", &[("game", game)]),
        _ => {
            let stores: Vec<String> = found.stores.iter().map(|s| data::store_label(s)).collect();
            tf(
                "add-game-known-store",
                &[("game", game), ("stores", stores.join(", ").into())],
            )
        }
    })
}

/// The programs found are searched when there are more than this.
const SEARCHED: usize = 8;

/// The game is in the library: the window shows it.
pub struct Added(pub i64);

/// Asks the window for the Store's games that come straight from their makers.
pub struct SeeMakers;

/// Where the dialog is.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// No file yet.
    Choose,
    /// Ludrift looks at it; `programs`: for the programs of a game it has.
    Reading {
        programs: bool,
    },
    /// A program, added as it is.
    Program(Look),
    Installer(Look),
    /// The installer runs; `stopping`: Stop was pressed.
    Working {
        name: String,
        look: Look,
        stopping: bool,
    },
    /// Which program starts the game.
    Which {
        game: i64,
        name: String,
        programs: Vec<Program>,
        picked: Option<PathBuf>,
    },
}

/// The room beside a setting's name: as wide as a dropdown gets.
const FIELD: f32 = 406.;

/// The dialog.
pub struct AddGame {
    engine: Arc<Engine>,
    jobs: Entity<Jobs>,
    step: Step,
    name: Entity<InputState>,
    /// The libraries whose drive is there, and the one picked.
    places: Vec<Place>,
    to: Option<String>,
    /// The Proton build it runs with (none picked: the default).
    proton: Entity<ProtonPicker>,
    language: Option<String>,
    /// The ids of the parts that are on.
    on: BTreeSet<String>,
    own_window: bool,
    error: Option<String>,
    busy: bool,
    /// The games in the library, to tell when one is added again.
    library: Vec<Known>,
    /// Opened to change what starts a game, not to add one.
    changing: bool,
    /// The search over the programs found.
    search: Option<Entity<InputState>>,
    _typed: Option<Subscription>,
    _subs: [Subscription; 3],
}

impl EventEmitter<DismissEvent> for AddGame {}
impl EventEmitter<Added> for AddGame {}
impl EventEmitter<SeeMakers> for AddGame {}

impl AddGame {
    /// `file`: the one dropped on the window; none: the dialog asks for it.
    pub fn new(
        engine: Arc<Engine>,
        jobs: Entity<Jobs>,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AddGame {
        let mut dialog = AddGame::at(engine, jobs, Step::Choose, window, cx);
        dialog.ask(
            "libraries.list",
            Value::Null,
            window,
            cx,
            |this, r: Result<Vec<Place>, String>, _, _| {
                this.places = r.unwrap_or_default();
                this.places.retain(|p| p.there);
                let first = this.places.iter().find(|p| p.preferred);
                this.to = first.or(this.places.first()).map(|p| p.folder.clone());
            },
        );
        dialog.ask(
            "library.list",
            json!({ "include_hidden": true }),
            window,
            cx,
            |this, r: Result<Vec<Known>, String>, window, cx| {
                this.library = r.unwrap_or_default();
                for g in &mut this.library {
                    g.gone = g.own() && !g.installed;
                }
                this.ask_copies(window, cx);
            },
        );
        if let Some(file) = file {
            dialog.look(file, window, cx);
        }
        dialog
    }

    /// Asks for the copies of the games the list says too little of.
    fn ask_copies(&self, window: &mut Window, cx: &mut Context<Self>) {
        for g in self.library.iter().filter(|g| g.unsure()) {
            let id = g.id;
            self.ask(
                "game.info",
                json!({ "game": format!("#{id}") }),
                window,
                cx,
                move |this, r: Result<data::GameInfo, String>, _, _| {
                    if let Some(g) = this.library.iter_mut().find(|g| g.id == id)
                        && let Ok(info) = r
                    {
                        g.gone = own_gone(&info.copies);
                    }
                },
            );
        }
    }

    /// Which program starts one of your own games; `now`: the one that does.
    pub fn program_of(
        engine: Arc<Engine>,
        jobs: Entity<Jobs>,
        (game, name): (i64, String),
        now: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AddGame {
        let step = Step::Reading { programs: true };
        let mut dialog = AddGame::at(engine, jobs, step, window, cx);
        dialog.changing = true;
        dialog.ask(
            "game.programs",
            json!({ "game": format!("#{game}") }),
            window,
            cx,
            move |this, r: Result<Vec<Program>, String>, _, _| {
                let mut programs = r.unwrap_or_else(|e| {
                    this.error = Some(e);
                    Vec::new()
                });
                // one that's gone is not to be picked again
                let now = now.filter(|p| p.exists());
                if let Some(p) = &now {
                    with_program(&mut programs, p);
                }
                this.step = Step::Which {
                    game,
                    name,
                    picked: now.or_else(|| programs.first().map(|p| p.path.clone())),
                    programs,
                };
            },
        );
        dialog
    }

    /// An install at work, as it shows once one is started (for pictures of it).
    #[doc(hidden)]
    pub fn at_work(
        engine: Arc<Engine>,
        jobs: Entity<Jobs>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AddGame {
        let step = Step::Working {
            name,
            look: Look::default(),
            stopping: false,
        };
        AddGame::at(engine, jobs, step, window, cx)
    }

    fn at(
        engine: Arc<Engine>,
        jobs: Entity<Jobs>,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AddGame {
        let name = cx.new(|cx| InputState::new(window, cx));
        let proton = cx.new(|cx| {
            let mut picker = ProtonPicker::new(engine.clone(), For::NewGame, cx);
            picker.offer_here(t("add-game-proton-default").into(), String::new(), cx);
            picker
        });
        let subs = [
            cx.subscribe_in(&name, window, |this, _, e: &InputEvent, window, cx| {
                match e {
                    InputEvent::PressEnter { .. } => this.go(window, cx),
                    // the button waits for a name
                    _ => cx.notify(),
                }
            }),
            cx.observe(&jobs, |_, _, cx| cx.notify()),
            cx.subscribe(&proton, |_, proton, Picked(build), cx| {
                let first = t("add-game-proton-default").into();
                proton.update(cx, |p, cx| p.offer_here(first, build.clone(), cx));
            }),
        ];
        AddGame {
            engine,
            jobs,
            step,
            name,
            places: Vec::new(),
            to: None,
            proton,
            language: None,
            on: BTreeSet::new(),
            own_window: false,
            error: None,
            busy: false,
            library: Vec::new(),
            changing: false,
            search: None,
            _typed: None,
            _subs: subs,
        }
    }

    /// Runs an action off the window's thread, then goes on with what it gave.
    fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        action: &'static str,
        input: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<T, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let engine = self.engine.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    engine
                        .call(Caller::Window, action, input)
                        .map_err(|e| e.to_string())
                        .and_then(|v| serde_json::from_value::<T>(v).map_err(|e| e.to_string()))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                done(this, result, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks for a file with the desktop's picker.
    fn pick(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("add-game-choose-prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            done(this, path, window, cx);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        this.error = Some(tf(
                            "add-game-picker-failed",
                            &[("error", e.to_string().into())],
                        ))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Looks at a file: what it is decides what's asked next.
    fn look(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Reading { programs: false };
        self.error = None;
        self.ask(
            "installer.look",
            json!({ "file": file }),
            window,
            cx,
            |this, r: Result<Look, String>, window, cx| match r {
                Ok(look) => this.take(look, window, cx),
                Err(e) => {
                    this.step = Step::Choose;
                    this.error = Some(e);
                }
            },
        );
        cx.notify();
    }

    fn take(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |n, cx| {
            n.set_value(look.name.clone(), window, cx);
            n.focus(window, cx);
        });
        self.language = look.language.clone();
        self.on = look
            .parts
            .iter()
            .filter(|p| p.on)
            .map(|p| p.id.clone())
            .collect();
        self.own_window = false;
        self.step = match look.kind.as_str() {
            "linux" | "windows" => Step::Program(look),
            _ => Step::Installer(look),
        };
    }

    /// The main button: adds the program, runs the installer, or sets what starts the game.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if self.busy {
            return;
        }
        match self.step.clone() {
            Step::Program(look) if !name.is_empty() => {
                self.busy = true;
                self.error = None;
                #[derive(Deserialize)]
                struct Game {
                    id: i64,
                }
                let runtime = self.runtime(cx).filter(|_| look.kind == "windows");
                self.ask(
                    "game.add",
                    json!({ "name": name, "program": look.file, "runtime": runtime }),
                    window,
                    cx,
                    |this, r: Result<Game, String>, _, cx| {
                        this.busy = false;
                        match r {
                            Ok(g) => this.finish(g.id, cx),
                            Err(e) => this.error = Some(e),
                        }
                    },
                );
            }
            Step::Installer(look) if !name.is_empty() => self.install(name, look, window, cx),
            Step::Which {
                game,
                picked: Some(program),
                ..
            } => self.set_program(game, program, window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// The Proton build picked for it (none: the default).
    fn runtime(&self, cx: &App) -> Option<String> {
        let build = self.proton.read(cx).current();
        (!build.is_empty()).then(|| build.to_string())
    }

    fn install(&mut self, name: String, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        let own_window = self.own_window || !look.by_itself;
        let mut input = json!({ "file": look.file, "name": name, "own_window": own_window,
            "to": self.to, "runtime": self.runtime(cx) });
        if !own_window || look.repack {
            input["language"] = json!(self.language);
            input["parts"] = json!((!look.parts.is_empty()).then_some(&self.on));
        }
        self.error = None;
        self.step = Step::Working {
            name,
            look,
            stopping: false,
        };
        self.ask(
            "installer.run",
            input,
            window,
            cx,
            |this, r: Result<Installed, String>, _, cx| {
                let Step::Working { look, stopping, .. } = this.step.clone() else {
                    return;
                };
                match r {
                    // nothing to choose
                    Ok(i) if i.programs.len() == 1 => this.finish(i.id, cx),
                    Ok(i) => {
                        this.step = Step::Which {
                            game: i.id,
                            name: i.game,
                            picked: i.programs.first().map(|p| p.path.clone()),
                            programs: i.programs,
                        }
                    }
                    Err(e) => {
                        this.error = (!stopping).then_some(e);
                        this.step = Step::Installer(look);
                    }
                }
            },
        );
    }

    fn set_program(
        &mut self,
        game: i64,
        program: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        self.ask(
            "game.program",
            json!({ "game": format!("#{game}"), "program": program }),
            window,
            cx,
            move |this, r: Result<Value, String>, _, cx| {
                this.busy = false;
                match r {
                    Ok(_) => this.finish(game, cx),
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    fn finish(&mut self, game: i64, cx: &mut Context<Self>) {
        cx.emit(Added(game));
        cx.emit(DismissEvent);
    }

    /// Stops the installer, or tells that its own window is done with.
    fn tell(
        &mut self,
        action: &'static str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(
            action,
            json!({ "game": name }),
            window,
            cx,
            |this, r: Result<Value, String>, _, _| {
                if let Err(e) = r
                    && matches!(this.step, Step::Working { .. })
                {
                    this.error = Some(e);
                }
            },
        );
    }

    // ---- what it shows ----

    /// The way to the games Ludrift downloads itself: one of those needs no file.
    fn makers_line(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("add-game-makers")
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_xl()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover()))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(SeeMakers);
                cx.emit(DismissEvent);
            }))
            .child(
                div()
                    .flex_none()
                    .text_color(theme::accent())
                    .child(Icon::new(Lucide::Store)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().child(t("add-game-makers")))
                    .child(dim(t("add-game-makers-about"))),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme::text_dim())
                    .child(Icon::new(Lucide::ChevronRight).small()),
            )
            .into_any_element()
    }

    /// Where a file is dropped, or chosen.
    fn choose(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.makers_line(cx),
            div()
                .id("add-game-drop")
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .py_6()
                .px_4()
                .rounded_xl()
                .border_1()
                .border_dashed()
                .border_color(theme::text_dim())
                .drag_over::<ExternalPaths>(|s, _, _, _| {
                    s.border_color(theme::accent()).bg(theme::hover())
                })
                .on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
                    if let Some(file) = dropped.paths().first() {
                        this.look(file.clone(), window, cx);
                    }
                }))
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .child(Icon::new(Lucide::PackagePlus).large()),
                )
                .child(div().text_sm().child(t("add-game-drop")))
                .child(
                    controls::button("add-game-choose")
                        .primary()
                        .label(t("add-game-choose"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pick(window, cx, |this, file, window, cx| {
                                this.look(file, window, cx)
                            })
                        })),
                )
                .into_any_element(),
            dim(t("add-game-kinds")),
            dim(t("add-game-next-choose")),
        ]
    }

    /// The chosen file, with what one can do with it.
    fn file_line(&self, file: &Path, words: String) -> AnyElement {
        let path = file.display().to_string();
        menus::context(
            div().id("add-game-file").child(soft(words)),
            move |menu, _, _| {
                menu.item(menus::folder_item(path.clone()))
                    .item(menus::copy_item(t("add-game-copy-path"), path.clone()))
            },
        )
        .into_any_element()
    }

    /// Says what adding does when the typed name is in the library.
    fn known_line(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let name = self.name.read(cx).value();
        let note = known_note(&self.library, name.trim())?;
        Some(
            div()
                .flex()
                .items_start()
                .gap_2()
                .text_sm()
                .text_color(theme::text_soft())
                .child(
                    div()
                        .flex_none()
                        .pt_0p5()
                        .text_color(theme::warning())
                        .child(Icon::new(Lucide::Info).small()),
                )
                .child(div().flex_1().min_w_0().child(note))
                .into_any_element(),
        )
    }

    /// The name, and what it runs with.
    fn name_line(&self) -> AnyElement {
        line(
            t("add-game-name"),
            Input::new(&self.name).small().into_any_element(),
        )
    }

    fn proton_line(&self) -> AnyElement {
        line(t("add-game-proton"), self.proton.clone().into_any_element())
    }

    /// The library it goes to, when there's a choice.
    fn place_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.places.len() < 2 {
            return None;
        }
        let words = |p: &Place| {
            let free = tf(
                "libraries-free",
                &[("size", data::size(p.free).as_str().into())],
            );
            format!("{} · {free}", p.name())
        };
        let picked = self.to.clone();
        let label = self
            .places
            .iter()
            .find(|p| Some(&p.folder) == picked.as_ref())
            .map(words)
            .unwrap_or_default();
        let choices: Vec<(String, String)> = self
            .places
            .iter()
            .map(|p| (p.folder.clone(), words(p)))
            .collect();
        let entity = cx.entity().downgrade();
        Some(line(
            t("add-game-library"),
            controls::button("add-game-library")
                .outline()
                .small()
                .dropdown_caret(true)
                .max_w(px(FIELD))
                .accessibility_label(label.clone())
                .child(controls::line("add-game-library-name", label).path())
                .dropdown_menu(move |mut menu, _, _| {
                    for (folder, words) in &choices {
                        let (entity, folder) = (entity.clone(), folder.clone());
                        menu = menu.item(
                            controls::menu_choice(words.clone(), Some(&folder) == picked.as_ref())
                                .on_click(move |_, _, cx| {
                                    let folder = folder.clone();
                                    entity
                                        .update(cx, |this, cx| {
                                            this.to = Some(folder);
                                            cx.notify();
                                        })
                                        .ok();
                                }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        ))
    }

    fn language_line(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        if look.languages.len() < 2 {
            return None;
        }
        let picked = self.language.clone();
        let label = look
            .languages
            .iter()
            .find(|l| Some(&l.id) == picked.as_ref())
            .map(|l| l.name.clone())
            .unwrap_or_default();
        let languages = look.languages.clone();
        let entity = cx.entity().downgrade();
        Some(line(
            t("add-game-language"),
            controls::button("add-game-language")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(label)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(320.));
                    for l in &languages {
                        let (entity, id) = (entity.clone(), l.id.clone());
                        menu = menu.item(
                            controls::menu_choice(l.name.clone(), Some(&id) == picked.as_ref())
                                .on_click(move |_, _, cx| {
                                    let id = id.clone();
                                    entity
                                        .update(cx, |this, cx| {
                                            this.language = Some(id);
                                            cx.notify();
                                        })
                                        .ok();
                                }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        ))
    }

    /// The parts it lets one choose, in the picked language: what it installs, and what it does
    /// besides.
    fn parts(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let parts = parts_in(look, self.language.as_ref());
        if parts.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for (kind, heading) in [
            ("component", t("add-game-parts")),
            ("task", t("add-game-tasks")),
        ] {
            let mut some = parts.iter().enumerate().filter(|(_, p)| p.kind == kind);
            let Some(first) = some.next() else { continue };
            rows.push(dim(heading));
            for (n, p) in std::iter::once(first).chain(some) {
                let all = parts.clone();
                rows.push(
                    div()
                        .pl(px(16. * p.level as f32))
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                controls::checkbox(("add-game-part", n))
                                    .label(p.name.clone())
                                    .checked(self.on.contains(&p.id))
                                    .off(p.fixed)
                                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                        turn(&all, &mut this.on, n, *on);
                                        cx.notify();
                                    })),
                            ),
                        )
                        .when(p.size_bytes > 0, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme::text_dim())
                                    .child(data::size(p.size_bytes)),
                            )
                        })
                        .into_any_element(),
                );
            }
        }
        Some(
            div()
                .id("add-game-parts")
                .max_h(px(220.))
                .overflow_y_scrollbar()
                .child(div().flex().flex_col().gap_2().pr_3().children(rows))
                .into_any_element(),
        )
    }

    fn installer(&self, look: &Look, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let asked = look.by_itself && (look.repack || !self.own_window);
        let mut body = vec![self.file_line(&look.file, about(look)), self.name_line()];
        body.extend(self.known_line(cx));
        body.extend(self.place_line(cx));
        if asked {
            body.extend(self.language_line(look, cx));
        }
        body.push(self.proton_line());
        if asked {
            body.extend(self.parts(look, cx));
        }
        if look.by_itself {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(t("add-game-own-window")))
                            .child(dim(t("add-game-own-window-about"))),
                    )
                    .child(
                        controls::switch("add-game-own-window")
                            .checked(self.own_window)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.own_window = *on;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        } else {
            body.push(dim(t("add-game-its-window")));
        }
        body.push(dim(t("add-game-next-install")));
        body
    }

    /// The installer at work.
    fn working(&self, name: &str, cx: &Context<Self>) -> (Vec<AnyElement>, bool) {
        let job = self.jobs.read(cx).get(name);
        let open = job.is_some_and(|j| j.doing() == "installer");
        // many play music
        let mute = job
            .and_then(|j| j.muted)
            .map(|m| crate::jobs::mute_button("add-game-mute", m, &self.jobs, &self.engine));
        if open {
            return (
                vec![
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .child(div().flex_1().min_w_0().child(t("add-game-window-open")))
                        .children(mute)
                        .into_any_element(),
                    soft(t("add-game-window-open-about")),
                    dim(t("add-game-no-window")),
                ],
                true,
            );
        }
        let (doing, far) = job.map_or(("prepare", None), |j| {
            (j.doing(), (j.total > 0).then(|| j.fraction()))
        });
        let words = match far {
            Some(f) => format!("{} {}%", crate::jobs::label(doing), (f * 100.).floor()),
            None => format!("{}…", crate::jobs::label(doing)),
        };
        let mut body = vec![
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .child(Spinner::new().small().color(theme::text_dim().into()))
                .child(div().flex_1().min_w_0().child(words))
                .children(mute)
                .into_any_element(),
        ];
        if let Some(f) = far {
            body.push(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(theme::edge())
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(theme::accent())
                            .w(gpui_kit::relative(f)),
                    )
                    .into_any_element(),
            );
        }
        body.push(dim(t("add-game-goes-on")));
        body.push(dim(t("add-game-stop-about")));
        (body, false)
    }

    /// The programs that may start the game.
    fn which(
        &mut self,
        programs: &[Program],
        picked: Option<&PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if programs.is_empty() {
            return vec![dim(t("add-game-no-program"))];
        }
        let search = (programs.len() > SEARCHED).then(|| self.program_search(window, cx));
        let query = match (&search, &self.search) {
            (Some(_), Some(s)) => s.read(cx).value().trim().to_string(),
            _ => String::new(),
        };
        let paths: Vec<&Path> = programs.iter().map(|p| p.path.as_path()).collect();
        let (found, none) = listed(programs, short_paths(&paths), &query, picked);
        let this = cx.entity().downgrade();
        let rows = found.into_iter().map(|(p, shown)| {
            let on = picked == Some(&p.path);
            let path = p.path.clone();
            let row = div()
                .id(ElementId::from(SharedString::from(format!(
                    "program-{}",
                    p.path.display()
                ))))
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .border_1()
                .border_color(if on { theme::accent() } else { theme::edge() })
                .when(on, |d| d.bg(theme::card()))
                .hover(|s| s.bg(theme::hover()))
                .child(radio(on))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(controls::line("name", p.name.clone()).text_sm())
                        .child(
                            controls::line("path", shown)
                                .path()
                                .text_xs()
                                .text_color(theme::text_dim()),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_program(&path, cx);
                }));
            let (this, path) = (this.clone(), p.path.clone());
            menus::context(
                div()
                    .id(ElementId::from(SharedString::from(format!(
                        "program-menu-{}",
                        p.path.display()
                    ))))
                    .child(row),
                move |menu, _, _| {
                    let (this, chosen) = (this.clone(), path.clone());
                    let at = path.display().to_string();
                    menu.item(
                        controls::menu_item(Lucide::Check, t("add-game-use"), false).on_click(
                            move |_, _, cx| {
                                this.update(cx, |w, cx| w.choose_program(&chosen, cx)).ok();
                            },
                        ),
                    )
                    .item(menus::folder_item(at.clone()))
                    .item(menus::copy_item(t("add-game-copy-path"), at))
                },
            )
            .into_any_element()
        });
        let rows: Vec<AnyElement> = rows.collect();
        let next = match self.changing {
            true => t("add-game-which"),
            false => t("add-game-which-later"),
        };
        let mut body = vec![dim(next)];
        body.extend(search);
        if none {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(dim(match rows.is_empty() {
                        true => t("add-game-no-match"),
                        false => t("add-game-no-other-match"),
                    }))
                    .child(
                        controls::button("add-game-clear-search")
                            .small()
                            .label(t("add-game-clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(s) = &this.search {
                                    s.update(cx, |s, cx| s.set_value("", window, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !rows.is_empty() {
            body.push(
                div()
                    .id("add-game-programs")
                    .max_h(px(320.))
                    .overflow_y_scrollbar()
                    .child(div().flex().flex_col().gap_2().children(rows))
                    .into_any_element(),
            );
        }
        body
    }

    fn choose_program(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Step::Which { picked, .. } = &mut self.step {
            *picked = Some(path.to_path_buf());
        }
        cx.notify();
    }

    /// The box that searches the programs, made the first time it's drawn.
    fn program_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = match &self.search {
            Some(s) => s.clone(),
            None => {
                let state =
                    cx.new(|cx| InputState::new(window, cx).placeholder(t("add-game-search")));
                self._typed = Some(cx.subscribe(&state, |_, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        cx.notify();
                    }
                }));
                self.search = Some(state.clone());
                state
            }
        };
        help::search_box(&state)
    }

    /// The buttons at the bottom: another file on the left; closing and going on, on the right.
    fn buttons(&self, window_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let unnamed = self.name.read(cx).value().trim().is_empty();
        let close = |label: &'static str| {
            controls::button("add-game-close")
                .ghost()
                .label(label)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
        };
        let go = |label: &'static str, off: bool| {
            controls::button("add-game-go")
                .primary()
                .label(label)
                .loading(self.busy)
                .off(off || self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)))
        };
        let another = || {
            controls::button("add-game-another")
                .ghost()
                .label(t("add-game-another"))
        };
        let row = div().flex().items_center().gap_2();
        let gap = || div().flex_1();
        match &self.step {
            Step::Choose | Step::Reading { .. } => {
                row.child(gap()).child(close(t("add-game-cancel")))
            }
            Step::Program(look) | Step::Installer(look) => {
                let installs = matches!(self.step, Step::Installer(_));
                // Ludrift only guesses about the installers it doesn't know
                let other = match look.kind.as_str() {
                    "installer" | "windows" if installs => Some(t("add-game-is-program")),
                    "installer" | "windows" => Some(t("add-game-is-installer")),
                    _ => None,
                };
                row.child(another().on_click(cx.listener(|this, _, window, cx| {
                    this.pick(window, cx, |this, file, window, cx| {
                        this.look(file, window, cx)
                    })
                })))
                .children(other.map(|label| {
                    let look = look.clone();
                    controls::button("add-game-other")
                        .ghost()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.error = None;
                            this.step = match installs {
                                true => Step::Program(look.clone()),
                                false => Step::Installer(look.clone()),
                            };
                            cx.notify();
                        }))
                }))
                .child(gap())
                .child(close(t("add-game-cancel")))
                .child(match installs {
                    true => go(t("add-game-install"), unnamed),
                    false => go(t("add-game-add"), unnamed),
                })
            }
            Step::Working { name, stopping, .. } => {
                let (stop, on) = (name.clone(), name.clone());
                row.child(
                    controls::button("add-game-stop")
                        .ghost()
                        .label(t("add-game-stop"))
                        .loading(*stopping)
                        .off(*stopping)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Step::Working { stopping, .. } = &mut this.step {
                                *stopping = true;
                            }
                            this.tell("game.cancel", &stop, window, cx);
                            cx.notify();
                        })),
                )
                .child(gap())
                .child(close(t("add-game-close")))
                .when(window_open, |d| {
                    d.child(
                        controls::button("add-game-continue")
                            .primary()
                            .label(t("add-game-continue"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.tell("installer.done", &on, window, cx)
                            })),
                    )
                })
            }
            Step::Which { picked, .. } => row
                .child(another().on_click(cx.listener(|this, _, window, cx| {
                    this.pick(window, cx, |this, file, _, _| {
                        if let Step::Which {
                            programs, picked, ..
                        } = &mut this.step
                        {
                            with_program(programs, &file);
                            *picked = Some(file);
                        }
                    })
                })))
                .child(gap())
                // the game is there whatever starts it: it's shown
                .child(
                    controls::button("add-game-close")
                        .ghost()
                        .label(t("add-game-close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Step::Which { game, .. } = this.step {
                                this.finish(game, cx);
                            }
                        })),
                )
                .child(go(t("add-game-use"), picked.is_none())),
        }
        .into_any_element()
    }
}

impl Render for AddGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.step.clone();
        let mut window_open = false;
        let (title, body) = match &step {
            Step::Choose => (t("add-game-title").to_string(), self.choose(cx)),
            Step::Reading { .. } => (t("add-game-title").to_string(), Vec::new()),
            Step::Program(look) => {
                let file = self.file_line(&look.file, file_name(&look.file));
                let mut body = vec![file, self.name_line()];
                body.extend(self.known_line(cx));
                if look.kind != "linux" {
                    body.push(self.proton_line());
                }
                body.push(dim(t("add-game-next-program")));
                (t("add-game-title").to_string(), body)
            }
            Step::Installer(look) => (t("add-game-title").to_string(), self.installer(look, cx)),
            Step::Working { name, .. } => {
                let (body, open) = self.working(name, cx);
                window_open = open;
                (tf("add-game-installing", &[("game", name.into())]), body)
            }
            Step::Which {
                name,
                programs,
                picked,
                ..
            } => (
                tf("add-game-which-title", &[("game", name.into())]),
                self.which(programs, picked.as_ref(), window, cx),
            ),
        };
        let content = (!matches!(step, Step::Reading { .. })).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .children(body)
                .into_any_element()
        });
        let programs = step == Step::Reading { programs: true };
        let arriving = fade::swap("add-game-body", content, move || reading_shape(programs));
        let mut body = vec![arriving.into_any_element()];
        body.extend(crate::downloads::error_line(self.error.as_ref()));
        modal(540., title, body, self.buttons(window_open, cx))
    }
}

/// What stands while Ludrift looks: a line, then the settings of a new game, or the programs of
/// one it has.
fn reading_shape(programs: bool) -> AnyElement {
    let text = |width: f32| fade::bone().w(px(width)).h(px(11.)).rounded_sm();
    let rows = (0..2).map(|_| match programs {
        true => fade::bone().w_full().h(px(60.)).into_any_element(),
        false => div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(84.)).flex_none().child(text(44.)))
            .child(fade::bone().flex_1().h(px(24.)))
            .into_any_element(),
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().items_center().h(px(18.)).child(text(260.)))
        .child(
            div()
                .flex()
                .flex_col()
                .map(|d| if programs { d.gap_2() } else { d.gap_3() })
                .children(rows),
        )
        .into_any_element()
}

/// What has to be read before going on.
fn soft(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_sm()
        .text_color(theme::text_soft())
        .child(text.into())
        .into_any_element()
}

fn dim(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(theme::text_dim())
        .child(text.into())
        .into_any_element()
}

/// A setting and its name before it.
fn line(label: &'static str, field: AnyElement) -> AnyElement {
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
        .child(div().flex_1().min_w_0().flex().child(field))
        .into_any_element()
}

fn file_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// `Setup.exe · 1.0.3 · Someone · 5 MB`.
fn about(look: &Look) -> String {
    [
        Some(file_name(&look.file)),
        look.version.clone(),
        look.publisher.clone(),
        look.size_bytes.filter(|s| *s > 0).map(data::size),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// Puts a program in the list, first, unless it's there.
fn with_program(programs: &mut Vec<Program>, path: &Path) {
    if !programs.iter().any(|p| p.path == path) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        programs.insert(
            0,
            Program {
                path: path.to_path_buf(),
                name: name.into_owned(),
            },
        );
    }
}

/// Paths without the folders they all share.
pub(crate) fn short_paths(paths: &[&Path]) -> Vec<String> {
    let mut shared = paths
        .first()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    while let Some(dir) = &shared {
        if paths.iter().all(|p| p.starts_with(dir)) {
            break;
        }
        shared = dir.parent().map(Path::to_path_buf);
    }
    let shared = shared.unwrap_or_default();
    paths
        .iter()
        .map(|p| p.strip_prefix(&shared).unwrap_or(p).display().to_string())
        .collect()
}

/// The programs a search leaves, each with its short path, and whether none of them matches it.
/// The picked one is always there: "Use this" takes it.
fn listed<'a>(
    programs: &'a [Program],
    paths: Vec<String>,
    query: &str,
    picked: Option<&PathBuf>,
) -> (Vec<(&'a Program, String)>, bool) {
    let mut none = true;
    let mut found = Vec::new();
    for (p, path) in programs.iter().zip(paths) {
        let matches = help::matches(query, &format!("{} {path}", p.name));
        none &= !matches;
        if matches || picked == Some(&p.path) {
            found.push((p, path));
        }
    }
    (found, none)
}

/// The parts an installer has in a language.
fn parts_in(look: &Look, language: Option<&String>) -> Vec<Part> {
    let shows =
        |p: &&Part| p.languages.is_empty() || language.is_none_or(|l| p.languages.contains(l));
    look.parts.iter().filter(shows).cloned().collect()
}

/// Turns a part on or off, with those it takes along: the parts under it go with it, those it's
/// under come on with it, and of those only one of which can be on, the others go off.
fn turn(parts: &[Part], on: &mut BTreeSet<String>, n: usize, wanted: bool) {
    let part = &parts[n];
    // the parts under one, by its place
    let under = |n: usize| {
        let level = parts[n].level;
        (n + 1..parts.len())
            .take_while(move |i| parts[*i].kind == parts[n].kind && parts[*i].level > level)
    };
    let off = |on: &mut BTreeSet<String>, n: usize| {
        for i in std::iter::once(n).chain(under(n)) {
            if !parts[i].fixed {
                on.remove(&parts[i].id);
            }
        }
    };
    if !wanted {
        return off(on, n);
    }
    // the ones it's under, the nearest first
    let mut line = vec![n];
    for i in (0..n).rev() {
        let last = line.last().map_or(0, |l| parts[*l].level);
        if parts[i].kind == part.kind && parts[i].level < last {
            line.push(i);
        }
    }
    for n in line {
        if parts[n].one_of {
            let level = parts[n].level;
            let beside = |i: &usize| parts[*i].kind == part.kind && parts[*i].level >= level;
            let before = (0..n).rev().take_while(beside);
            let after = (n + 1..parts.len()).take_while(beside);
            let others: Vec<usize> = before
                .chain(after)
                .filter(|i| parts[*i].level == level && parts[*i].one_of)
                .collect();
            others.into_iter().for_each(|i| off(on, i));
        }
        on.insert(parts[n].id.clone());
    }
    // what's under it comes on as the installer has it
    for i in under(n) {
        if parts[i].on {
            on.insert(parts[i].id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_the_library_says_what_adding_does() {
        let game = |name: &str, stores: &[&str], gone| Known {
            name: name.into(),
            stores: stores.iter().map(|s| s.to_string()).collect(),
            gone,
            ..Known::default()
        };
        let library = [
            game("Portal® 2", &["steam"], false),
            game("Celeste", &["custom"], false),
            game("Hades", &["custom"], true),
            game("Limbo", &["custom", "steam"], true),
        ];
        let note = |name: &str| known_note(&library, name);
        assert_eq!(note("Nothing"), None);
        assert_eq!(note("  "), None);
        let portal = note("PORTAL 2").unwrap();
        assert!(
            portal.contains("Steam") && portal.contains("Portal® 2"),
            "{portal}"
        );
        assert!(note("celeste").unwrap().contains("another name"));
        for game in ["Hades", "Limbo"] {
            assert!(note(game).unwrap().contains("brings it back"));
        }
    }

    #[test]
    fn your_own_copy_is_told_from_a_stores() {
        let copy = |store: &str, installed, dir: Option<&str>| data::Copy {
            store: store.into(),
            store_id: "1".into(),
            installed,
            install_dir: dir.map(Into::into),
            size_bytes: None,
            cared_for: false,
        };
        let steam = copy("steam", true, Some("/games/Limbo"));
        assert!(own_gone(&[steam.clone(), copy("custom", false, None)]));
        assert!(!own_gone(&[
            steam.clone(),
            copy("custom", true, Some("/own"))
        ]));
        // on a drive that isn't there now
        assert!(!own_gone(&[copy("custom", false, Some("/own"))]));
        assert!(!own_gone(&[steam]));
        let known = |stores: &[&str], installed| Known {
            stores: stores.iter().map(|s| s.to_string()).collect(),
            installed,
            ..Known::default()
        };
        assert!(known(&["custom", "steam"], true).unsure());
        assert!(known(&["custom"], false).unsure());
        assert!(!known(&["custom"], true).unsure());
        assert!(!known(&["steam", "gog"], false).unsure());
    }

    #[test]
    fn a_search_keeps_the_picked_program() {
        let programs = ["/g/Game.exe", "/g/Setup.exe", "/g/tools/Editor.exe"].map(|p| Program {
            path: p.into(),
            name: file_name(Path::new(p)),
        });
        let names = |query: &str, picked: Option<&str>| {
            let paths: Vec<&Path> = programs.iter().map(|p| p.path.as_path()).collect();
            let picked = picked.map(PathBuf::from);
            let (found, none) = listed(&programs, short_paths(&paths), query, picked.as_ref());
            let names: Vec<String> = found.iter().map(|(p, _)| p.name.clone()).collect();
            (names.join(" "), none)
        };
        assert_eq!(names("", None).0.split(' ').count(), 3);
        assert_eq!(names("tools", None), ("Editor.exe".into(), false));
        let picked = Some("/g/Game.exe");
        assert_eq!(
            names("editor", picked),
            ("Game.exe Editor.exe".into(), false)
        );
        assert_eq!(names("nothing", picked), ("Game.exe".into(), true));
        assert_eq!(names("nothing", None), (String::new(), true));
    }

    fn part(id: &str, level: u32, one_of: bool) -> Part {
        Part {
            id: id.into(),
            kind: "component".into(),
            level,
            one_of,
            on: id == "music",
            ..Part::default()
        }
    }

    #[test]
    fn parts_go_together() {
        let parts = [
            part("game", 0, false),
            part("extras", 0, false),
            part("music", 1, false),
            part("art", 1, false),
            part("small", 0, true),
            part("large", 0, true),
        ];
        let mut on: BTreeSet<String> = ["game".into(), "small".into()].into();
        let ids = |on: &BTreeSet<String>| on.iter().cloned().collect::<Vec<_>>().join(" ");
        // one under another brings it along
        turn(&parts, &mut on, 3, true);
        assert_eq!(ids(&on), "art extras game small");
        // and goes with it
        turn(&parts, &mut on, 1, false);
        assert_eq!(ids(&on), "game small");
        // coming back, what's under it is as the installer has it
        turn(&parts, &mut on, 1, true);
        assert_eq!(ids(&on), "extras game music small");
        // only one of those
        turn(&parts, &mut on, 5, true);
        assert_eq!(ids(&on), "extras game large music");
    }

    #[test]
    fn parts_show_in_one_language() {
        let named = |name: &str, languages: &[&str]| Part {
            name: name.into(),
            languages: languages.iter().map(|l| l.to_string()).collect(),
            ..part("game", 0, false)
        };
        let look = Look {
            parts: vec![
                named("Игра", &["russian"]),
                named("Game", &["en"]),
                named("DirectX", &[]),
            ],
            ..Look::default()
        };
        let names = |l: &str| {
            let parts = parts_in(&look, Some(&l.to_string()));
            parts.into_iter().map(|p| p.name).collect::<Vec<_>>()
        };
        assert_eq!(names("en"), ["Game", "DirectX"]);
        assert_eq!(names("russian"), ["Игра", "DirectX"]);
    }

    #[test]
    fn a_part_that_must_be_on_stays() {
        let mut parts = [part("game", 0, false), part("engine", 1, false)];
        parts[1].fixed = true;
        let mut on: BTreeSet<String> = ["game".into(), "engine".into()].into();
        turn(&parts, &mut on, 0, false);
        assert_eq!(on, ["engine".to_string()].into());
    }

    #[test]
    fn paths_leave_out_what_they_share() {
        let p = |s: &'static str| Path::new(s);
        assert_eq!(
            short_paths(&[p("/g/Doom/doom.exe"), p("/g/Doom/bin/editor.exe")]),
            ["doom.exe", "bin/editor.exe"]
        );
        assert_eq!(short_paths(&[p("/g/Doom/doom.exe")]), ["doom.exe"]);
        assert!(short_paths(&[]).is_empty());
    }

    #[test]
    fn an_installer_in_a_line() {
        let look = Look {
            file: "/d/Setup.exe".into(),
            version: Some("1.0.3".into()),
            publisher: Some(String::new()),
            size_bytes: Some(5 * 1024 * 1024),
            ..Look::default()
        };
        assert_eq!(about(&look), "Setup.exe · 1.0.3 · 5 MB");
    }
}
