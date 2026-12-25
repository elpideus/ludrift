//! Settings → Proton and Wine: the Proton builds Windows games run with. One card holds the default
//! build, newer builds of the sources this PC has builds from (Update brings one, and removes the
//! older builds no game names) and the builds here; a second ([`ProtonSources`]) has each source
//! (GE-Proton, UMU-Proton, DW-Proton…): its Auto-update switch ([`crate::proton_updates`]), and its
//! releases when folded out, each with a Get button. The engine's `runtimes` actions do the work;
//! progress comes from the jobs model.

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::menus;
use crate::proton_picker::{For, Picked, ProtonPicker, natural, rank};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, DismissEvent, ElementId, Entity, EventEmitter, FontWeight,
    IntoElement, ObjectFit, ParentElement, Render, SharedString, Subscription, WeakEntity, Window,
    div, prelude::*, px, rgb,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Build {
    /// What games' settings and the default name it by.
    pub id: String,
    /// What it's listed as.
    pub name: String,
    pub kind: String,
    pub source: String,
    version: Option<String>,
    removable: bool,
    /// The source a build of Ludrift's came from.
    #[serde(default)]
    pub from: Option<String>,
    /// The release it is, when it's listed under another name.
    #[serde(default)]
    release: Option<String>,
    path: PathBuf,
}

impl Build {
    /// A build known only by its name.
    pub fn named(name: &str) -> Build {
        Build {
            id: name.into(),
            name: name.into(),
            kind: "proton".into(),
            source: String::new(),
            version: None,
            removable: false,
            from: None,
            release: None,
            path: PathBuf::new(),
        }
    }

    /// Its folder's name, which `runtimes remove` takes.
    fn folder(&self) -> String {
        self.path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| self.name.clone())
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Source {
    id: String,
    name: String,
    kind: String,
    site: String,
    /// Where all its releases are listed.
    page: String,
    /// It's updated by itself.
    keep_new: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Release {
    pub name: String,
    installed: bool,
    size_bytes: u64,
    #[serde(default)]
    published: String,
    /// Its page at its project's.
    #[serde(default)]
    page: String,
    /// Its folder, when it's here.
    #[serde(default)]
    folder: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Update {
    pub source: String,
    source_name: String,
    pub newest: Release,
    replaces: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Updated {
    name: String,
    removed: Vec<String>,
    kept: Vec<Kept>,
    /// The default was one of the older builds: it's the new one now.
    default_moved: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct Kept {
    name: String,
    /// Why it stays: `games`, `default`, `running`…
    why: String,
    games: Vec<String>,
}

/// What could take a build's place for the games that name it (`runtimes replacements`).
#[derive(Clone, Debug, Deserialize)]
struct Replacements {
    name: String,
    games: Vec<String>,
    newer: Option<String>,
    newest: Option<Release>,
    /// It's the default by its name: the build its games get becomes that.
    default: bool,
    /// Games that follow the default run with it.
    followed: bool,
    /// What those run with once it's gone (None: UMU-Proton).
    then: Option<String>,
    /// Why it can't be removed now.
    in_use: Option<String>,
}

/// What removing a build did.
#[derive(Clone, Debug, Deserialize)]
struct Removed {
    name: String,
    moved: Vec<String>,
    to: Option<String>,
}

/// Where a build's Remove was clicked: its row in the builds here, or under its source.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Here,
    Source,
}

/// A build games run with, about to go: what they get is asked, or told, under the row clicked.
struct Asking {
    /// The build, as `runtimes remove` takes it (its folder's name).
    key: String,
    place: Place,
    r: Replacements,
    /// The source's newest, being fetched to take its place.
    fetching: Option<String>,
}

/// What an answer of the engine changes.
type Change = Box<dyn FnOnce(&mut ProtonBuilds, &mut Context<ProtonBuilds>)>;

/// A row's right-click menu is open. It would go when its row moves, and the click meant for it would
/// land on what's there then: the rows stay as they are until it closes.
struct Held {
    /// The jobs there were as it opened: a row on its way is another height.
    jobs: BTreeSet<String>,
    /// What came in meanwhile.
    changes: Vec<Change>,
    _closes: [Subscription; 2],
}

/// A source's releases, once asked for.
enum Listed {
    Looking,
    Got(Vec<Release>),
    Failed(String),
}

pub struct ProtonBuilds {
    engine: Arc<Engine>,
    jobs: Entity<Jobs>,
    builds: Vec<Build>,
    /// The builds here have been asked for and answered.
    listed: bool,
    /// The default build chosen (None: the newest GE-Proton; a source's id: its latest).
    chosen: Option<String>,
    /// The build the default is now.
    default_now: Option<Build>,
    /// The build chosen isn't here any more: `default_now` stands in for it.
    gone: Option<String>,
    /// The source whose latest is the default, while no build of it is here.
    missing: Option<String>,
    /// That source was just picked: its newest build is fetched at once.
    fetch_missing: bool,
    /// The release being fetched is the default's.
    for_default: bool,
    /// The build each source's latest is now, by the source's id.
    latest: BTreeMap<String, String>,
    /// The bytes Ludrift's builds take, by their folders.
    sizes: BTreeMap<PathBuf, u64>,
    picker: Entity<ProtonPicker>,
    /// Where builds can come from, once the engine says.
    sources: Option<Vec<Source>>,
    /// The sources folded out, and the releases of each asked for so far.
    open: BTreeSet<String>,
    releases: BTreeMap<String, Listed>,
    updates: Vec<Update>,
    /// The games that name each build.
    used: BTreeMap<String, Vec<String>>,
    /// A release being fetched (an update's, or one picked).
    busy: Option<String>,
    /// A build is being removed, or looked at for that.
    removing: bool,
    /// A build games run with, about to be removed.
    asking: Option<Asking>,
    held: Option<Held>,
    /// The pictures of where builds come from, by source id (`runtimes.logos`).
    logos: BTreeMap<String, PathBuf>,
    /// The bytes files shared between Windows games save.
    shared: u64,
    note: Option<String>,
    error: Option<String>,
}

impl ProtonBuilds {
    pub fn new(engine: Arc<Engine>, jobs: Entity<Jobs>, cx: &mut Context<Self>) -> ProtonBuilds {
        cx.observe(&jobs, |_, _, cx| cx.notify()).detach();
        let picker = cx.new(|cx| ProtonPicker::new(engine.clone(), For::Default, cx));
        cx.subscribe(&picker, |this, _, Picked(name), cx| {
            this.set_default(name.clone(), cx)
        })
        .detach();
        // builds come and go by themselves too
        if let Some(changes) = crate::proton_updates::changes(cx) {
            cx.observe(&changes, |this, _, cx| {
                this.load(cx);
                this.reload_releases(cx);
            })
            .detach();
        }
        let s = ProtonBuilds {
            picker,
            engine,
            jobs,
            builds: Vec::new(),
            listed: false,
            chosen: None,
            default_now: None,
            gone: None,
            missing: None,
            fetch_missing: false,
            for_default: false,
            latest: BTreeMap::new(),
            sizes: BTreeMap::new(),
            sources: None,
            open: BTreeSet::new(),
            releases: BTreeMap::new(),
            updates: Vec::new(),
            used: BTreeMap::new(),
            busy: None,
            removing: false,
            asking: None,
            held: None,
            logos: BTreeMap::new(),
            shared: 0,
            note: None,
            error: None,
        };
        s.load(cx);
        // fetched the first time: the marks stand in meanwhile
        s.call(
            "runtimes.logos",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<BTreeMap<String, PathBuf>, String>, _| {
                this.logos = r.unwrap_or_default();
            },
        );
        s
    }

    /// Runs an action off the UI thread, then hands its answer to `done`: at once, or when the open
    /// menu closes.
    fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        action: &'static str,
        input: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        data::call(
            &self.engine,
            action,
            input,
            cx,
            |this: &mut Self, r, cx| match &mut this.held {
                Some(held) => held.changes.push(Box::new(|this, cx| done(this, r, cx))),
                None => done(this, r, cx),
            },
        );
    }

    /// A row's menu opens: the rows stay as they are.
    fn hold<M: EventEmitter<DismissEvent>>(&mut self, menu: &Entity<M>, cx: &mut Context<Self>) {
        self.let_go(cx);
        self.held = Some(Held {
            jobs: (self.jobs.read(cx).running.iter())
                .map(|j| j.name.clone())
                .collect(),
            changes: Vec::new(),
            _closes: [
                cx.subscribe(menu, |this, _, _: &DismissEvent, cx| this.let_go(cx)),
                cx.observe_release(menu, |this, _, cx| this.let_go(cx)),
            ],
        });
    }

    /// It closed: what came in meanwhile shows.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take() {
            for change in held.changes {
                change(self, cx);
            }
            cx.notify();
        }
    }

    /// The user does something here: no menu is open any more, and what was said last is over.
    fn begin(&mut self, cx: &mut Context<Self>) {
        self.let_go(cx);
        self.note = None;
        self.error = None;
        self.asking.take_if(|a| a.r.in_use.is_some());
    }

    /// Something is being fetched or removed: one at a time.
    fn working(&self) -> bool {
        self.busy.is_some() || self.removing
    }

    /// Where builds come from, drawn, in the place `place` names.
    fn logo(&self, place: String, source: &str) -> AnyElement {
        picture(SharedString::from(place), &self.logos, source, 32.)
    }

    /// The words the settings' search finds this by.
    pub fn words(&self) -> Vec<String> {
        let mut w: Vec<String> = self.builds.iter().map(|b| b.name.clone()).collect();
        let more = [
            "proton-builds-default",
            "proton-picker-latest",
            "prefs-panel-shared",
        ];
        w.extend(more.map(|id| t(id).to_string()));
        w
    }

    /// The words "Get a build" is found by: the sources and what they're for.
    pub fn source_words(&self) -> Vec<String> {
        let sources = self.sources.iter().flatten();
        sources
            .flat_map(|s| [s.name.clone(), about(&s.id)])
            .chain(["proton-builds-auto", "proton-builds-auto-detail"].map(|id| t(id).to_string()))
            .collect()
    }

    /// What's here, the default, the sources, what games use, the updates (the network, kept for an
    /// hour).
    fn load(&self, cx: &mut Context<Self>) {
        self.picker.update(cx, |p, cx| p.load_builds(cx));
        self.call(
            "runtimes.list",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Build>, String>, _| {
                this.listed = true;
                if let Ok(list) = r {
                    this.builds = list;
                }
            },
        );
        self.call(
            "runtimes.default",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                if let Ok(v) = r {
                    let text = |v: &Value| v.as_str().map(str::to_string);
                    this.chosen = text(&v["chosen"]);
                    this.default_now = Build::deserialize(&v["runtime"]).ok();
                    this.gone = text(&v["gone"]);
                    this.missing = text(&v["missing"]);
                    if std::mem::take(&mut this.fetch_missing) && this.busy.is_none() {
                        this.get_missing(cx);
                    }
                }
            },
        );
        self.call(
            "runtimes.sources",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Source>, String>, _| {
                this.sources = Some(r.unwrap_or_default());
            },
        );
        self.call(
            "runtimes.latest",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Value>, String>, _| {
                let latest = r.unwrap_or_default().into_iter().filter_map(|l| {
                    Some((
                        l["id"].as_str()?.to_string(),
                        l["build"].as_str()?.to_string(),
                    ))
                });
                this.latest = latest.collect();
            },
        );
        self.call(
            "runtimes.sizes",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<BTreeMap<PathBuf, u64>, String>, _| {
                this.sizes = r.unwrap_or_default();
            },
        );
        self.call(
            "settings.builds",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<BTreeMap<String, Vec<String>>, String>, _| {
                this.used = r.unwrap_or_default();
            },
        );
        self.call(
            "runtimes.updates",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Update>, String>, _| {
                this.updates = r.unwrap_or_default();
            },
        );
        self.call(
            "prefix.shared",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, _| {
                this.shared = r.ok().and_then(|v| v["saved_bytes"].as_u64()).unwrap_or(0);
            },
        );
    }

    fn load_releases(&mut self, source: String, cx: &mut Context<Self>) {
        self.releases
            .entry(source.clone())
            .or_insert(Listed::Looking);
        self.call(
            "runtimes.available",
            json!({ "source": source }),
            cx,
            move |this: &mut ProtonBuilds, r: Result<Vec<Release>, String>, _| {
                let listed = match r {
                    Ok(list) => Listed::Got(list),
                    Err(e) => Listed::Failed(e),
                };
                this.releases.insert(source, listed);
            },
        );
    }

    /// The lists asked for so far again, to show what's here now (kept for an hour: no network).
    fn reload_releases(&mut self, cx: &mut Context<Self>) {
        let asked: Vec<String> = self.releases.keys().cloned().collect();
        for source in asked {
            self.load_releases(source, cx);
        }
    }

    /// Folds a source out (asking for its releases the first time, or after a failure) or in.
    fn toggle(&mut self, source: String, cx: &mut Context<Self>) {
        self.let_go(cx);
        if !self.open.remove(&source) {
            self.open.insert(source.clone());
            if !matches!(self.releases.get(&source), Some(Listed::Got(_))) {
                self.releases.remove(&source);
                self.load_releases(source, cx);
            }
        }
        cx.notify();
    }

    /// Sets the default build ("": the newest GE-Proton; a source's id: its latest, fetched now
    /// when no build of it is here).
    fn set_default(&mut self, name: String, cx: &mut Context<Self>) {
        self.begin(cx);
        self.call(
            "runtimes.set-default",
            json!({ "name": name }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.fetch_missing = r.is_ok();
                this.error = r.err();
                this.load(cx);
            },
        );
    }

    /// Fetches the newest build of the source the default is the latest of.
    fn get_missing(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.missing.clone() else {
            return;
        };
        self.begin(cx);
        self.for_default = true;
        self.busy = Some(self.source_name(&source));
        self.call(
            "runtimes.available",
            json!({ "source": source }),
            cx,
            move |this: &mut ProtonBuilds, r: Result<Vec<Release>, String>, cx| {
                let newest = r.map(|list| list.into_iter().next());
                match newest {
                    Ok(Some(newest)) => return this.get(source, newest.name, cx),
                    Ok(None) => this.error = Some(t("proton-builds-none").into()),
                    Err(e) => this.error = Some(e),
                }
                this.busy = None;
                this.for_default = false;
            },
        );
        cx.notify();
    }

    /// Turns a source's Auto-update on or off.
    fn keep_new(&mut self, source: &str, on: bool, cx: &mut Context<Self>) {
        self.begin(cx);
        // the switch moves at once
        let mut sources = self.sources.iter_mut().flatten();
        if let Some(s) = sources.find(|s| s.id == source) {
            s.keep_new = on;
        }
        self.call(
            "runtimes.keep-new",
            json!({ "source": source, "on": on }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.error = r.err();
                this.load(cx);
            },
        );
        cx.notify();
    }

    /// A source's name, as people say it.
    fn source_name(&self, id: &str) -> String {
        let mut sources = self.sources.iter().flatten();
        let source = sources.find(|s| s.id == id);
        source.map_or_else(|| id.to_string(), |s| s.name.clone())
    }

    /// The games that name a build, or its source's Latest while it's that.
    fn games_of(&self, b: &Build) -> Vec<String> {
        let folder = b.folder();
        let latest = self.latest.iter().filter(|(_, build)| **build == b.name);
        let names = [
            Some(&b.id),
            Some(&b.name),
            Some(&folder),
            b.release.as_ref(),
        ];
        // (a source's id is its latest, also when a build's folder is called so)
        let own = names.into_iter().flatten();
        let own = own.filter(|n| !self.sources.iter().flatten().any(|s| s.id == **n));
        let names = own.chain(latest.map(|(id, _)| id));
        let mut games: Vec<String> = Vec::new();
        for game in names.filter_map(|n| self.used.get(n)).flatten() {
            if !games.contains(game) {
                games.push(game.clone());
            }
        }
        games
    }

    /// A release on its way: fetched here, or by Auto-update or a game's start.
    fn coming(&self, name: &str, cx: &App) -> bool {
        let job = match &self.held {
            Some(held) => held.jobs.contains(name),
            None => self.jobs.read(cx).get(name).is_some(),
        };
        job || self.busy.as_deref() == Some(name)
    }

    /// Fetches one release of a source.
    fn get(&mut self, source: String, name: String, cx: &mut Context<Self>) {
        self.begin(cx);
        self.busy = Some(name.clone());
        self.call(
            "runtimes.install",
            json!({ "source": source, "name": name }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.busy = None;
                this.for_default = false;
                this.error = r.err();
                this.load(cx);
                this.reload_releases(cx);
            },
        );
        cx.notify();
    }

    /// Brings a source's newest build; the older ones no game names go.
    fn update(&mut self, u: &Update, cx: &mut Context<Self>) {
        self.begin(cx);
        self.busy = Some(u.newest.name.clone());
        self.call(
            "runtimes.update",
            json!({ "source": u.source }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Updated, String>, cx| {
                this.busy = None;
                match r {
                    Ok(done) => this.note = Some(updated_note(&done)),
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
                this.reload_releases(cx);
            },
        );
        cx.notify();
    }

    /// Removes a build; when games name it, or follow the default to it, asks first.
    fn ask_remove(&mut self, key: String, place: Place, cx: &mut Context<Self>) {
        self.begin(cx);
        if self.working() {
            return;
        }
        self.removing = true;
        self.asking = None;
        let asked = key.clone();
        self.call(
            "runtimes.replacements",
            json!({ "name": key }),
            cx,
            move |this: &mut ProtonBuilds, r: Result<Replacements, String>, cx| {
                this.removing = false;
                match r {
                    Ok(r) if r.in_use.is_none() && r.games.is_empty() && !r.followed => {
                        this.remove(asked, None, cx)
                    }
                    Ok(r) => {
                        this.asking = Some(Asking {
                            key: asked,
                            place,
                            r,
                            fetching: None,
                        })
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }

    /// Removes a build. `games_to`: the build its games get first (a release not here is fetched;
    /// empty: the default build).
    fn remove(&mut self, key: String, games_to: Option<String>, cx: &mut Context<Self>) {
        self.begin(cx);
        if self.working() {
            return;
        }
        self.removing = true;
        // the newest, fetched first: its bar shows where the question was
        let fetching = self.asking.as_ref().and_then(|a| {
            let n = a.r.newest.as_ref().filter(|n| !n.installed)?;
            (games_to.as_deref() == Some(n.name.as_str())).then(|| n.name.clone())
        });
        let fetches = fetching.is_some();
        match (&mut self.asking, fetching) {
            (Some(a), Some(name)) => {
                a.fetching = Some(name.clone());
                self.busy = Some(name);
            }
            _ => self.asking = None,
        }
        self.call(
            "runtimes.remove",
            json!({ "name": key, "games_to": games_to }),
            cx,
            move |this: &mut ProtonBuilds, r: Result<Removed, String>, cx| {
                this.removing = false;
                if fetches {
                    this.busy = None;
                }
                this.asking = None;
                match r {
                    Ok(done) => this.note = Some(removed_note(&done)),
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
                this.reload_releases(cx);
            },
        );
        cx.notify();
    }

    /// What the games of a build about to go get instead is asked: the closest newer build here, the
    /// source's newest (fetched when it isn't here), or the default build. With none that name it, what
    /// the ones on the default get is told, before it goes. While a game runs with it, that's all there
    /// is to say.
    fn ask_row(&self, a: &Asking, cx: &mut Context<Self>) -> AnyElement {
        let indent = |el: gpui_kit::Div| match a.place {
            Place::Source => inner(el),
            // in line with the builds' names, past their marks
            Place::Here => div()
                .pl(px(56.))
                .pr_3()
                .py_2()
                .border_t_1()
                .border_color(theme::edge())
                .child(el),
        };
        if let Some(name) = &a.fetching {
            return indent(self.progress(name, cx)).into_any_element();
        }
        if let Some(why) = a.r.in_use.clone() {
            let said = div().text_sm().text_color(theme::danger()).child(why);
            return indent(said).into_any_element();
        }
        let named = !a.r.games.is_empty();
        let name = || ("name", a.r.name.as_str().into());
        // umu brings its own when there's none
        let umu = || self.source_name("umu-proton");
        let then = a.r.then.clone().unwrap_or_else(umu);
        let text = match named {
            true => tf(
                "proton-builds-remove-ask",
                &[
                    ("count", a.r.games.len().into()),
                    ("games", a.r.games.join(", ").into()),
                    name(),
                ],
            ),
            false => {
                let then = ("then", then.as_str().into());
                tf("proton-builds-remove-default", &[name(), then])
            }
        };
        let choices = match named {
            true => self.replacing(a, &then, cx),
            false => {
                let key = a.key.clone();
                let remove = controls::button("remove-default")
                    .danger()
                    .small()
                    .label(t("prefs-panel-remove"))
                    .off(self.working())
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.remove(key.clone(), None, cx)),
                    );
                vec![remove.into_any_element()]
            }
        };
        let cancel = controls::button("give-cancel")
            .ghost()
            .small()
            .label(t("proton-builds-cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.asking = None;
                cx.notify();
            }));
        // the default moves too
        let too = (named && a.r.followed).then(|| match a.r.default {
            true => t("proton-builds-remove-default-too").to_string(),
            false => {
                let then = [("then", then.as_str().into())];
                tf("proton-builds-remove-followed-too", &then)
            }
        });
        indent(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(text))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(choices)
                        .child(cancel),
                )
                .children(too.map(|too| div().text_sm().text_color(theme::text_soft()).child(too))),
        )
        .into_any_element()
    }

    /// The builds that can take a build's place for its games, each a button that removes it then.
    /// `then`: what the default is without it.
    fn replacing(&self, a: &Asking, then: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let button =
            |id: &'static str, label: String, to: String| {
                let key = a.key.clone();
                controls::button(id)
                    .outline()
                    .small()
                    .label(label)
                    .off(self.working())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.remove(key.clone(), Some(to.clone()), cx)
                    }))
                    .into_any_element()
            };
        let folder_of = |name: &str| {
            let build = self.builds.iter().find(|b| b.name == name);
            build.map(|b| b.folder())
        };
        // the newest may be the closer newer build itself
        let newest = a.r.newest.as_ref().filter(|n| {
            a.r.newer.is_none()
                || n.folder.is_none()
                || n.folder != a.r.newer.as_deref().and_then(folder_of)
        });
        let mut choices = Vec::new();
        if let Some(newer) = &a.r.newer {
            let label = match (&a.r.newest, newest) {
                (Some(_), None) => {
                    let name = [("name", newer.as_str().into())];
                    tf("proton-builds-give-newest", &name)
                }
                _ => newer.clone(),
            };
            choices.push(button("give-newer", label, newer.clone()));
        }
        if let Some(n) = newest {
            let name = ("name", n.name.as_str().into());
            let label = match n.installed {
                true => tf("proton-builds-give-newest", &[name]),
                false => {
                    let size = ("size", data::size(n.size_bytes).into());
                    tf("proton-builds-give-newest-get", &[name, size])
                }
            };
            choices.push(button("give-newest", label, n.name.clone()));
        }
        let default = tf("proton-builds-give-default", &[("name", then.into())]);
        choices.push(button("give-default", default, String::new()));
        choices
    }

    /// The question under a row, when it's that build's.
    fn asked_under(
        &self,
        place: Place,
        keys: &[&str],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let a = self.asking.as_ref()?;
        (a.place == place && keys.contains(&a.key.as_str())).then(|| self.ask_row(a, cx))
    }

    /// A release on its way: its name, how far, a bar.
    fn progress(&self, name: &str, cx: &App) -> gpui_kit::Div {
        // (one that ended while the rows are held is done)
        let gone = if self.held.is_some() { 1. } else { 0. };
        let fraction = self.jobs.read(cx).get(name).map_or(gone, |j| j.fraction());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(div().text_xs().child(tf(
                "prefs-panel-installing",
                &[
                    ("name", name.into()),
                    ("percent", (fraction * 100.0).round().into()),
                ],
            )))
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(theme::control())
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(theme::accent())
                            .w(gpui_kit::relative(fraction)),
                    ),
            )
    }

    /// The default build, picked from the sources' latest and the Proton builds here.
    fn default_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.chosen.clone().unwrap_or_default();
        self.picker.update(cx, |p, cx| {
            p.offer_here(t("proton-builds-newest-ge").into(), current, cx)
        });
        help::row(
            Label::new("proton-default", t("proton-builds-default"))
                .help(t("proton-builds-default-help"))
                .detail(self.default_detail()),
            self.picker.clone(),
        )
    }

    /// The build a default that moves by itself is now, and what moves it.
    fn default_detail(&self) -> String {
        let latest = match self.chosen.as_deref() {
            None => None,
            Some("valve") => Some(t("proton-builds-moved-by-steam")),
            Some(id) => match self.sources.iter().flatten().find(|s| s.id == id) {
                Some(s) if s.keep_new => Some(t("proton-builds-auto-is-on")),
                Some(_) => Some(t("proton-builds-auto-is-off")),
                // a build by its name stays, but for a package's
                None => {
                    let build = self.default_now.as_ref().filter(|b| b.id == id);
                    return match build.is_some_and(|b| b.source == "steam-system") {
                        true => t("proton-builds-moved-by-system").into(),
                        false => String::new(),
                    };
                }
            },
        };
        let now = self.default_now.as_ref().filter(|_| self.missing.is_none());
        let now = now.map(|b| {
            let name = [("name", b.name.as_str().into())];
            tf("proton-picker-latest-now", &name)
        });
        now.into_iter()
            .chain(latest.map(String::from))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// A newer build of a source: Update brings it.
    fn update_row(&self, u: Update, cx: &mut Context<Self>) -> AnyElement {
        let mut detail = tf(
            "proton-builds-update-detail",
            &[
                ("source", u.source_name.as_str().into()),
                ("old", u.replaces.join(", ").into()),
                ("size", data::size(u.newest.size_bytes).into()),
            ],
        );
        let mut sources = self.sources.iter().flatten();
        if sources.any(|s| s.id == u.source && s.keep_new) {
            detail = format!("{detail} · {}", t("proton-builds-by-itself"));
        }
        let tip = tf(
            "proton-builds-update-tip",
            &[
                ("name", u.newest.name.as_str().into()),
                ("source", u.source_name.as_str().into()),
            ],
        );
        marked_row(
            self.logo(format!("logo-update-{}", u.source), &u.source),
            Label::new(format!("update-{}", u.source), u.newest.name.clone()).detail(detail),
            controls::button(ElementId::from(SharedString::from(format!(
                "update-{}",
                u.source
            ))))
            .primary()
            .small()
            .label(t("proton-builds-update"))
            .tooltip(tip)
            .off(self.working())
            .on_click(cx.listener(move |this, _, _, cx| this.update(&u, cx))),
        )
        .into_any_element()
    }

    /// Over the builds here: what Ludrift's own take together.
    fn total_row(&self) -> AnyElement {
        let total: u64 = self.sizes.values().sum();
        let small = || div().text_xs().text_color(theme::text_dim());
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .pt_3()
            .pb_1()
            .border_t_1()
            .border_color(theme::edge())
            .child(small().child(t("proton-builds-on-this-pc")))
            .children((total > 0).then(|| {
                let size = [("size", data::size(total).into())];
                small().child(tf("proton-builds-total", &size))
            }))
            .into_any_element()
    }

    /// One build here: where it's from, its size, the games that use it; Remove.
    fn build_row(&self, b: &Build, cx: &mut Context<Self>) -> AnyElement {
        let from = b.from.as_deref().map(|f| self.source_name(f));
        let version = b.version.clone().filter(|v| *v != b.name);
        let size = self.sizes.get(&b.path).map(|size| data::size(*size));
        let detail = [Some(from.unwrap_or_else(|| place(&b.source))), version]
            .into_iter()
            .chain([size, used_by(&self.games_of(b))])
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let remove = b.removable.then(|| {
            let folder = b.folder();
            controls::button(ElementId::from(SharedString::from(format!(
                "rm-{}",
                b.name
            ))))
            .ghost()
            .small()
            .icon(Icon::new(Lucide::Trash))
            .tooltip(t("prefs-panel-remove"))
            .off(self.working())
            .on_click(
                cx.listener(move |this, _, _, cx| this.ask_remove(folder.clone(), Place::Here, cx)),
            )
        });
        // (what stands in for one that isn't here isn't the default)
        let stands_in = self.missing.is_some() || self.gone.is_some();
        let default = !stands_in && self.default_now.as_ref().is_some_and(|d| d.id == b.id);
        let row = marked_row(
            self.logo(format!("logo-runtime-{}", b.name), build_source(b)),
            Label::new(format!("runtime-{}", b.name), b.name.clone())
                .detail(detail)
                .badge(default.then(|| t("proton-builds-is-default")), true),
            div().children(remove),
        )
        .id(SharedString::from(format!("build-row-{}", b.name)));
        let menu = self.menu_of(b, Place::Here, cx);
        with_menu(row, menu.view.clone(), move |m| menu.items(m, None))
    }

    /// The default isn't here any more: what games run with instead, and the way to pick another.
    fn gone_row(&self) -> Option<AnyElement> {
        let now = self.default_now.as_ref().map(|b| b.name.as_str());
        let text = gone_note(self.gone.as_deref()?, now);
        let picker = self.picker.clone();
        let pick = controls::button("pick-default")
            .small()
            .label(t("proton-builds-pick"))
            .on_click(move |_, window, cx| {
                picker.update(cx, |p, cx| p.show(true, window, cx));
            });
        Some(help::plain(
            div()
                .flex()
                .items_center()
                .gap_3()
                .w_full()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(14.))
                        .flex_none()
                        .text_color(theme::warning()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(theme::text_soft())
                        .child(text),
                )
                .child(div().flex_none().child(pick)),
        ))
    }

    /// The default is the latest of a source with no build here: it's on its way, or a button
    /// brings it.
    fn missing_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let source = self.missing.as_ref()?;
        if let Some(name) = self.busy.as_ref().filter(|_| self.for_default) {
            return Some(help::plain(self.progress(name, cx)));
        }
        let steams = source == "valve";
        let (name, detail) = match steams {
            true => (
                t("proton-picker-valve").into(),
                "proton-builds-missing-valve",
            ),
            false => (self.source_name(source), "proton-builds-missing-detail"),
        };
        let get = (!steams).then(|| {
            controls::button("get-missing")
                .primary()
                .small()
                .label(t("proton-builds-get-now"))
                .off(self.working())
                .on_click(cx.listener(|this, _, _, cx| this.get_missing(cx)))
        });
        let title = tf("proton-builds-missing", &[("source", name.into())]);
        Some(
            marked_row(
                self.logo("logo-missing".into(), source),
                Label::new("default-missing", title).detail(t(detail)),
                div().children(get),
            )
            .into_any_element(),
        )
    }

    /// What Auto-update does, then each Proton source on a row: its switch, and its releases when
    /// folded out (Get, or Here).
    pub fn sources_part(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let auto = help::row(
            Label::new("auto-update", t("proton-builds-auto"))
                .help(t("proton-builds-auto-help"))
                .detail(t("proton-builds-auto-detail")),
            div(),
        );
        let mut rows: Vec<AnyElement> = Vec::new();
        let sources = self.sources.iter().flatten();
        let sources: Vec<Source> = sources.filter(|s| s.kind == "proton").cloned().collect();
        for src in &sources {
            let open = self.open.contains(&src.id);
            rows.push(self.source_row(src, open, cx));
            if !open {
                continue;
            }
            let found = match self.releases.get(&src.id) {
                None | Some(Listed::Looking) => None,
                Some(Listed::Failed(e)) => Some(vec![inner_note(e.clone(), theme::danger())]),
                Some(Listed::Got(list)) if list.is_empty() => {
                    Some(vec![inner_note(t("proton-builds-none"), theme::text_dim())])
                }
                Some(Listed::Got(list)) => {
                    let mut found = Vec::new();
                    for (n, r) in list.iter().enumerate() {
                        found.push(self.release_row(&src.id, r, n == 0, cx));
                        let folder = r.folder.as_deref().unwrap_or_default();
                        found.extend(self.asked_under(Place::Source, &[folder], cx));
                    }
                    Some(found)
                }
            };
            let id = SharedString::from(format!("releases-{}", src.id));
            rows.push(fade::swap(id, found.map(column), releases_shape).into_any_element());
            rows.push(all_of(src));
        }
        let rows = self.sources.is_some().then(|| column(rows));
        help::rows()
            .child(auto)
            .child(fade::swap("sources", rows, sources_shape))
            .into_any_element()
    }

    /// One source: what its builds are for, how many are here, its Auto-update switch.
    fn source_row(&self, src: &Source, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let from = |b: &&Build| b.from.as_deref() == Some(src.id.as_str());
        let here = self.builds.iter().filter(from).count();
        let on = src.keep_new;
        let (fold, switch) = (src.id.clone(), src.id.clone());
        let auto = div()
            .id(SharedString::from(format!("auto-{}", src.id)))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            // beside the switch isn't the row
            .on_click(|_, _, cx| cx.stop_propagation())
            .cursor_default()
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("proton-builds-auto")),
            )
            .child(
                controls::switch(SharedString::from(format!("auto-switch-{}", src.id)))
                    .checked(on)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.keep_new(&switch, *on, cx);
                    })),
            );
        let row = div()
            .id(ElementId::from(SharedString::from(format!(
                "source-{}",
                src.id
            ))))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .cursor_pointer()
            // fainter than elsewhere: the switch and the count have the usual colour themselves
            .hover(|s| {
                s.bg(gpui_kit::Rgba {
                    a: 0.35,
                    ..theme::hover()
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), cx)))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .small()
                .text_color(theme::text_dim()),
            )
            .child(self.logo(format!("logo-source-{}", src.id), &src.id))
            .child(
                Label::new(format!("source-{}-name", src.id), src.name.clone())
                    .detail(about(&src.id))
                    .badge(
                        (here > 0)
                            .then(|| tf("proton-builds-here-count", &[("count", here.into())])),
                        false,
                    ),
            )
            .child(auto);
        let (view, src) = (cx.entity().downgrade(), src.clone());
        with_menu(row, view.clone(), move |menu| {
            let (fold, auto) = (view.clone(), view.clone());
            let (id, kept) = (src.id.clone(), src.id.clone());
            let turn = match on {
                true => "proton-builds-auto-turn-off",
                false => "proton-builds-auto-turn-on",
            };
            let (icon, label) = match open {
                true => (IconName::ChevronDown, "proton-builds-fold-in"),
                false => (IconName::ChevronRight, "proton-builds-fold-out"),
            };
            let menu = menu
                .item(
                    controls::menu_item(icon, t(label), false).on_click(move |_, _, cx| {
                        let id = id.clone();
                        fold.update(cx, |this, cx| this.toggle(id, cx)).ok();
                    }),
                )
                .item(
                    controls::menu_item(Lucide::RefreshCw, t(turn), false).on_click(
                        move |_, _, cx| {
                            auto.update(cx, |this, cx| this.keep_new(&kept, !on, cx))
                                .ok();
                        },
                    ),
                );
            menus::link_items(menu.separator(), src.page.clone())
        })
    }

    /// One release of a folded-out source: its name, date and size, then Get or Here.
    fn release_row(
        &self,
        source: &str,
        r: &Release,
        newest: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.coming(&r.name, cx) {
            return inner(self.progress(&r.name, cx)).into_any_element();
        }
        let build = r
            .folder
            .as_ref()
            .and_then(|f| self.builds.iter().find(|b| &b.folder() == f));
        let used = build.and_then(|b| used_by(&self.games_of(b)));
        let detail = [r.published.clone(), data::size(r.size_bytes)]
            .into_iter()
            .chain(used)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let control: AnyElement = if let Some(folder) = r.folder.clone().filter(|_| r.installed) {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(t("proton-builds-here")),
                )
                .child(
                    controls::button(ElementId::from(SharedString::from(format!(
                        "rm-release-{}",
                        r.name
                    ))))
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::Trash))
                    .tooltip(t("prefs-panel-remove"))
                    .off(self.working())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask_remove(folder.clone(), Place::Source, cx)
                    })),
                )
                .into_any_element()
        } else if r.installed {
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("proton-builds-here"))
                .into_any_element()
        } else {
            let (source, name) = (source.to_string(), r.name.clone());
            controls::button(ElementId::from(SharedString::from(format!(
                "get-{}",
                r.name
            ))))
            .small()
            .icon(IconName::Plus)
            .label(t("proton-builds-get"))
            .off(self.working())
            .on_click(cx.listener(move |this, _, _, cx| this.get(source.clone(), name.clone(), cx)))
            .into_any_element()
        };
        let row = inner(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Label::new(format!("release-{}", r.name), r.name.clone())
                        .detail(detail)
                        .badge(newest.then(|| t("proton-builds-newest")), true),
                )
                .child(div().flex_none().child(control)),
        )
        .min_h(px(48.))
        .id(SharedString::from(format!("release-row-{}", r.name)));
        let view = cx.entity().downgrade();
        let here = build.map(|b| self.menu_of(b, Place::Source, cx));
        let get = (!r.installed && !self.working()).then(|| source.to_string());
        let r = r.clone();
        with_menu(row, view.clone(), move |menu| {
            if let Some(here) = &here {
                return here.items(menu, Some(&r.page));
            }
            let menu = match &get {
                Some(source) => {
                    let (view, source, name) = (view.clone(), source.clone(), r.name.clone());
                    let get = controls::menu_item(IconName::Plus, t("proton-builds-get"), false);
                    menu.item(get.on_click(move |_, _, cx| {
                        let (source, name) = (source.clone(), name.clone());
                        view.update(cx, |this, cx| {
                            // another may have begun while the menu was open, or ended
                            this.let_go(cx);
                            if !this.working() {
                                this.get(source, name, cx);
                            }
                        })
                        .ok();
                    }))
                }
                None => menu,
            };
            let menu = menu.item(menus::copy_item(t("proton-builds-copy-name"), &*r.name));
            with_page(menu, &r.page)
        })
    }

    /// What can be done with a build here, for its right-click menu.
    fn menu_of(&self, b: &Build, place: Place, cx: &Context<Self>) -> BuildMenu {
        BuildMenu {
            view: cx.entity().downgrade(),
            id: b.id.clone(),
            name: b.name.clone(),
            key: b.folder(),
            path: b.path.display().to_string(),
            // the default already, or no build Windows games can run with
            default: b.kind == "proton" && self.chosen.as_deref() != Some(b.id.as_str()),
            remove: b.removable && !self.working(),
            place,
        }
    }
}

/// The right-click menu of a build that's here.
struct BuildMenu {
    view: WeakEntity<ProtonBuilds>,
    id: String,
    name: String,
    /// What `runtimes remove` takes.
    key: String,
    path: String,
    default: bool,
    remove: bool,
    place: Place,
}

impl BuildMenu {
    /// `page`: its release's, where that's known.
    fn items(&self, mut menu: PopupMenu, page: Option<&str>) -> PopupMenu {
        if self.default {
            let (view, id) = (self.view.clone(), self.id.clone());
            let set = controls::menu_item(IconName::Check, t("proton-builds-set-default"), false);
            menu = menu.item(set.on_click(move |_, _, cx| {
                let id = id.clone();
                view.update(cx, |this, cx| this.set_default(id, cx)).ok();
            }));
        }
        menu = menu
            .item(menus::folder_item(&*self.path))
            .item(menus::copy_item(t("proton-builds-copy-name"), &*self.name));
        if let Some(page) = page {
            menu = with_page(menu, page);
        }
        if self.remove {
            let (view, key, place) = (self.view.clone(), self.key.clone(), self.place);
            let remove =
                controls::menu_item(Icon::new(Lucide::Trash), t("prefs-panel-remove"), true);
            menu = menu.separator().item(remove.on_click(move |_, _, cx| {
                let key = key.clone();
                view.update(cx, |this, cx| this.ask_remove(key, place, cx))
                    .ok();
            }));
        }
        menu
    }
}

/// A row with a right-click menu, which keeps the rows where they are while it's open.
fn with_menu(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    view: WeakEntity<ProtonBuilds>,
    items: impl Fn(PopupMenu) -> PopupMenu + 'static,
) -> AnyElement {
    menus::context(row, move |menu, _, cx| {
        let this = cx.entity();
        view.update(cx, |builds, cx| builds.hold(&this, cx)).ok();
        items(menu)
    })
    .into_any_element()
}

/// A release's page, when its site has one.
fn with_page(menu: PopupMenu, page: &str) -> PopupMenu {
    match page.is_empty() {
        true => menu,
        false => menus::link_items(menu.separator(), page),
    }
}

/// "Used by 2 games: …"; nothing when none does.
fn used_by(games: &[String]) -> Option<String> {
    let said = [
        ("count", games.len().into()),
        ("games", games.join(", ").into()),
    ];
    (!games.is_empty()).then(|| tf("proton-builds-used-by", &said))
}

/// Under a source's releases: the way to all of them, where they come from.
fn all_of(src: &Source) -> AnyElement {
    let page = src.page.clone();
    let site = [("site", src.site.as_str().into())];
    inner(
        div().flex().child(
            controls::button(SharedString::from(format!("all-{}", src.id)))
                .ghost()
                .small()
                .ml(px(-8.))
                .icon(Icon::new(Lucide::ExternalLink))
                .label(tf("proton-builds-all-on", &site))
                .on_click(move |_, _, _| crate::pages::open(&page)),
        ),
    )
    .into_any_element()
}

/// Where builds come from, drawn: the project's own picture, else Ludrift's mark. `place` names
/// where it's drawn.
pub(crate) fn picture(
    place: impl Into<ElementId>,
    logos: &BTreeMap<String, PathBuf>,
    source: &str,
    size: f32,
) -> AnyElement {
    let id = if source == "steam-runtime" {
        "valve"
    } else {
        source
    };
    match logos.get(id) {
        Some(path) => fade::picture(place, Some(path.display().to_string()))
            .fit(ObjectFit::Contain)
            .or(mark(source, size))
            .flex_none()
            .size(px(size))
            .rounded(px(size * 0.19))
            .into_any_element(),
        None => mark(source, size),
    }
}

/// Ludrift's mark for where builds come from, until its picture is here (or when it can't be
/// fetched): a coloured tile with a short name.
fn mark(source: &str, size: f32) -> AnyElement {
    let (text, color) = match source {
        "ge-proton" => ("GE", 0xc8582a),
        "umu-proton" => ("UMU", 0x7457c9),
        "dw-proton" => ("DW", 0xc4507f),
        "proton-cachyos" => ("C", 0x16897e),
        "proton-em" => ("EM", 0xb83c3a),
        "proton-twintail" => ("TT", 0x9a5ab8),
        "proton-sarek" => ("S", 0x3467c0),
        "proton-sarek-async" => ("SA", 0x2a86b8),
        "proton-rtsp" => ("RT", 0x3a8a47),
        "valve" | "steam-runtime" => ("V", 0x4d5b6b),
        "wine" => ("W", 0x6e4a4a),
        _ => ("P", 0x555555),
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(size * 0.19))
        .bg(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px((size * 0.38).max(7.)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xffffff))
        .child(text)
        .into_any_element()
}

/// Where a build here comes from: its source, else one guessed from its name (a build of the
/// system's), else Valve, Wine or Proton.
pub(crate) fn build_source(b: &Build) -> &str {
    if let Some(from) = &b.from {
        return from;
    }
    let n = b.name.to_lowercase();
    let guessed = [
        ("ge-proton", "ge-proton"),
        ("proton-ge", "ge-proton"),
        ("umu-proton", "umu-proton"),
        ("dwproton", "dw-proton"),
        ("dw-proton", "dw-proton"),
        ("cachyos", "proton-cachyos"),
        ("proton-em", "proton-em"),
        ("twintail", "proton-twintail"),
        ("rtsp", "proton-rtsp"),
    ]
    .into_iter()
    .find(|(part, _)| n.contains(part))
    .map(|(_, src)| src);
    let sarek = n.contains("sarek").then(|| {
        if n.contains("async") {
            "proton-sarek-async"
        } else {
            "proton-sarek"
        }
    });
    let kind = match (b.source.as_str(), b.kind.as_str()) {
        ("valve", _) => "valve",
        (_, "wine") => "wine",
        _ => "proton",
    };
    guessed.or(sarek).unwrap_or(kind)
}

/// One build on a card: its mark, its label, then its control.
fn marked_row(mark: AnyElement, label: Label, control: impl IntoElement) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(48.))
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(mark)
        .child(label)
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(control),
        )
}

/// Rows one under another, as they come into a card.
fn column(rows: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().children(rows).into_any_element()
}

/// A marked row while it's on its way: its mark, its name, a line under it, its button.
fn row_shape(fold: bool, control: f32) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(61.))
        .px_3()
        .border_t_1()
        .border_color(theme::edge())
        .when(fold, |d| {
            d.child(fade::bone().size(px(14.)).flex_none().rounded_sm())
        })
        .child(fade::bone().size(px(32.)).flex_none())
        .child(div().flex_1().child(fade::lines(&[0.3, 0.55])))
        .child(fade::bone().w(px(control)).h(px(24.)).flex_none())
        .into_any_element()
}

/// The builds here while they're read.
fn builds_shape() -> AnyElement {
    column((0..2).map(|_| row_shape(false, 24.)).collect())
}

/// The sources' rows while the engine lists them (there are nine).
fn sources_shape() -> AnyElement {
    column((0..9).map(|_| row_shape(true, 90.)).collect())
}

/// A source's releases while they're asked for.
fn releases_shape() -> AnyElement {
    column(
        (0..3)
            .map(|_| {
                inner(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(fade::lines(&[0.35, 0.25])))
                        .child(fade::bone().w(px(56.)).h(px(24.)).flex_none()),
                )
                .h(px(61.))
                .into_any_element()
            })
            .collect(),
    )
}

/// What removing a build did, in a line.
fn removed_note(done: &Removed) -> String {
    let mut parts = vec![tf(
        "proton-builds-removed-one",
        &[("name", done.name.as_str().into())],
    )];
    if !done.moved.is_empty() {
        let games = done.moved.join(", ");
        parts.push(match &done.to {
            Some(to) => tf(
                "proton-builds-moved",
                &[
                    ("count", done.moved.len().into()),
                    ("games", games.into()),
                    ("to", to.as_str().into()),
                ],
            ),
            None => tf(
                "proton-builds-moved-default",
                &[("count", done.moved.len().into()), ("games", games.into())],
            ),
        });
    }
    parts.join(" ")
}

/// What a source's builds are for.
fn about(source: &str) -> String {
    tf(&format!("proton-builds-about-{source}"), &[])
}

/// A row under a folded-out source, in line with its name.
fn inner(child: impl IntoElement) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .pl(px(82.))
        .pr_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(child)
}

/// A line of text under a folded-out source.
fn inner_note(text: impl Into<SharedString>, color: gpui_kit::Rgba) -> AnyElement {
    inner(div().text_sm().text_color(color).child(text.into())).into_any_element()
}

/// The default isn't on this PC: what games run with instead (none here: umu fetches its own).
fn gone_note(gone: &str, now: Option<&str>) -> String {
    let instead = match now {
        Some(now) => tf("proton-builds-gone-now", &[("name", now.into())]),
        None => t("proton-builds-gone-umu").into(),
    };
    let gone = tf("proton-builds-gone", &[("name", gone.into())]);
    format!("{gone} {instead}")
}

/// What an update did, in a line.
fn updated_note(done: &Updated) -> String {
    let mut parts = vec![tf(
        "proton-builds-updated",
        &[("name", done.name.as_str().into())],
    )];
    if !done.removed.is_empty() {
        parts.push(tf(
            "proton-builds-removed",
            &[("names", done.removed.join(", ").into())],
        ));
    }
    if done.default_moved {
        parts.push(t("proton-builds-default-moved").into());
    }
    for k in &done.kept {
        parts.push(tf(
            &format!("proton-builds-kept-{}", k.why),
            &[
                ("name", k.name.as_str().into()),
                ("count", k.games.len().into()),
                ("games", k.games.join(", ").into()),
            ],
        ));
    }
    parts.join(" ")
}

/// Where a build comes from, as people say it.
fn place(source: &str) -> String {
    match source {
        "ludrift" => "Ludrift".into(),
        "steam" => t("prefs-panel-source-steam").into(),
        "steam-system" => t("prefs-panel-source-steam-system").into(),
        "valve" => "Valve".into(),
        "system" => t("prefs-panel-source-system").into(),
        other => other.into(),
    }
}

impl Render for ProtonBuilds {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.extend(error_note(self.error.as_ref()));
        if let Some(n) = &self.note {
            rows.push(help::note(n.clone(), theme::accent()));
        }
        rows.push(self.default_row(cx));
        rows.extend(self.gone_row());
        rows.extend(self.missing_row(cx));
        // newer builds of the sources this PC has builds from
        for u in self.updates.clone() {
            if self.coming(&u.newest.name, cx) {
                rows.push(help::plain(self.progress(&u.newest.name, cx)));
                continue;
            }
            rows.push(self.update_row(u, cx));
        }
        // the builds here
        rows.push(self.total_row());
        let sources: Vec<(String, String)> = self
            .sources
            .iter()
            .flatten()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        let mut builds = self.builds.clone();
        builds.sort_by_cached_key(|b| {
            let newest_first = std::cmp::Reverse(natural(&b.name));
            (rank(build_source(b), &sources), newest_first)
        });
        let mut here: Vec<AnyElement> = Vec::new();
        for b in &builds {
            here.push(self.build_row(b, cx));
            here.extend(self.asked_under(Place::Here, &[b.folder().as_str(), b.name.as_str()], cx));
        }
        let here = self.listed.then(|| column(here));
        rows.push(fade::swap("builds-here", here, builds_shape).into_any_element());
        // worth a line from a hundred megabytes on
        if self.shared > 100_000_000 {
            rows.push(help::row(
                Label::new("shared-files", t("prefs-panel-shared"))
                    .help(t("prefs-panel-shared-what")),
                div().text_xs().text_color(theme::text_dim()).child(tf(
                    "prefs-panel-shared-saved",
                    &[("size", data::size(self.shared).into())],
                )),
            ));
        }
        help::rows().children(rows)
    }
}

/// Settings → Proton and Wine → Get a build: the sources' fold-outs, drawn from [`ProtonBuilds`].
pub struct ProtonSources {
    builds: Entity<ProtonBuilds>,
}

impl ProtonSources {
    pub fn new(builds: Entity<ProtonBuilds>, cx: &mut Context<Self>) -> ProtonSources {
        cx.observe(&builds, |_, _, cx| cx.notify()).detach();
        ProtonSources { builds }
    }
}

impl Render for ProtonSources {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.builds.update(cx, |b, cx| b.sources_part(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::HeadlessAppContext;
    use ludrift_core::{Module, ModuleInfo, Registrar, Safety, action};
    use std::sync::Mutex;
    use std::time::Duration;

    #[test]
    fn an_update_says_why_a_build_stays() {
        for why in ["games", "default", "running", "preparing", "new", "unsure"] {
            let done = serde_json::from_value(json!({
                "name": "GE-Proton11-19",
                "removed": ["GE-Proton11-16"],
                "kept": [{ "name": "GE-Proton11-18", "why": why, "games": ["Hades"] }],
                "default_moved": false,
            }));
            let note = updated_note(&done.unwrap());
            let said = "GE-Proton11-19 is here. Removed GE-Proton11-16. Kept GE-Proton11-18: ";
            assert!(note.starts_with(said), "{note}");
        }
    }

    /// The engine's part: the builds here, which of them the default is, what a game runs with, and
    /// what was removed.
    #[derive(Clone, Default)]
    struct Pc(Arc<Mutex<State>>);

    #[derive(Default)]
    struct State {
        here: Vec<&'static str>,
        default: &'static str,
        in_use: Option<&'static str>,
        asked: usize,
        removed: Vec<String>,
    }

    impl Module for Pc {
        fn info(&self) -> ModuleInfo {
            ModuleInfo {
                id: "pc",
                name: "",
                summary: "",
            }
        }

        fn register(&self, r: &mut Registrar) {
            let pc = self.0.clone();
            r.action(action(
                "runtimes.list",
                "",
                Safety::Reads,
                move |_, _: Value| {
                    let build = |name: &&str| {
                        json!({ "id": name, "name": name, "source": "ludrift", "kind": "proton",
                        "path": format!("/runtimes/{name}"), "removable": true })
                    };
                    Ok(json!(
                        pc.lock()
                            .unwrap()
                            .here
                            .iter()
                            .map(build)
                            .collect::<Vec<_>>()
                    ))
                },
            ));
            let pc = self.0.clone();
            r.action(action(
                "runtimes.replacements",
                "",
                Safety::Reads,
                move |_, i: Value| {
                    let mut pc = pc.lock().unwrap();
                    pc.asked += 1;
                    Ok(
                        json!({ "name": i["name"], "games": [], "newer": null, "newest": null,
                    "default": false, "followed": i["name"] == pc.default, "then": "GE-Proton11-17",
                    "in_use": pc.in_use }),
                    )
                },
            ));
            let pc = self.0.clone();
            r.action(action(
                "runtimes.remove",
                "",
                Safety::Reads,
                move |_, i: Value| {
                    let mut pc = pc.lock().unwrap();
                    let name = i["name"].as_str().unwrap().to_string();
                    pc.here.retain(|b| *b != name);
                    pc.removed.push(name.clone());
                    Ok(json!({ "name": name, "moved": [], "to": null }))
                },
            ));
        }
    }

    struct Menu;
    impl EventEmitter<DismissEvent> for Menu {}

    fn page() -> (HeadlessAppContext, Entity<ProtonBuilds>, Pc) {
        let pc = Pc::default();
        pc.0.lock().unwrap().here = vec!["GE-Proton11-18", "GE-Proton11-17"];
        let engine = Engine::builder().boxed(Box::new(pc.clone())).build();
        let engine = Arc::new(engine.unwrap());
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx =
            HeadlessAppContext::with_platform(text, Arc::new(crate::assets::Assets), || Ok(None));
        let view = cx.update(|cx| {
            let jobs = cx.new(|_| Jobs::default());
            cx.new(|cx| ProtonBuilds::new(engine, jobs, cx))
        });
        settle(&mut cx);
        (cx, view, pc)
    }

    /// Lets the answers come: some actions have a thread of their own.
    fn settle(cx: &mut HeadlessAppContext) {
        for _ in 0..10 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.run_until_parked();
    }

    #[test]
    fn the_rows_stay_as_they_are_while_a_menu_is_open() {
        let (mut cx, view, pc) = page();
        let menu = cx.update(|cx| cx.new(|_| Menu));
        let comes = |name: &'static str, cx: &mut HeadlessAppContext| {
            pc.0.lock().unwrap().here.push(name);
            view.update(cx, |b, cx| b.load(cx));
            settle(cx);
            view.update(cx, |b, _| b.builds.len())
        };
        view.update(&mut cx, |b, cx| b.hold(&menu, cx));
        assert_eq!(comes("GE-Proton11-19", &mut cx), 2);
        menu.update(&mut cx, |_, cx| cx.emit(DismissEvent));
        settle(&mut cx);
        assert_eq!(view.update(&mut cx, |b, _| b.builds.len()), 3);
        assert_eq!(comes("GE-Proton11-20", &mut cx), 4);
        // one that went without a word lets go too, and so does what the user does next
        view.update(&mut cx, |b, cx| b.hold(&menu, cx));
        assert_eq!(comes("GE-Proton11-21", &mut cx), 4);
        drop(menu);
        // (what was dropped is let go after the next change)
        view.update(&mut cx, |_, cx| cx.notify());
        settle(&mut cx);
        assert_eq!(view.update(&mut cx, |b, _| b.builds.len()), 5);
        let menu = cx.update(|cx| cx.new(|_| Menu));
        view.update(&mut cx, |b, cx| b.hold(&menu, cx));
        assert_eq!(comes("GE-Proton11-22", &mut cx), 5);
        view.update(&mut cx, |b, cx| {
            b.toggle("ge-proton".into(), cx);
            assert_eq!(b.builds.len(), 6);
        });
    }

    #[test]
    fn a_removal_is_one_at_a_time_and_the_defaults_is_asked_first() {
        let (mut cx, view, pc) = page();
        let ask = |name: &str, b: &mut ProtonBuilds, cx: &mut Context<ProtonBuilds>| {
            b.ask_remove(name.into(), Place::Here, cx)
        };
        pc.0.lock().unwrap().default = "GE-Proton11-18";
        // pressed twice
        view.update(&mut cx, |b, cx| {
            ask("GE-Proton11-18", b, cx);
            ask("GE-Proton11-18", b, cx);
            assert!(b.working());
        });
        settle(&mut cx);
        assert_eq!(pc.0.lock().unwrap().asked, 1);
        view.update(&mut cx, |b, cx| {
            assert!(b.asking.is_some() && !b.working());
            b.remove("GE-Proton11-18".into(), None, cx);
            b.remove("GE-Proton11-18".into(), None, cx);
            // one that's fetched meanwhile isn't over when the removal is
            b.busy = Some("GE-Proton11-19".into());
        });
        settle(&mut cx);
        assert_eq!(pc.0.lock().unwrap().removed, ["GE-Proton11-18"]);
        view.update(&mut cx, |b, cx| {
            assert!(b.asking.is_none() && !b.removing && b.note.is_some());
            assert_eq!(b.busy.take().as_deref(), Some("GE-Proton11-19"));
            // a game runs with it: nothing is asked
            pc.0.lock().unwrap().in_use = Some("GE-Proton11-17 is in use by Hades.");
            ask("GE-Proton11-17", b, cx);
        });
        settle(&mut cx);
        view.update(&mut cx, |b, cx| {
            // said where it was clicked, until the next click
            let said = b.asking.as_ref().and_then(|a| a.r.in_use.as_deref());
            assert_eq!(said, Some("GE-Proton11-17 is in use by Hades."));
            assert!(!b.working());
            b.toggle("ge-proton".into(), cx);
            assert!(b.asking.is_some());
            b.begin(cx);
            assert!(b.asking.is_none());
        });
        assert_eq!(pc.0.lock().unwrap().removed.len(), 1);
    }

    #[test]
    fn a_default_that_isnt_here_says_what_games_use() {
        assert_eq!(
            gone_note("proton-cachyos-slr", Some("GE-Proton11-18")),
            "proton-cachyos-slr isn't on this PC. Games use GE-Proton11-18 instead."
        );
        assert_eq!(
            gone_note("GE-Proton11-18", None),
            "GE-Proton11-18 isn't on this PC. Games use UMU-Proton instead."
        );
    }

    #[test]
    fn every_source_says_what_its_builds_are_for() {
        let mut engine = Engine::builder();
        for m in ludrift_modules::modules() {
            if m.info().id == "runtimes" {
                engine = engine.boxed(m);
            }
        }
        let engine = engine.build().unwrap();
        let sources = engine
            .call(
                ludrift_core::Caller::Window,
                "runtimes.sources",
                Value::Null,
            )
            .unwrap();
        let mut protons = 0;
        for s in sources.as_array().unwrap() {
            let id = s["id"].as_str().unwrap();
            if s["kind"] == "proton" {
                protons += 1;
                // a message that isn't there shows its own name
                assert!(!about(id).starts_with("proton-builds-"), "{id}");
            }
        }
        assert!(protons >= 9, "{protons}");
    }
}
