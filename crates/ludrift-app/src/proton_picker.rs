//! Picking a Proton build: a button that opens a list with a search box, the builds grouped by where
//! they come from (GE-Proton, Valve's, DW-Proton…), each group with its picture. A group with a newer
//! build out says so. At the bottom, a way to Settings → Proton and Wine, where builds are fetched and
//! updated. A game's settings and the default build are both picked with it.

use crate::controls;
use crate::data;
use crate::goto::{self, Goto};
use crate::help;
use crate::i18n::{t, tf};
use crate::proton_builds::{Build, Update, build_source, picture};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, Context, Entity, EventEmitter, FontWeight, IntoElement, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// A build that can be picked: what's saved, and its name ("" is the default build).
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub value: String,
    pub label: String,
}

/// A build was picked.
pub struct Picked(pub String);

pub struct ProtonPicker {
    engine: Arc<Engine>,
    offers: Vec<Offer>,
    current: String,
    /// Shown in Settings, beside the builds themselves: no button that leads there.
    in_settings: bool,
    /// What's known of the builds here, and of where builds come from (id, name).
    builds: Vec<Build>,
    sources: Vec<(String, String)>,
    logos: BTreeMap<String, PathBuf>,
    updates: Vec<Update>,
    /// The build the default is now.
    default_now: Option<String>,
    /// The game's own default, which its store asks for.
    games_default: Option<String>,
    open: bool,
    search: Option<Entity<InputState>>,
    query: String,
    /// The groups folded out or in by hand.
    folds: BTreeMap<String, bool>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Picked> for ProtonPicker {}

/// One group of the list.
#[derive(Debug, PartialEq)]
struct Group {
    source: String,
    offers: Vec<Offer>,
}

/// A name with only its letters and digits: "GE-Proton 9-1" and "GE-Proton9-1" are one build.
fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// A name for sorting, its numbers as numbers: 10-9 comes before 10-26.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut parts = Vec::new();
    let mut chars = name.chars().peekable();
    while chars.peek().is_some() {
        let mut words = String::new();
        while let Some(c) = chars.next_if(|c| !c.is_ascii_digit()) {
            words.extend(c.to_lowercase());
        }
        let mut digits = String::new();
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            digits.push(c);
        }
        parts.push((digits.parse().unwrap_or(0), words));
    }
    parts
}

/// The build here an offer names, if it's here.
fn build_of<'a>(offer: &Offer, builds: &'a [Build]) -> Option<&'a Build> {
    builds
        .iter()
        .find(|b| b.name == offer.value)
        .or_else(|| builds.iter().find(|b| key(&b.name) == key(&offer.label)))
}

/// Where an offered build comes from: its own source, else what its name says.
fn source_of(offer: &Offer, builds: &[Build]) -> String {
    let name = offer.label.to_lowercase();
    if name.starts_with("steam linux runtime") || name.starts_with("legacy steam runtime") {
        return "steam-runtime".into();
    }
    if let Some(b) = build_of(offer, builds) {
        return build_source(b).to_string();
    }
    let guessed = build_source(&Build::named(&offer.label)).to_string();
    // "Proton 9.0-4", "Proton Experimental": Valve's, which Steam fetches
    if guessed == "proton" && name.starts_with("proton ") {
        return "valve".into();
    }
    guessed
}

/// The offers in their groups: the sources in the order Ludrift lists them, then Valve's, the rest,
/// and Steam's runtimes. In each, the newest first (Valve's as they came: Experimental first).
fn grouped(offers: &[Offer], builds: &[Build], sources: &[(String, String)]) -> Vec<Group> {
    let mut groups: BTreeMap<String, Vec<Offer>> = BTreeMap::new();
    for o in offers.iter().filter(|o| !o.value.is_empty()) {
        groups
            .entry(source_of(o, builds))
            .or_default()
            .push(o.clone());
    }
    let place = |source: &str| {
        let last = sources.len();
        match source {
            "valve" => last,
            "proton" => last + 2,
            "wine" => last + 3,
            "steam-runtime" => last + 4,
            s => sources
                .iter()
                .position(|(id, _)| id == s)
                .unwrap_or(last + 1),
        }
    };
    let mut groups: Vec<Group> = groups
        .into_iter()
        .map(|(source, mut offers)| {
            if !matches!(source.as_str(), "valve" | "steam-runtime") {
                offers.sort_by_cached_key(|o| std::cmp::Reverse(natural(&o.label)));
            }
            Group { source, offers }
        })
        .collect();
    groups.sort_by_key(|g| place(&g.source));
    groups
}

/// With this many builds or fewer, every group starts folded out.
const FEW: usize = 8;

impl ProtonPicker {
    pub fn new(engine: Arc<Engine>, in_settings: bool, cx: &mut Context<Self>) -> ProtonPicker {
        let p = ProtonPicker {
            engine,
            offers: Vec::new(),
            current: String::new(),
            in_settings,
            builds: Vec::new(),
            sources: Vec::new(),
            logos: BTreeMap::new(),
            updates: Vec::new(),
            default_now: None,
            games_default: None,
            open: false,
            search: None,
            query: String::new(),
            folds: BTreeMap::new(),
            _subscriptions: Vec::new(),
        };
        p.load_builds(cx);
        #[derive(Deserialize)]
        struct Source {
            id: String,
            name: String,
        }
        data::call(
            &p.engine,
            "runtimes.sources",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Vec<Source>, String>, _| {
                this.sources = r
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| (s.id, s.name))
                    .collect();
            },
        );
        data::call(
            &p.engine,
            "runtimes.logos",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<BTreeMap<String, PathBuf>, String>, _| {
                this.logos = r.unwrap_or_default();
            },
        );
        p
    }

    /// The builds here, and the default one.
    fn load_builds(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.list",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Vec<Build>, String>, _| {
                this.builds = r.unwrap_or_default();
            },
        );
        data::call(
            &self.engine,
            "runtimes.default",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Value, String>, _| {
                this.default_now = r
                    .ok()
                    .and_then(|v| v["runtime"]["name"].as_str().map(str::to_string));
            },
        );
    }

    /// What can be picked now, and what is (its owner says, before drawing it).
    pub fn offer(&mut self, offers: Vec<Offer>, current: String, cx: &mut Context<Self>) {
        if self.offers != offers || self.current != current {
            self.offers = offers;
            self.current = current;
            cx.notify();
        }
    }

    /// The build the game starts with by default, when its store asks for one.
    pub fn default_of_game(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.games_default = name;
        cx.notify();
    }

    /// The build "default" stands for now.
    fn default_name(&self) -> Option<&String> {
        self.games_default.as_ref().or(self.default_now.as_ref())
    }

    /// Opens or closes the list. Opened, it looks at what's here again, and for newer builds (each
    /// site's answer is kept for an hour).
    pub fn show(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        if open {
            self.load_builds(cx);
            data::call(
                &self.engine,
                "runtimes.updates",
                Value::Null,
                cx,
                |this: &mut ProtonPicker, r: Result<Vec<Update>, String>, _| {
                    this.updates = r.unwrap_or_default();
                },
            );
            self.query.clear();
            let search = self.search_box(window, cx);
            search.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(s) = &self.search {
            return s.clone();
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("proton-picker-search")));
        let sub = cx.subscribe(&state, |this, state, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.query = state.read(cx).value().trim().to_string();
                cx.notify();
            }
            // Enter picks the first one found
            InputEvent::PressEnter { .. } if !this.query.is_empty() => {
                let first = this
                    .found()
                    .into_iter()
                    .flat_map(|g| g.offers)
                    .next()
                    .map(|o| o.value);
                if let Some(value) = first {
                    this.pick(value, cx);
                }
            }
            _ => {}
        });
        self._subscriptions.push(sub);
        self.search = Some(state.clone());
        state
    }

    fn pick(&mut self, value: String, cx: &mut Context<Self>) {
        self.open = false;
        if value != self.current {
            cx.emit(Picked(value));
        }
        cx.notify();
    }

    /// A group's name, as people say it.
    fn group_name(&self, source: &str) -> SharedString {
        match source {
            "valve" => t("proton-picker-valve").into(),
            "steam-runtime" => "Steam Linux Runtime".into(),
            "wine" => "Wine".into(),
            "proton" => t("proton-picker-other").into(),
            s => self
                .sources
                .iter()
                .find(|(id, _)| id == s)
                .map_or_else(|| s.to_string(), |(_, name)| name.clone())
                .into(),
        }
    }

    /// The groups the list shows: all, or what the search finds (a build's name, or its group's).
    fn found(&self) -> Vec<Group> {
        let mut groups = grouped(&self.offers, &self.builds, &self.sources);
        if !self.query.is_empty() {
            for g in &mut groups {
                let name = self.group_name(&g.source);
                g.offers
                    .retain(|o| help::matches(&self.query, &format!("{} {name}", o.label)));
            }
            groups.retain(|g| !g.offers.is_empty());
        }
        groups
    }

    fn unfolded(&self, g: &Group) -> bool {
        !self.query.is_empty()
            || self.folds.get(&g.source).copied().unwrap_or_else(|| {
                self.offers.len() <= FEW || g.offers.iter().any(|o| o.value == self.current)
            })
    }

    /// The button's own line: the picked build's picture and name.
    fn face(&self) -> AnyElement {
        let offer = self
            .offers
            .iter()
            .find(|o| o.value == self.current)
            .cloned()
            .unwrap_or_else(|| Offer {
                value: self.current.clone(),
                label: self.current.clone(),
            });
        // the default build: whose it is now
        let shown = if offer.value.is_empty() {
            self.default_name().map(|name| Offer {
                value: name.clone(),
                label: name.clone(),
            })
        } else {
            Some(offer.clone())
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .children(shown.map(|o| {
                let source = source_of(&o, &self.builds);
                picture("face-logo", &self.logos, &source, 16.)
            }))
            .child(controls::line("face-name", offer.label))
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(14.))
                    .text_color(theme::text_dim()),
            )
            .into_any_element()
    }

    /// One build in the list.
    fn build_row(&self, n: usize, o: &Offer, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = o.value == self.current;
        let value = o.value.clone();
        // Valve's Protons Steam doesn't have yet, a build only the settings name
        let away =
            !o.value.is_empty() && !self.builds.is_empty() && build_of(o, &self.builds).is_none();
        let row = div()
            .id(SharedString::from(format!("proton-pick-{n}-{}", o.value)))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(30.))
            .pl(px(if o.value.is_empty() { 8. } else { 36. }))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .when(first, |d| d.bg(theme::hover()))
            .hover(|s| s.bg(theme::hover()))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(value.clone(), cx)));
        let name = controls::line("name", o.label.clone())
            .flex_1()
            .when(on, |d| d.text_color(theme::accent()));
        let row = if o.value.is_empty() {
            let now = self
                .default_name()
                .cloned()
                .map(|n| controls::line("default-now", n));
            row.child(name.flex_none()).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .children(now),
            )
        } else {
            row.child(name)
        };
        let row = row.when(on, |d| {
            d.child(
                Icon::new(IconName::Check)
                    .size(px(14.))
                    .text_color(theme::accent()),
            )
        });
        if away {
            return help::hover(
                row.child(
                    Icon::new(Lucide::Download)
                        .size(px(13.))
                        .text_color(theme::text_dim()),
                ),
                t("proton-picker-away"),
            )
            .into_any_element();
        }
        row.into_any_element()
    }

    /// A group's line: folds it out or in; a newer build of it leads to Settings.
    fn group_row(&self, g: &Group, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let source = g.source.clone();
        let update = self.updates.iter().find(|u| u.source == g.source);
        div()
            .id(SharedString::from(format!("proton-group-{source}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(34.))
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.folds.insert(source.clone(), !open);
                cx.notify();
            }))
            .child(picture(
                SharedString::from(format!("group-logo-{}", g.source)),
                &self.logos,
                &g.source,
                20.,
            ))
            .child(
                controls::line("group-name", self.group_name(&g.source))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(g.offers.len().to_string()),
            )
            .child(div().flex_1())
            .children(update.map(|u| {
                help::hover(
                    bubble("proton-new", t("proton-picker-new"))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_settings(window, cx);
                        })),
                    tf(
                        "proton-picker-out",
                        &[("name", u.newest.name.as_str().into())],
                    ),
                )
            }))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(px(14.))
                .text_color(theme::text_dim()),
            )
            .into_any_element()
    }

    /// Closes the list and opens Settings where builds are fetched and updated.
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
        // the shell may be drawing this: it opens Settings once that's done
        window.defer(cx, |window, cx| goto::open(Goto::Compatibility, window, cx));
    }

    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let search = self.search_box(window, cx);
        let searching = !self.query.is_empty();
        let groups = self.found();
        let mut rows: Vec<AnyElement> = Vec::new();
        if !searching && let Some(o) = self.offers.iter().find(|o| o.value.is_empty()) {
            rows.push(self.build_row(0, o, false, cx));
        }
        for g in &groups {
            let open = self.unfolded(g);
            rows.push(self.group_row(g, open, cx));
            if open {
                for o in &g.offers {
                    let n = rows.len();
                    // the one Enter picks
                    rows.push(self.build_row(n, o, searching && n == 1, cx));
                }
            }
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .py_4()
                    .text_center()
                    .text_sm()
                    .text_color(theme::text_dim())
                    .child(tf(
                        "prefs-no-match",
                        &[("query", self.query.as_str().into())],
                    ))
                    .into_any_element(),
            );
        }
        let height = f32::from(window.viewport_size().height);
        div()
            .w(px(340.))
            .flex()
            .flex_col()
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .child(
                div().p_2().child(
                    Input::new(&search).small().prefix(
                        Icon::new(IconName::Search)
                            .size(px(14.))
                            .text_color(theme::text_dim()),
                    ),
                ),
            )
            .child(
                div()
                    .id("proton-list")
                    .max_h(px((height * 0.5).clamp(160., 380.)))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .px_2()
                    .pb_2()
                    .children(rows),
            )
            .when(!self.in_settings, |d| {
                d.child(
                    div()
                        .id("proton-get")
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .h(px(40.))
                        .px_4()
                        .border_t_1()
                        .border_color(theme::edge())
                        .cursor_pointer()
                        .text_sm()
                        .hover(|s| s.bg(theme::hover()))
                        .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                        .child(
                            Icon::new(Lucide::Download)
                                .size(px(15.))
                                .text_color(theme::accent()),
                        )
                        .child(div().flex_1().child(t("proton-picker-get")))
                        .when(!self.updates.is_empty(), |d| {
                            d.child(bubble(
                                "proton-updates",
                                self.updates.len().to_string().as_str(),
                            ))
                        })
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(14.))
                                .text_color(theme::text_dim()),
                        ),
                )
            })
            .into_any_element()
    }
}

/// The small filled mark that says something new waits.
fn bubble(id: &'static str, text: &str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme::accent())
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::on_accent())
        .child(text.to_string())
}

impl Render for ProtonPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (picker, view) = (cx.entity(), cx.entity());
        Popover::new("proton-picker")
            .anchor(Anchor::TopRight)
            .trigger(
                controls::button("proton-picker-button")
                    .outline()
                    .small()
                    .max_w(px(320.))
                    .child(self.face()),
            )
            .open(self.open)
            .on_open_change(move |open, window, cx| {
                picker.update(cx, |p, cx| p.show(*open, window, cx))
            })
            .p_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(theme::flyout())
            .border_1()
            .border_color(theme::edge())
            .content(move |_, window, cx| view.update(cx, |p, cx| p.list(window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(name: &str) -> Offer {
        Offer {
            value: name.into(),
            label: name.into(),
        }
    }

    #[test]
    fn builds_are_grouped_by_where_they_come_from() {
        let sources = [("ge-proton", "GE-Proton"), ("dw-proton", "DW-Proton")]
            .map(|(a, b)| (a.to_string(), b.to_string()));
        let offers = [
            "",
            "Proton Experimental",
            "Proton 9.0-4",
            "dwproton-11.0-19-x86_64",
            "GE-Proton10-9",
            "GE-Proton10-26",
            "Steam Linux Runtime 3.0 (sniper)",
            "My own build",
        ]
        .map(offer);
        let groups = grouped(&offers, &[], &sources);
        let shown: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|g| {
                (
                    g.source.as_str(),
                    g.offers.iter().map(|o| o.label.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("ge-proton", vec!["GE-Proton10-26", "GE-Proton10-9"]),
                ("dw-proton", vec!["dwproton-11.0-19-x86_64"]),
                ("valve", vec!["Proton Experimental", "Proton 9.0-4"]),
                ("proton", vec!["My own build"]),
                ("steam-runtime", vec!["Steam Linux Runtime 3.0 (sniper)"]),
            ]
        );
    }

    #[test]
    fn a_build_here_is_known_by_its_own_source() {
        // its name says nothing: where Ludrift got it does
        let mut b = Build::named("Fresh 12");
        b.from = Some("dw-proton".into());
        assert_eq!(source_of(&offer("Fresh 12"), &[b]), "dw-proton");
        // a game's own default, before it's here: by its release's name, or its source's
        assert_eq!(
            source_of(&offer("twintail-10.0-20260420-slr"), &[]),
            "proton-twintail"
        );
        assert_eq!(source_of(&offer("DW-Proton"), &[]), "dw-proton");
    }
}
