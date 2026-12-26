//! Picking a Proton build: a button that opens a list with a search box, the builds grouped by where
//! they come from (GE-Proton, Valve's, DW-Proton…), each group with its picture. A group starts with
//! its source's "Latest" (saved as the source's id): the newest build, whichever that is when a game
//! starts. A source with nothing here is one line that picks its Latest. A group with a newer build
//! out says so. At the bottom, a way to Settings → Proton and Wine, where builds are fetched and
//! updated. A game's settings, the default build and "Add a game" all pick with it. A game with a
//! Linux version has that to pick too, above the builds, beside the default one.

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
    Anchor, AnyElement, Context, Entity, EventEmitter, Focusable as _, FontWeight, IntoElement,
    Render, SharedString, Subscription, Window, div, prelude::*, px,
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

/// What the settings save for a game's Linux version, and for the default build where the Linux
/// version is what starts by itself.
const NATIVE: &str = "native";
const PROTON: &str = "proton";

/// A build was picked.
pub struct Picked(pub String);

/// What a build is picked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// A game, in its settings: a button at the list's end leads to where builds are fetched.
    Game,
    /// A game being added: leaving the dialog would lose what's typed in it.
    NewGame,
    /// Every Windows game that picks none, on the page builds are fetched on.
    Default,
}

/// What a source's Latest is now (`runtimes.latest`).
#[derive(Clone, Debug, Deserialize)]
struct Latest {
    id: String,
    name: String,
    kind: String,
    /// None: no build of it is here.
    build: Option<String>,
}

pub struct ProtonPicker {
    engine: Arc<Engine>,
    offers: Vec<Offer>,
    current: String,
    /// It offers every Proton build here itself, after this one (what "" stands for).
    after: Option<SharedString>,
    what: For,
    /// What's known of the builds here, and of where builds come from (id, name).
    builds: Vec<Build>,
    sources: Vec<(String, String)>,
    latest: Vec<Latest>,
    logos: BTreeMap<String, PathBuf>,
    updates: Vec<Update>,
    /// The build the default is now (a source's id: its latest, which isn't here yet).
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
    /// The source's newest build, whichever that is.
    latest: Option<Offer>,
    offers: Vec<Offer>,
    /// It has no build to pick: only its Latest, which will be downloaded.
    to_get: bool,
}

/// Whether a value stands for a source's newest build: it's the source's id.
fn is_latest(value: &str, sources: &[(String, String)]) -> bool {
    value == "valve" || sources.iter().any(|(id, _)| id == value)
}

/// Whether an offer names a build: not the default one, nor a game's Linux version.
fn is_build(o: &Offer) -> bool {
    !matches!(o.value.as_str(), "" | NATIVE | PROTON)
}

/// The lines above the builds: the default build's, and a Linux version's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Top {
    Linux,
    Default,
}

/// Which of those lines a value stands for: "" is the Linux version where the default build is
/// offered beside it.
fn top_of(value: &str, offers: &[Offer]) -> Option<Top> {
    match value {
        NATIVE => Some(Top::Linux),
        PROTON => Some(Top::Default),
        "" if offers.iter().any(|o| o.value == PROTON) => Some(Top::Linux),
        "" => Some(Top::Default),
        _ => None,
    }
}

/// The lines above the builds that a search leaves. (The default of a game with no Linux version
/// isn't looked for: it's another line's build.)
fn tops(offers: &[Offer], query: &str) -> Vec<Offer> {
    let both = offers
        .iter()
        .any(|o| matches!(o.value.as_str(), NATIVE | PROTON));
    let found = |o: &&Offer| match query.is_empty() {
        true => true,
        false => both && help::matches(query, &o.label),
    };
    let tops = offers.iter().filter(|o| !is_build(o));
    tops.filter(found).cloned().collect()
}

/// A name with only its letters and digits: "GE-Proton 9-1" and "GE-Proton9-1" are one build.
fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// A name for sorting, its numbers as numbers: 10-9 comes before 10-26.
pub(crate) fn natural(name: &str) -> Vec<(u64, String)> {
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
        .find(|b| b.id == offer.value)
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
/// the sources with nothing here, and Steam's runtimes. In each, the newest first (Valve's as they
/// came: Experimental first).
fn grouped(offers: &[Offer], builds: &[Build], sources: &[(String, String)]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for o in offers.iter().filter(|o| is_build(o)) {
        let latest = is_latest(&o.value, sources);
        let source = match latest {
            true => o.value.clone(),
            false => source_of(o, builds),
        };
        let at = groups.iter().position(|g| g.source == source);
        let at = at.unwrap_or_else(|| {
            groups.push(Group {
                source,
                latest: None,
                offers: Vec::new(),
                to_get: true,
            });
            groups.len() - 1
        });
        match latest {
            true => groups[at].latest = Some(o.clone()),
            false => {
                groups[at].offers.push(o.clone());
                groups[at].to_get = false;
            }
        }
    }
    for g in &mut groups {
        if !matches!(g.source.as_str(), "valve" | "steam-runtime") {
            g.offers
                .sort_by_cached_key(|o| std::cmp::Reverse(natural(&o.label)));
        }
    }
    groups.sort_by_key(|g| {
        (
            g.source == "steam-runtime",
            g.to_get,
            rank(&g.source, sources),
        )
    });
    groups
}

/// Where a source's builds stand in a list: the sources in the order Ludrift lists them, then
/// Valve's, the rest, and plain Wine.
pub(crate) fn rank(source: &str, sources: &[(String, String)]) -> usize {
    let last = sources.len();
    match source {
        "valve" => last,
        "proton" => last + 2,
        "wine" => last + 3,
        s => sources
            .iter()
            .position(|(id, _)| id == s)
            .unwrap_or(last + 1),
    }
}

/// With this many builds or fewer, every group starts folded out.
const FEW: usize = 7;

impl ProtonPicker {
    pub fn new(engine: Arc<Engine>, what: For, cx: &mut Context<Self>) -> ProtonPicker {
        let p = ProtonPicker {
            engine,
            offers: Vec::new(),
            current: String::new(),
            after: None,
            what,
            builds: Vec::new(),
            sources: Vec::new(),
            latest: Vec::new(),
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

    /// The builds here, what each source's latest is, and the default one.
    pub fn load_builds(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.list",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Vec<Build>, String>, _| {
                this.builds = r.unwrap_or_default();
                this.offer_what_is_here();
            },
        );
        data::call(
            &self.engine,
            "runtimes.latest",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Vec<Latest>, String>, _| {
                this.latest = r.unwrap_or_default();
                this.offer_what_is_here();
            },
        );
        data::call(
            &self.engine,
            "runtimes.default",
            Value::Null,
            cx,
            |this: &mut ProtonPicker, r: Result<Value, String>, _| {
                this.default_now = r.ok().and_then(|v| {
                    let now = v["missing"].as_str().or(v["runtime"]["id"].as_str());
                    now.map(str::to_string)
                });
            },
        );
    }

    /// What can be picked now, and what is (its owner says, before drawing it).
    pub fn offer(&mut self, mut offers: Vec<Offer>, mut current: String, cx: &mut Context<Self>) {
        // the Linux version asked for by name, where it starts by itself: one line
        if offers.iter().any(|o| o.value == PROTON) {
            offers.retain(|o| o.value != NATIVE);
            if current == NATIVE {
                current.clear();
            }
        }
        if self.offers != offers || self.current != current {
            self.offers = offers;
            self.current = current;
            cx.notify();
        }
    }

    /// Offers every source's Latest and every Proton build here, after `first` (what "" stands
    /// for); `current` is picked (its owner says, before drawing it).
    pub fn offer_here(&mut self, first: SharedString, current: String, cx: &mut Context<Self>) {
        if self.after.as_ref() != Some(&first) || self.current != current {
            self.after = Some(first);
            self.current = current;
            self.offer_what_is_here();
            cx.notify();
        }
    }

    fn offer_what_is_here(&mut self) {
        let Some(first) = &self.after else {
            return;
        };
        let offer = |value: &str, label: String| Offer {
            value: value.into(),
            label,
        };
        let latest = self.latest.iter().filter(|l| l.kind == "proton");
        let builds = self.builds.iter().filter(|b| b.kind == "proton");
        self.offers = std::iter::once(offer("", first.to_string()))
            .chain(latest.map(|l| offer(&l.id, latest_of(&l.name))))
            .chain(builds.map(|b| offer(&b.id, b.name.clone())))
            .collect();
    }

    /// What's picked ("" is the default build).
    pub fn current(&self) -> &str {
        &self.current
    }

    /// The build the game starts with by default, when its store asks for one.
    pub fn default_of_game(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.games_default = name;
        cx.notify();
    }

    /// The build the first choice stands for now.
    fn default_offer(&self) -> Option<Offer> {
        let name = match self.what {
            // the newest GE-Proton: not the build picked in its place
            For::Default if !self.current.is_empty() => self.latest_now("ge-proton"),
            _ => self
                .games_default
                .as_deref()
                .or(self.default_now.as_deref()),
        };
        name.map(|name| self.named(name))
    }

    /// A build by what's saved for it.
    fn named(&self, value: &str) -> Offer {
        let offer = self.offers.iter().find(|o| o.value == value).cloned();
        offer.unwrap_or_else(|| Offer {
            value: value.into(),
            label: match is_latest(value, &self.sources) {
                true => latest_of(&self.group_name(value)),
                false => value.into(),
            },
        })
    }

    /// The build a source's Latest is now, when one is here.
    fn latest_now(&self, source: &str) -> Option<&str> {
        let latest = self.latest.iter().find(|l| l.id == source)?;
        latest.build.as_deref()
    }

    /// Where an offer's builds come from.
    fn source_of(&self, o: &Offer) -> String {
        match is_latest(&o.value, &self.sources) {
            true => o.value.clone(),
            false => source_of(o, &self.builds),
        }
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
                let builds = this.found().into_iter();
                let builds = builds.flat_map(|g| g.latest.into_iter().chain(g.offers));
                let first = tops(&this.offers, &this.query)
                    .into_iter()
                    .chain(builds)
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
                let found = |words: &str| help::matches(&self.query, &format!("{words} {name}"));
                g.offers.retain(|o| found(&o.label));
                let latest = [
                    t("proton-picker-latest"),
                    self.latest_now(&g.source).unwrap_or_default(),
                ];
                g.latest.take_if(|_| !found(&latest.join(" ")));
            }
            groups.retain(|g| g.latest.is_some() || !g.offers.is_empty());
        }
        groups
    }

    fn unfolded(&self, g: &Group) -> bool {
        !self.query.is_empty()
            || self.folds.get(&g.source).copied().unwrap_or_else(|| {
                let builds = |o: &&Offer| is_build(o) && !is_latest(&o.value, &self.sources);
                let mut group = g.latest.iter().chain(&g.offers);
                self.offers.iter().filter(builds).count() <= FEW
                    || group.any(|o| o.value == self.current)
            })
    }

    /// The button's own line: the picked build's picture and name.
    fn face(&self) -> AnyElement {
        let offer = self.named(&self.current);
        let logo = match top_of(&offer.value, &self.offers) {
            Some(Top::Linux) => Some(linux_mark(16.)),
            // the default build: whose it is now
            Some(Top::Default) => self.default_offer().map(|o| self.logo("face-logo", &o)),
            None => Some(self.logo("face-logo", &offer)),
        };
        let mut name = controls::line("face-name", offer.label);
        if is_latest(&offer.value, &self.sources) {
            name = name.tip(match self.latest_now(&offer.value) {
                Some(build) => tf("proton-picker-latest-now", &[("name", build.into())]),
                None => t("proton-picker-to-come").to_string(),
            });
        }
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .children(logo)
            .child(name)
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(14.))
                    .text_color(theme::text_dim()),
            )
            .into_any_element()
    }

    /// The picture of where an offer comes from.
    fn logo(&self, place: &'static str, o: &Offer) -> AnyElement {
        picture(place, &self.logos, &self.source_of(o), 16.)
    }

    /// A line that picks something, on its group's indent. `first`: the one Enter picks.
    fn pick_row(
        &self,
        value: &str,
        indent: f32,
        first: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let picked = value.to_string();
        div()
            .id(SharedString::from(format!("proton-pick-{value}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(30.))
            .pl(px(indent))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .when(first, |d| d.bg(theme::hover()))
            .hover(|s| s.bg(theme::hover()))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(picked.clone(), cx)))
    }

    /// The end of a line: ticked when it's the one picked; `away`: it will be downloaded.
    fn ends(&self, row: gpui_kit::Stateful<gpui_kit::Div>, value: &str, away: bool) -> AnyElement {
        let mark = |icon: Icon, color| icon.size(px(14.)).text_color(color);
        let row = row.when(value == self.current, |d| {
            d.child(mark(Icon::new(IconName::Check), theme::accent()))
        });
        if !away {
            return row.into_any_element();
        }
        let row = row.child(mark(Icon::new(Lucide::Download), theme::text_dim()));
        help::hover(row, t(self.away())).into_any_element()
    }

    /// What picking something that isn't here means: the default comes at once, a game's build when
    /// it's needed.
    fn away(&self) -> &'static str {
        match self.what {
            For::Default => "proton-picker-away-now",
            For::Game | For::NewGame => "proton-picker-away",
        }
    }

    /// A line above the builds: the game's Linux version, or the default build and what it is now.
    fn top_row(&self, o: &Offer, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = o.value == self.current;
        let linux = top_of(&o.value, &self.offers) == Some(Top::Linux);
        let now = self.default_offer().filter(|_| !linux);
        let row = self
            .pick_row(&o.value, 8., first, cx)
            .children(linux.then(|| linux_mark(14.)))
            .child(
                controls::line("name", o.label.clone())
                    .flex_none()
                    .when(on, |d| d.text_color(theme::accent())),
            )
            .child(dim("default-now", now.map(|o| o.label)));
        self.ends(row, &o.value, false)
    }

    /// One build in the list.
    fn build_row(&self, o: &Offer, first: bool, cx: &mut Context<Self>) -> AnyElement {
        // Valve's Protons Steam doesn't have yet, a build only the settings name
        let away = !self.builds.is_empty() && build_of(o, &self.builds).is_none();
        let row = self.pick_row(&o.value, 36., first, cx).child(
            controls::line("name", o.label.clone())
                .flex_1()
                .when(o.value == self.current, |d| d.text_color(theme::accent())),
        );
        self.ends(row, &o.value, away)
    }

    /// A source's Latest, first in its group: the build it is now, or that it will be downloaded.
    fn latest_row(&self, o: &Offer, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let now = self.latest_now(&o.value);
        let row = self
            .pick_row(&o.value, 36., first, cx)
            .child(
                div()
                    .flex_none()
                    .when(o.value == self.current, |d| d.text_color(theme::accent()))
                    .child(t("proton-picker-latest")),
            )
            .child(dim(
                "latest-now",
                Some(now.map_or_else(|| t("proton-picker-to-come").into(), String::from)),
            ));
        self.ends(row, &o.value, now.is_none())
    }

    /// A source with nothing here: one line, which picks its Latest.
    fn to_get_row(&self, o: &Offer, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let row = self
            .pick_row(&o.value, 8., first, cx)
            .h(px(34.))
            .child(picture(
                SharedString::from(format!("group-logo-{}", o.value)),
                &self.logos,
                &o.value,
                20.,
            ))
            .child(
                controls::line("group-name", self.group_name(&o.value))
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div()
                    .flex_1()
                    .when(o.value == self.current, |d| d.text_color(theme::accent()))
                    .child(t("proton-picker-latest")),
            );
        self.ends(row, &o.value, true)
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
            .children((!g.offers.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(g.offers.len().to_string())
            }))
            .child(div().flex_1())
            .children(update.map(|u| {
                let mark = bubble("proton-new", t("proton-picker-new"));
                let name = [("name", u.newest.name.as_str().into())];
                if self.what != For::Game {
                    return help::hover(mark, tf("proton-picker-out-here", &name));
                }
                let mark = mark
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_settings(window, cx);
                    }));
                help::hover(mark, tf("proton-picker-out", &name))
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
        // the one Enter picks
        let mut first = searching;
        for o in tops(&self.offers, &self.query) {
            rows.push(self.top_row(&o, std::mem::take(&mut first), cx));
        }
        let mut getting = false;
        for g in &groups {
            if g.to_get {
                if !std::mem::replace(&mut getting, true) {
                    rows.push(
                        div()
                            .flex_none()
                            .px_2()
                            .pt_3()
                            .pb_1()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(t("proton-picker-to-get"))
                            .into_any_element(),
                    );
                }
                let latest = g.latest.as_ref();
                rows.extend(latest.map(|o| self.to_get_row(o, std::mem::take(&mut first), cx)));
                continue;
            }
            let open = self.unfolded(g);
            rows.push(self.group_row(g, open, cx));
            if open {
                let latest = g.latest.as_ref();
                rows.extend(latest.map(|o| self.latest_row(o, std::mem::take(&mut first), cx)));
                for o in &g.offers {
                    rows.push(self.build_row(o, std::mem::take(&mut first), cx));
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
            .when(self.what == For::Game, |d| {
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

/// "GE-Proton · Latest".
fn latest_of(source: &str) -> String {
    tf("proton-picker-latest-of", &[("source", source.into())])
}

/// The mark of a game's Linux version, as on its page.
fn linux_mark(size: f32) -> AnyElement {
    Icon::new(Lucide::Monitor)
        .flex_none()
        .size(px(size))
        .text_color(theme::accent())
        .into_any_element()
}

/// What stands after a line's name, small and dim, over the rest of the line.
fn dim(id: &'static str, text: Option<String>) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .text_xs()
        .text_color(theme::text_dim())
        .children(text.map(|text| controls::line(id, text)))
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
        // typed in at once, also when something else opened the list
        let search = self.search.as_ref().map(|s| s.focus_handle(cx));
        Popover::new("proton-picker")
            .when_some(search, |p, search| p.track_focus(&search))
            // the list is wider than the button: it goes where there's room
            .anchor(match self.what {
                For::NewGame => Anchor::TopLeft,
                For::Game | For::Default => Anchor::TopRight,
            })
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
        let shown = |groups: &[Group]| -> Vec<(String, bool, Vec<String>)> {
            let labels = |g: &Group| g.offers.iter().map(|o| o.label.clone()).collect();
            groups
                .iter()
                .map(|g| (g.source.clone(), g.latest.is_some(), labels(g)))
                .collect()
        };
        let group = |source: &str, latest: bool, builds: &[&str]| {
            let builds = builds.iter().map(|b| b.to_string()).collect();
            (source.to_string(), latest, builds)
        };
        let ge = ["GE-Proton10-26", "GE-Proton10-9"];
        assert_eq!(
            shown(&grouped(&offers, &[], &sources)),
            [
                group("ge-proton", false, &ge),
                group("dw-proton", false, &["dwproton-11.0-19-x86_64"]),
                group("valve", false, &["Proton Experimental", "Proton 9.0-4"]),
                group("proton", false, &["My own build"]),
                group(
                    "steam-runtime",
                    false,
                    &["Steam Linux Runtime 3.0 (sniper)"]
                ),
            ]
        );
        // each source's Latest starts its group; one with nothing else comes after the builds here
        let latest = |id: &str| Offer {
            value: id.into(),
            label: format!("{id} · Latest"),
        };
        let mut offers = offers.to_vec();
        offers.retain(|o| !o.label.starts_with("GE"));
        offers.extend(["ge-proton", "dw-proton", "valve"].map(latest));
        assert_eq!(
            shown(&grouped(&offers, &[], &sources)),
            [
                group("dw-proton", true, &["dwproton-11.0-19-x86_64"]),
                group("valve", true, &["Proton Experimental", "Proton 9.0-4"]),
                group("proton", false, &["My own build"]),
                group("ge-proton", true, &[]),
                group(
                    "steam-runtime",
                    false,
                    &["Steam Linux Runtime 3.0 (sniper)"]
                ),
            ]
        );
    }

    #[test]
    fn a_linux_version_is_above_the_builds() {
        let named = |value: &str, label: &str| Offer {
            value: value.into(),
            label: label.into(),
        };
        let values = |offers: &[Offer], query: &str| -> Vec<String> {
            tops(offers, query).into_iter().map(|o| o.value).collect()
        };
        let ge = offer("GE-Proton10-26");
        // it starts by itself: the default build is a choice beside it
        let linux = [
            named("", "Native Linux"),
            named(PROTON, "Default Proton"),
            ge.clone(),
        ];
        assert_eq!(top_of("", &linux), Some(Top::Linux));
        assert_eq!(top_of(PROTON, &linux), Some(Top::Default));
        assert_eq!(top_of("GE-Proton10-26", &linux), None);
        assert_eq!(values(&linux, ""), ["", PROTON]);
        assert_eq!(values(&linux, "linux"), [""]);
        assert!(values(&linux, "ge-proton10").is_empty());
        // only the build is in a group
        let groups = grouped(&linux, &[], &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].offers, std::slice::from_ref(&ge));
        // Valve picks Proton for it: the Linux version is the other choice
        let proton = [
            named("", "Default"),
            named(NATIVE, "Native Linux"),
            ge.clone(),
        ];
        assert_eq!(top_of("", &proton), Some(Top::Default));
        assert_eq!(top_of(NATIVE, &proton), Some(Top::Linux));
        assert_eq!(values(&proton, "native"), [NATIVE]);
        assert_eq!(grouped(&proton, &[], &[]).len(), 1);
        // no Linux version: the default isn't found by its name
        let windows = [named("", "Default"), ge];
        assert_eq!(values(&windows, ""), [""]);
        assert!(values(&windows, "default").is_empty());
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
