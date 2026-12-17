//! Settings → Proton and Wine: the Proton builds Windows games run with. One card holds the default
//! build, newer builds of the sources this PC has builds from (Update brings one, and removes the
//! older builds no game names) and the builds here; a second ([`ProtonSources`]) folds out each
//! source (GE-Proton, UMU-Proton, DW-Proton…) to its releases, each with a Get button. The engine's
//! `runtimes` actions do the work; progress comes from the jobs model.

use crate::data;
use crate::downloads::error_note;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, IntoElement, ParentElement, Render,
    SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
struct Build {
    name: String,
    kind: String,
    source: String,
    version: Option<String>,
    removable: bool,
    /// The source a build of Ludrift's came from.
    #[serde(default)]
    from: Option<String>,
    path: PathBuf,
}

impl Build {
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
struct Release {
    name: String,
    installed: bool,
    size_bytes: u64,
    #[serde(default)]
    published: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Update {
    source: String,
    source_name: String,
    newest: Release,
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
    /// The default build chosen (None: the newest GE-Proton), and the one that is now.
    chosen: Option<String>,
    default_now: Option<String>,
    sources: Vec<Source>,
    /// The sources folded out, and the releases of each asked for so far.
    open: BTreeSet<String>,
    releases: BTreeMap<String, Listed>,
    updates: Vec<Update>,
    /// The games that name each build.
    used: BTreeMap<String, Vec<String>>,
    /// A release being fetched (an update's, or one picked).
    busy: Option<String>,
    /// The bytes files shared between Windows games save.
    shared: u64,
    note: Option<String>,
    error: Option<String>,
}

impl ProtonBuilds {
    pub fn new(engine: Arc<Engine>, jobs: Entity<Jobs>, cx: &mut Context<Self>) -> ProtonBuilds {
        cx.observe(&jobs, |_, _, cx| cx.notify()).detach();
        let s = ProtonBuilds {
            engine,
            jobs,
            builds: Vec::new(),
            chosen: None,
            default_now: None,
            sources: Vec::new(),
            open: BTreeSet::new(),
            releases: BTreeMap::new(),
            updates: Vec::new(),
            used: BTreeMap::new(),
            busy: None,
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
                this.sources = r.unwrap_or_default();
            },
        );
        s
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
                    this.default_now = v["runtime"]["name"].as_str().map(str::to_string);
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

    fn remove(&mut self, folder: String, cx: &mut Context<Self>) {
        self.note = None;
        data::call(
            &self.engine,
            "runtimes.remove",
            json!({ "name": folder }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.error = r.err();
                this.load(cx);
                this.reload_releases(cx);
            },
        );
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
        let label = match (&self.chosen, &self.default_now) {
            (Some(name), _) => name.clone(),
            (None, Some(now)) => tf(
                "proton-builds-newest-ge-is",
                &[("name", now.as_str().into())],
            ),
            (None, None) => t("proton-builds-newest-ge").to_string(),
        };
        let entity = cx.entity().downgrade();
        let chosen = self.chosen.clone();
        let protons: Vec<String> = self
            .builds
            .iter()
            .filter(|b| b.kind == "proton")
            .map(|b| b.name.clone())
            .collect();
        let picker = Button::new("proton-default")
            .outline()
            .small()
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                let pick = |name: Option<String>| {
                    let entity = entity.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        entity
                            .update(cx, |p, cx| p.set_default(name.clone(), cx))
                            .ok();
                    }
                };
                menu = menu.item(
                    PopupMenuItem::new(t("proton-builds-newest-ge"))
                        .checked(chosen.is_none())
                        .on_click(pick(None)),
                );
                for name in &protons {
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(chosen.as_deref() == Some(name.as_str()))
                            .on_click(pick(Some(name.clone()))),
                    );
                }
                menu
            });
        help::row(
            Label::new("proton-default", t("proton-builds-default"))
                .help(t("proton-builds-default-help")),
            picker,
        )
    }

    /// Each Proton source on a row that folds out to its releases: Get, or Here.
    pub fn sources_part(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        for src in self.sources.iter().filter(|s| s.kind == "proton") {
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
            match self.releases.get(&src.id) {
                None | Some(Listed::Looking) => {
                    rows.push(inner_note(t("proton-builds-looking"), theme::text_dim()))
                }
                Some(Listed::Failed(e)) => rows.push(inner_note(e.clone(), theme::danger())),
                Some(Listed::Got(list)) if list.is_empty() => {
                    rows.push(inner_note(t("proton-builds-none"), theme::text_dim()))
                }
                Some(Listed::Got(list)) => {
                    for (n, r) in list.iter().enumerate() {
                        rows.push(self.release_row(&src.id, r, n == 0, cx));
                    }
                }
            }
        }
        help::rows().children(rows).into_any_element()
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
        let detail = [r.published.clone(), data::size(r.size_bytes)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let control: AnyElement = if r.installed {
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("proton-builds-here"))
                .into_any_element()
        } else {
            let (source, name) = (source.to_string(), r.name.clone());
            Button::new(ElementId::from(SharedString::from(format!(
                "get-{}",
                r.name
            ))))
            .small()
            .icon(IconName::Plus)
            .label(t("proton-builds-get"))
            .disabled(self.busy.is_some())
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
        .pl(px(38.))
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
            rows.push(help::row(
                Label::new(format!("update-{}", u.source), u.newest.name.clone()).detail(detail),
                Button::new(ElementId::from(SharedString::from(format!(
                    "update-{}",
                    u.source
                ))))
                .primary()
                .small()
                .label(t("proton-builds-update"))
                .tooltip(tip)
                .disabled(self.busy.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.update(&u, cx))),
            ));
        }
        // the builds here
        let names: BTreeMap<&str, &str> = self
            .sources
            .iter()
            .map(|s| (s.id.as_str(), s.name.as_str()))
            .collect();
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
            let games = self.used.get(&b.name).cloned().unwrap_or_default();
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
                Button::new(ElementId::from(SharedString::from(format!(
                    "rm-{}",
                    b.name
                ))))
                .ghost()
                .small()
                .icon(IconName::Delete)
                .tooltip(if games.is_empty() {
                    t("prefs-panel-remove").to_string()
                } else {
                    tf(
                        "proton-builds-remove-used",
                        &[("games", games.join(", ").into())],
                    )
                })
                .disabled(self.busy.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.remove(folder.clone(), cx)))
            });
            rows.push(help::row(
                Label::new(format!("runtime-{}", b.name), b.name.clone())
                    .detail(detail.join(" · ")),
                div().children(remove),
            ));
        }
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
