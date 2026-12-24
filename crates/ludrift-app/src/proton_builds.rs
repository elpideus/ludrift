//! Settings → Proton and Wine: the Proton builds Windows games run with. One card holds the default
//! build, newer builds of the sources this PC has builds from (Update brings one, and removes the
//! older builds no game names) and the builds here; a second ([`ProtonSources`]) folds out each
//! source (GE-Proton, UMU-Proton, DW-Proton…) to its releases, each with a Get button. The engine's
//! `runtimes` actions do the work; progress comes from the jobs model.

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::proton_picker::{Offer, Picked, ProtonPicker};
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, IntoElement, ObjectFit, ParentElement,
    Render, SharedString, Window, div, prelude::*, px, rgb,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Build {
    pub name: String,
    pub kind: String,
    pub source: String,
    version: Option<String>,
    removable: bool,
    /// The source a build of Ludrift's came from.
    #[serde(default)]
    pub from: Option<String>,
    path: PathBuf,
}

impl Build {
    /// A build known only by its name.
    pub fn named(name: &str) -> Build {
        Build {
            name: name.into(),
            kind: "proton".into(),
            source: String::new(),
            version: None,
            removable: false,
            from: None,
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
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Release {
    pub name: String,
    installed: bool,
    size_bytes: u64,
    #[serde(default)]
    published: String,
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
}

#[derive(Clone, Debug, Deserialize)]
struct Kept {
    name: String,
    games: Vec<String>,
}

/// What could take a build's place for the games that name it (`runtimes replacements`).
#[derive(Clone, Debug, Deserialize)]
struct Replacements {
    name: String,
    games: Vec<String>,
    newer: Option<String>,
    newest: Option<Release>,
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

/// A build games name, about to go: where they go is asked under the row clicked.
struct Asking {
    /// The build, as `runtimes remove` takes it (its folder's name).
    key: String,
    place: Place,
    r: Replacements,
    /// The source's newest, being fetched to take its place.
    fetching: Option<String>,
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
    /// The default build chosen (None: the newest GE-Proton).
    chosen: Option<String>,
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
    /// A build games name, about to be removed.
    asking: Option<Asking>,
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
        let picker = cx.new(|cx| ProtonPicker::new(engine.clone(), true, cx));
        cx.subscribe(&picker, |this, _, Picked(name), cx| {
            this.set_default(Some(name.clone()), cx)
        })
        .detach();
        let s = ProtonBuilds {
            picker,
            engine,
            jobs,
            builds: Vec::new(),
            listed: false,
            chosen: None,
            sources: None,
            open: BTreeSet::new(),
            releases: BTreeMap::new(),
            updates: Vec::new(),
            used: BTreeMap::new(),
            busy: None,
            asking: None,
            logos: BTreeMap::new(),
            shared: 0,
            note: None,
            error: None,
        };
        s.load(cx);
        data::call(
            &s.engine,
            "runtimes.sources",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Source>, String>, _| {
                this.sources = Some(r.unwrap_or_default());
            },
        );
        // fetched the first time: the marks stand in meanwhile
        data::call(
            &s.engine,
            "runtimes.logos",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<BTreeMap<String, PathBuf>, String>, _| {
                this.logos = r.unwrap_or_default();
            },
        );
        s
    }

    /// Where builds come from, drawn, in the place `place` names.
    fn logo(&self, place: String, source: &str) -> AnyElement {
        picture(SharedString::from(place), &self.logos, source, 32.)
    }

    /// The words the settings' search finds this by.
    pub fn words(&self) -> Vec<String> {
        let mut w: Vec<String> = self.builds.iter().map(|b| b.name.clone()).collect();
        w.extend(["proton-builds-default", "prefs-panel-shared"].map(|id| t(id).to_string()));
        w
    }

    /// The words "Get a build" is found by: the sources and what they're for.
    pub fn source_words(&self) -> Vec<String> {
        self.sources
            .iter()
            .flatten()
            .flat_map(|s| [s.name.clone(), about(&s.id)])
            .collect()
    }

    /// What's here, the default, what games use, the updates (the network, kept for an hour).
    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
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
        data::call(
            &self.engine,
            "runtimes.default",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, _| {
                if let Ok(v) = r {
                    this.chosen = v["chosen"].as_str().map(str::to_string);
                }
            },
        );
        data::call(
            &self.engine,
            "settings.builds",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<BTreeMap<String, Vec<String>>, String>, _| {
                this.used = r.unwrap_or_default();
            },
        );
        data::call(
            &self.engine,
            "runtimes.updates",
            Value::Null,
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Update>, String>, _| {
                this.updates = r.unwrap_or_default();
            },
        );
        data::call(
            &self.engine,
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
        data::call(
            &self.engine,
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
        if !self.open.remove(&source) {
            self.open.insert(source.clone());
            if !matches!(self.releases.get(&source), Some(Listed::Got(_))) {
                self.releases.remove(&source);
                self.load_releases(source, cx);
            }
        }
        cx.notify();
    }

    fn set_default(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.set-default",
            json!({ "name": name.unwrap_or_default() }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.error = r.err();
                this.load(cx);
            },
        );
    }

    /// Fetches one release of a source.
    fn get(&mut self, source: String, name: String, cx: &mut Context<Self>) {
        self.busy = Some(name.clone());
        self.note = None;
        self.error = None;
        data::call(
            &self.engine,
            "runtimes.install",
            json!({ "source": source, "name": name }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.busy = None;
                this.error = r.err();
                this.load(cx);
                this.reload_releases(cx);
            },
        );
        cx.notify();
    }

    /// Brings a source's newest build; the older ones no game names go.
    fn update(&mut self, u: &Update, cx: &mut Context<Self>) {
        self.busy = Some(u.newest.name.clone());
        self.note = None;
        self.error = None;
        data::call(
            &self.engine,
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

    /// Removes a build; when games name it, asks first where they go.
    fn ask_remove(&mut self, key: String, place: Place, cx: &mut Context<Self>) {
        self.note = None;
        self.error = None;
        self.asking = None;
        let asked = key.clone();
        data::call(
            &self.engine,
            "runtimes.replacements",
            json!({ "name": key }),
            cx,
            move |this: &mut ProtonBuilds, r: Result<Replacements, String>, cx| match r {
                Ok(r) if r.games.is_empty() => this.remove(asked, None, cx),
                Ok(r) => {
                    this.asking = Some(Asking {
                        key: asked,
                        place,
                        r,
                        fetching: None,
                    })
                }
                Err(e) => this.error = Some(e),
            },
        );
        cx.notify();
    }

    /// Removes a build. `games_to`: the build its games get first (a release not here is fetched;
    /// empty: the default build).
    fn remove(&mut self, key: String, games_to: Option<String>, cx: &mut Context<Self>) {
        self.note = None;
        self.error = None;
        // the newest, fetched first: its bar shows where the question was
        let fetching = self.asking.as_ref().and_then(|a| {
            let n = a.r.newest.as_ref().filter(|n| !n.installed)?;
            (games_to.as_deref() == Some(n.name.as_str())).then(|| n.name.clone())
        });
        match (&mut self.asking, fetching) {
            (Some(a), Some(name)) => {
                a.fetching = Some(name.clone());
                self.busy = Some(name);
            }
            _ => self.asking = None,
        }
        data::call(
            &self.engine,
            "runtimes.remove",
            json!({ "name": key, "games_to": games_to }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Removed, String>, cx| {
                this.busy = None;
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

    /// Where the games of a build about to go are asked to go: the closest newer build here, the
    /// source's newest (fetched when it isn't here), or the default build.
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
        let button = |id: String, label: String, to: Option<String>, cx: &mut Context<Self>| {
            let key = a.key.clone();
            controls::button(ElementId::from(SharedString::from(id)))
                .outline()
                .small()
                .label(label)
                .on_click(
                    cx.listener(move |this, _, _, cx| this.remove(key.clone(), to.clone(), cx)),
                )
        };
        let mut choices: Vec<AnyElement> = Vec::new();
        // the newest may be the closer newer build itself
        let folder_of = |name: &str| {
            self.builds
                .iter()
                .find(|b| b.name == name)
                .map(|b| b.folder())
        };
        let newest = a.r.newest.as_ref().filter(|n| {
            a.r.newer.is_none()
                || n.folder.is_none()
                || n.folder != a.r.newer.as_deref().and_then(folder_of)
        });
        if let Some(newer) = &a.r.newer {
            let label = match (&a.r.newest, newest) {
                (Some(_), None) => tf(
                    "proton-builds-give-newest",
                    &[("name", newer.as_str().into())],
                ),
                _ => newer.clone(),
            };
            choices.push(
                button("give-newer".into(), label, Some(newer.clone()), cx).into_any_element(),
            );
        }
        if let Some(n) = newest {
            let label = if n.installed {
                tf(
                    "proton-builds-give-newest",
                    &[("name", n.name.as_str().into())],
                )
            } else {
                tf(
                    "proton-builds-give-newest-get",
                    &[
                        ("name", n.name.as_str().into()),
                        ("size", data::size(n.size_bytes).into()),
                    ],
                )
            };
            choices.push(
                button("give-newest".into(), label, Some(n.name.clone()), cx).into_any_element(),
            );
        }
        choices.push(
            button(
                "give-default".into(),
                t("proton-builds-give-default").to_string(),
                Some(String::new()),
                cx,
            )
            .into_any_element(),
        );
        choices.push(
            controls::button("give-cancel")
                .ghost()
                .small()
                .label(t("proton-builds-cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.asking = None;
                    cx.notify();
                }))
                .into_any_element(),
        );
        indent(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(tf(
                    "proton-builds-remove-ask",
                    &[
                        ("count", a.r.games.len().into()),
                        ("games", a.r.games.join(", ").into()),
                        ("name", a.r.name.as_str().into()),
                    ],
                )))
                .child(div().flex().flex_wrap().gap_2().children(choices)),
        )
        .into_any_element()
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
        let fraction = self.jobs.read(cx).get(name).map_or(0.0, |j| j.fraction());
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

    /// The default build, picked from the Proton builds here.
    fn default_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut offers = vec![Offer {
            value: String::new(),
            label: t("proton-builds-newest-ge").to_string(),
        }];
        offers.extend(
            self.builds
                .iter()
                .filter(|b| b.kind == "proton")
                .map(|b| Offer {
                    value: b.name.clone(),
                    label: b.name.clone(),
                }),
        );
        let current = self.chosen.clone().unwrap_or_default();
        self.picker.update(cx, |p, cx| p.offer(offers, current, cx));
        help::row(
            Label::new("proton-default", t("proton-builds-default"))
                .help(t("proton-builds-default-help")),
            self.picker.clone(),
        )
    }

    /// Each Proton source on a row that folds out to its releases: Get, or Here.
    pub fn sources_part(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        for src in self.sources.iter().flatten().filter(|s| s.kind == "proton") {
            let open = self.open.contains(&src.id);
            let here = self
                .builds
                .iter()
                .filter(|b| b.from.as_deref() == Some(src.id.as_str()))
                .count();
            let id = src.id.clone();
            rows.push(
                div()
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
                    .hover(|s| s.bg(theme::hover()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(id.clone(), cx)))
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
                                (here > 0).then(|| {
                                    tf("proton-builds-here-count", &[("count", here.into())])
                                }),
                                false,
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(tf(
                                "proton-builds-from",
                                &[("site", src.site.as_str().into())],
                            )),
                    )
                    .into_any_element(),
            );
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
        }
        let rows = self
            .sources
            .is_some()
            .then(|| help::rows().children(rows).into_any_element());
        fade::swap("sources", rows, sources_shape).into_any_element()
    }

    /// One release of a folded-out source: its name, date and size, then Get or Here.
    fn release_row(
        &self,
        source: &str,
        r: &Release,
        newest: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.busy.as_deref() == Some(r.name.as_str()) {
            return inner(self.progress(&r.name, cx)).into_any_element();
        }
        let build = r
            .folder
            .as_ref()
            .and_then(|f| self.builds.iter().find(|b| &b.folder() == f));
        let games = build
            .and_then(|b| {
                self.used
                    .get(&b.name)
                    .or_else(|| self.used.get(&b.folder()))
            })
            .cloned()
            .unwrap_or_default();
        let mut detail = vec![r.published.clone(), data::size(r.size_bytes)];
        if !games.is_empty() {
            detail.push(tf(
                "proton-builds-used-by",
                &[
                    ("count", games.len().into()),
                    ("games", games.join(", ").into()),
                ],
            ));
        }
        let detail = detail
            .into_iter()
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
                    .icon(Icon::new(gpui_kit::assets::IconName::Trash))
                    .tooltip(t("prefs-panel-remove"))
                    .off(self.busy.is_some())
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
            .off(self.busy.is_some())
            .on_click(cx.listener(move |this, _, _, cx| this.get(source.clone(), name.clone(), cx)))
            .into_any_element()
        };
        inner(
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
        .into_any_element()
    }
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
fn marked_row(mark: AnyElement, label: Label, control: impl IntoElement) -> AnyElement {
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
        .into_any_element()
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

/// The sources' rows while the engine lists them (there are eight).
fn sources_shape() -> AnyElement {
    help::rows()
        .children((0..9).map(|_| row_shape(true, 90.)))
        .into_any_element()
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
    inner(div().text_xs().text_color(color).child(text.into())).into_any_element()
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
    for k in &done.kept {
        parts.push(tf(
            "proton-builds-kept",
            &[
                ("name", k.name.as_str().into()),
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
        // newer builds of the sources this PC has builds from
        for u in self.updates.clone() {
            if self.busy.as_deref() == Some(u.newest.name.as_str()) {
                rows.push(help::plain(self.progress(&u.newest.name, cx)));
                continue;
            }
            let detail = tf(
                "proton-builds-update-detail",
                &[
                    ("source", u.source_name.as_str().into()),
                    ("old", u.replaces.join(", ").into()),
                    ("size", data::size(u.newest.size_bytes).into()),
                ],
            );
            let tip = tf(
                "proton-builds-update-tip",
                &[
                    ("name", u.newest.name.as_str().into()),
                    ("source", u.source_name.as_str().into()),
                ],
            );
            rows.push(marked_row(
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
                .off(self.busy.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.update(&u, cx))),
            ));
        }
        // the builds here
        let names: BTreeMap<&str, &str> = self
            .sources
            .iter()
            .flatten()
            .map(|s| (s.id.as_str(), s.name.as_str()))
            .collect();
        let mut here: Vec<AnyElement> = Vec::new();
        for b in self.builds.clone() {
            let mut detail = vec![
                b.from
                    .as_deref()
                    .and_then(|f| names.get(f).map(|n| n.to_string()))
                    .unwrap_or_else(|| place(&b.source)),
                match b.kind.as_str() {
                    "proton" => "Proton".to_string(),
                    "wine" => "Wine".to_string(),
                    other => other.to_string(),
                },
            ];
            if let Some(v) = b.version.as_ref().filter(|v| **v != b.name) {
                detail.push(v.clone());
            }
            let games = self
                .used
                .get(&b.name)
                .or_else(|| self.used.get(&b.folder()))
                .cloned()
                .unwrap_or_default();
            if !games.is_empty() {
                detail.push(tf(
                    "proton-builds-used-by",
                    &[
                        ("count", games.len().into()),
                        ("games", games.join(", ").into()),
                    ],
                ));
            }
            let remove = b.removable.then(|| {
                let folder = b.folder();
                controls::button(ElementId::from(SharedString::from(format!(
                    "rm-{}",
                    b.name
                ))))
                .ghost()
                .small()
                .icon(Icon::new(gpui_kit::assets::IconName::Trash))
                .tooltip(t("prefs-panel-remove"))
                .off(self.busy.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask_remove(folder.clone(), Place::Here, cx)
                }))
            });
            here.push(marked_row(
                self.logo(format!("logo-runtime-{}", b.name), build_source(&b)),
                Label::new(format!("runtime-{}", b.name), b.name.clone())
                    .detail(detail.join(" · ")),
                div().children(remove),
            ));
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
