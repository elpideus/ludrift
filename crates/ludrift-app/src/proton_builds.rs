//! Settings → Compatibility: the Proton builds Windows games run with. The default one, newer
//! builds of the sources this PC has builds from (Update brings one, and removes the older builds
//! no game names), the builds here, and more to get from each source (GE-Proton, UMU-Proton,
//! DW-Proton…). The engine's `runtimes` actions do the work; progress comes from the jobs model.

use crate::data;
use crate::downloads::error_note;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, IntoElement, ParentElement, Render,
    SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Releases of a source shown under "Get a build".
const SHOWN: usize = 4;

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

pub struct ProtonBuilds {
    engine: Arc<Engine>,
    jobs: Entity<Jobs>,
    builds: Vec<Build>,
    /// The default build chosen (None: the newest GE-Proton), and the one that is now.
    chosen: Option<String>,
    default_now: Option<String>,
    sources: Vec<Source>,
    /// The source whose releases "Get a build" shows.
    source: String,
    releases: Vec<Release>,
    releases_error: Option<String>,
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
            source: "ge-proton".into(),
            releases: Vec::new(),
            releases_error: None,
            updates: Vec::new(),
            used: BTreeMap::new(),
            busy: None,
            shared: 0,
            note: None,
            error: None,
        };
        s.load(cx);
        s.load_releases(cx);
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
        w.extend(self.sources.iter().map(|s| s.name.clone()));
        w.extend(
            [
                "proton-builds-default",
                "proton-builds-get-title",
                "prefs-panel-shared",
            ]
            .map(|id| t(id).to_string()),
        );
        w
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

    fn load_releases(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.available",
            json!({ "source": self.source }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Vec<Release>, String>, _| match r {
                Ok(list) => {
                    this.releases = list;
                    this.releases_error = None;
                }
                Err(e) => {
                    this.releases = Vec::new();
                    this.releases_error = Some(e);
                }
            },
        );
    }

    fn pick_source(&mut self, id: String, cx: &mut Context<Self>) {
        self.source = id;
        self.releases = Vec::new();
        self.releases_error = None;
        self.load_releases(cx);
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

    /// Fetches one release of the source shown.
    fn get(&mut self, name: String, cx: &mut Context<Self>) {
        self.busy = Some(name.clone());
        self.note = None;
        self.error = None;
        data::call(
            &self.engine,
            "runtimes.install",
            json!({ "source": self.source, "name": name }),
            cx,
            |this: &mut ProtonBuilds, r: Result<Value, String>, cx| {
                this.busy = None;
                this.error = r.err();
                this.load(cx);
                this.load_releases(cx);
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
                this.load_releases(cx);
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
                this.load_releases(cx);
            },
        );
    }

    /// A release on its way: its name, how far, a bar.
    fn progress(&self, name: &str, cx: &App) -> AnyElement {
        let fraction = self.jobs.read(cx).get(name).map_or(0.0, |j| j.fraction());
        help::plain(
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

    /// The source picker, its site and what its builds are for; then its recent releases.
    fn get_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let offered: Vec<Source> = self
            .sources
            .iter()
            .filter(|s| s.kind == "proton")
            .cloned()
            .collect();
        let shown = offered.iter().find(|s| s.id == self.source).cloned();
        let entity = cx.entity().downgrade();
        let current = self.source.clone();
        let menu_sources = offered.clone();
        let picker = Button::new("proton-source")
            .outline()
            .small()
            .label(
                shown
                    .as_ref()
                    .map_or_else(|| self.source.clone(), |s| s.name.clone()),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for s in &menu_sources {
                    let entity = entity.clone();
                    let id = s.id.clone();
                    menu = menu.item(
                        PopupMenuItem::new(s.name.clone())
                            .checked(s.id == current)
                            .on_click(move |_, _, cx| {
                                entity
                                    .update(cx, |p, cx| p.pick_source(id.clone(), cx))
                                    .ok();
                            }),
                    );
                }
                menu
            });
        let about = tf(&format!("proton-builds-about-{}", self.source), &[]);
        let site = shown
            .as_ref()
            .map(|s| tf("proton-builds-from", &[("site", s.site.as_str().into())]))
            .unwrap_or_default();
        rows.push(help::row(
            Label::new("proton-get", t("proton-builds-get-title")),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_xs().text_color(theme::text_dim()).child(site))
                .child(picker),
        ));
        rows.push(help::note(about, theme::text_dim()));
        if let Some(e) = &self.releases_error {
            rows.push(help::note(e.clone(), theme::danger()));
        }
        for r in self.releases.iter().take(SHOWN) {
            if self.busy.as_deref() == Some(r.name.as_str()) {
                rows.push(self.progress(&r.name, cx));
                continue;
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
                let name = r.name.clone();
                Button::new(ElementId::from(SharedString::from(format!(
                    "get-{}",
                    r.name
                ))))
                .small()
                .icon(IconName::Plus)
                .label(t("proton-builds-get"))
                .disabled(self.busy.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.get(name.clone(), cx)))
                .into_any_element()
            };
            rows.push(help::row(
                Label::new(format!("release-{}", r.name), r.name.clone()).detail(detail),
                control,
            ));
        }
        rows
    }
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
                rows.push(self.progress(&u.newest.name, cx));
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
        rows.extend(self.get_rows(cx));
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
