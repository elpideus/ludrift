//! A game's versions, in its settings: which build it's on, the others there are (its branches, older
//! builds, any by its number), and what is held: the version it stays on, and its files
//! (`versions.list`, `versions.updates`, `versions.plan`, `versions.switch`, `versions.hold`,
//! `versions.delete`). Long lists can be searched, builds also by branch; a row's right-click menu
//! does what its buttons do.

use crate::controls::{self, Off as _};
use crate::data::{self, date, size};
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::menus;
use crate::sift;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use ludrift_core::versions::{Branch, Build, Depot, Listed, Plan, Update, pasted};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// How many of a long list show at first.
const FIRST: usize = 6;
/// From how many branches, builds and updates on the list can be searched.
const SEARCHED: usize = 8;
/// The widest the settings get, as in the other tabs.
const WIDEST: f32 = 900.;

/// A version kept beside the game.
#[derive(Clone, Debug, Default, Deserialize)]
struct Kept {
    name: String,
    build: Build,
    bytes: u64,
}

/// What `versions.list` says beside the store's own part.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Rest {
    store: Option<String>,
    unsupported: Option<String>,
    stay: bool,
    unchecked: bool,
    kept: Vec<Kept>,
    left: Option<u64>,
}

/// Everything about the game's versions.
#[derive(Clone, Debug, Default)]
struct List {
    rest: Rest,
    of: Listed,
}

impl List {
    fn read(v: Value) -> Result<List, String> {
        // (its two halves are read apart: builds have numbers for keys, which a flattened part
        // can't be read with)
        let rest = Rest::deserialize(&v).map_err(|e| e.to_string())?;
        let of = Listed::deserialize(&v).map_err(|e| e.to_string())?;
        Ok(List { rest, of })
    }

    fn is_now(&self, b: &Build) -> bool {
        self.of.now.as_ref().is_some_and(|n| n.same(b))
    }

    /// The builds to choose from: the kept ones first, each once.
    fn builds(&self) -> Vec<(Build, Option<Kept>)> {
        let kept = self.rest.kept.iter();
        let mut all: Vec<_> = kept.map(|k| (k.build.clone(), Some(k.clone()))).collect();
        for b in &self.of.builds {
            if !all.iter().any(|(k, _)| k.same(b)) {
                all.push((b.clone(), None));
            }
        }
        all
    }
}

/// A change a row offers: what its button and its menu ask for.
#[derive(Clone)]
struct Change {
    /// The row: what it comes to shows under it.
    row: String,
    /// As `versions.plan` and `versions.switch` take it.
    what: Value,
    title: String,
    /// It needs a password first.
    secret: bool,
}

/// What the search and the branch filter leave of the lists.
struct Found {
    query: String,
    /// Builds of this branch only (empty: the public one).
    branch: Option<String>,
}

impl Found {
    fn filtering(&self) -> bool {
        !self.query.is_empty() || self.branch.is_some()
    }

    fn says(&self, words: &str) -> bool {
        help::matches(&self.query, words)
    }

    fn branch_shows(&self, b: &Branch) -> bool {
        let day = if b.date > 0 {
            date(b.date as i64)
        } else {
            String::new()
        };
        self.says(&format!("{} {} {} {day}", branch_name(b), b.about, b.build))
    }

    fn build_shows(&self, b: &Build) -> bool {
        self.branch.as_ref().is_none_or(|x| *x == b.branch)
            && self.says(&format!("{} {} {}", called(b), about(b, false), b.id))
    }

    fn update_shows(&self, u: &Update) -> bool {
        let day = if u.date > 0 {
            date(u.date as i64)
        } else {
            String::new()
        };
        self.says(&format!("{} {day}", u.id))
    }

    /// Whether anything shows: with a branch picked, its builds are all there is.
    fn leaves(&self, l: &List, updates: &[Update]) -> bool {
        let builds = l.builds().iter().any(|(b, _)| self.build_shows(b));
        if self.branch.is_some() {
            return builds;
        }
        let branches = l.of.can.branches && l.of.branches.iter().any(|b| self.branch_shows(b));
        builds || branches || updates.iter().any(|u| self.update_shows(u))
    }

    /// What's said when it leaves nothing.
    fn nothing(&self) -> String {
        let query = self.query.as_str().into();
        match self.branch.as_deref().map(shown_branch) {
            None => tf("versions-search-none", &[("query", query)]),
            Some(b) if self.query.is_empty() => tf("versions-branch-none", &[("branch", b.into())]),
            Some(b) => tf(
                "versions-branch-search-none",
                &[("branch", b.into()), ("query", query)],
            ),
        }
    }
}

/// The branches the builds are of, the public one first.
fn branches_of(builds: &[(Build, Option<Kept>)]) -> Vec<String> {
    let all: BTreeSet<&String> = builds.iter().map(|(b, _)| &b.branch).collect();
    all.into_iter().cloned().collect()
}

/// A change that was asked for, and what it comes to.
struct Ask {
    /// The row it was asked on: what it comes to shows under it.
    row: String,
    /// What's wanted, as `versions.plan` and `versions.switch` take it.
    what: Value,
    title: String,
    /// It needs a password first.
    secret: bool,
    plan: Option<Result<Plan, String>>,
    keep: bool,
}

/// The Versions tab of a game's settings: drawn as the tab's body, with no frame of its own.
pub struct Versions {
    engine: Arc<Engine>,
    game: i64,
    /// `None`: it's being looked up.
    list: Option<Result<List, String>>,
    /// The updates the game had, from elsewhere than its store: asked for once the list shows that
    /// they're of use. `None`: they're on their way.
    updates: Option<Vec<Update>>,
    updates_asked: bool,
    asking: Option<Ask>,
    /// What is done to the game's files now ("switch", "update"…).
    working: Option<String>,
    /// Why the last thing didn't work.
    said: Option<String>,
    /// The kept version whose deletion is asked for.
    deleting: Option<String>,
    /// The long lists that show whole.
    whole: BTreeSet<&'static str>,
    /// A manifest's number for each depot.
    manifests: BTreeMap<u64, Entity<InputState>>,
    /// A branch's password.
    secret: Option<Entity<InputState>>,
    /// The one that has GOG list the branches it opens, and what was given there last.
    opener: Option<Entity<InputState>>,
    opened: Option<String>,
    /// The box that searches the lists, and the branch whose builds show.
    search: Option<Entity<InputState>>,
    branch_only: Option<String>,
    _typed: Vec<Subscription>,
}

/// What people call a build.
fn called(b: &Build) -> String {
    match (b.name.as_str(), b.id.as_str()) {
        ("", "") => t("versions-build-unnamed").into(),
        ("", id) if id.bytes().all(|c| c.is_ascii_digit()) => {
            tf("versions-build", &[("id", id.into())])
        }
        ("", id) => id.to_string(),
        (name, _) => name.to_string(),
    }
}

/// The line under a build: its date, its branch, and its number when it has a name too. `since`: the
/// date is when it came here.
fn about(b: &Build, since: bool) -> String {
    let mut parts = Vec::new();
    if b.date > 0 {
        let day = date(b.date as i64);
        parts.push(match since {
            true => tf("versions-date-here", &[("date", day.into())]),
            false => day,
        });
    }
    if !b.branch.is_empty() {
        parts.push(b.branch.clone());
    }
    // last: a long number is what a narrow window cuts first
    if !b.name.is_empty() && !b.id.is_empty() {
        parts.push(tf("versions-build", &[("id", b.id.as_str().into())]));
    }
    parts.join(" · ")
}

fn branch_name(b: &Branch) -> String {
    shown_branch(&b.name)
}

/// A build's row, whatever the search leaves around it: the question asked on it goes by this.
fn row_of(b: &Build, kept: Option<&Kept>) -> String {
    match (kept, b.id.as_str()) {
        (Some(k), _) => format!("kept-{}", k.name),
        (None, "") => format!("build-{}-{:?}", b.branch, b.parts),
        (None, id) => format!("build-{}-{id}", b.branch),
    }
}

/// How `versions.switch` is asked for a build: by its number, or by its manifests when it has none.
fn wish(b: &Build) -> Value {
    match b.id.as_str() {
        "" => {
            let lines = b.parts.iter().map(|(d, m)| format!("depot {d} {m}"));
            json!({ "manifest": lines.collect::<Vec<_>>().join("\n") })
        }
        id => json!({ "build": id }),
    }
}

/// The manifests that were typed, as `versions.switch` takes them (`None`: none), or the depot whose
/// text has none in it.
fn typed(fields: &[(u64, String)]) -> Result<Option<Value>, u64> {
    let mut lines = Vec::new();
    for (depot, text) in fields.iter().filter(|(_, text)| !text.trim().is_empty()) {
        let p = pasted(text).ok_or(*depot)?;
        let depot = p.depot.unwrap_or(*depot);
        lines.push(format!("depot {depot} {}", p.manifest));
    }
    Ok((!lines.is_empty()).then(|| json!({ "manifest": lines.join("\n") })))
}

/// What a change downloads, in words.
fn download(p: &Plan) -> String {
    match (p.download, p.files, p.most) {
        (Some(0), ..) => t("versions-ask-download-none").into(),
        (Some(b), Some(files), _) => tf(
            "versions-ask-download",
            &[("size", size(b).into()), ("files", files.into())],
        ),
        (Some(b), None, _) => tf("versions-ask-download-plain", &[("size", size(b).into())]),
        (None, _, Some(most)) => tf("versions-ask-download-most", &[("size", size(most).into())]),
        (None, _, None) => t("versions-ask-download-unknown").into(),
    }
}

/// Why there are no versions, in words.
fn none(why: &str) -> String {
    match why {
        "away" => t("versions-none-away").into(),
        "own" => t("versions-none-own").into(),
        "twintail" => t("versions-none-direct").into(),
        store => tf(
            "versions-none-store",
            &[("store", data::store_label(store).into())],
        ),
    }
}

fn dim(text: impl Into<SharedString>) -> AnyElement {
    help::note(text, theme::text_dim())
}

/// A row while the list loads: its name, and with `two` a line under it.
fn row_bone(title: f32, two: bool) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(if two { 61. } else { 48. }))
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(fade::bone().h(px(11.)).w(px(title)).rounded_sm())
                .children(two.then(|| fade::bone().h(px(9.)).w(px(title * 0.6)).rounded_sm())),
        )
        .child(fade::bone().w(px(64.)).h(px(24.)))
        .into_any_element()
}

/// The tab while the list loads: about as it will be.
fn waiting() -> AnyElement {
    let rows = |widths: &[f32]| help::rows().children(widths.iter().map(|w| row_bone(*w, true)));
    let held = [130., 140.].map(|w| row_bone(w, false));
    column()
        .child(help::group(t("versions-now"), rows(&[150.]).children(held)))
        .child(help::group(t("versions-branches"), rows(&[90., 120.])))
        .child(help::group(t("versions-builds"), rows(&[130., 130., 130.])))
        .into_any_element()
}

fn column() -> gpui_kit::Div {
    div()
        .w_full()
        .max_w(px(WIDEST))
        .min_w_0()
        .flex()
        .flex_col()
        .gap_4()
}

impl Versions {
    pub fn new(engine: Arc<Engine>, game: i64, cx: &mut Context<Self>) -> Versions {
        let v = Versions {
            engine,
            game,
            list: None,
            updates: None,
            updates_asked: false,
            asking: None,
            working: None,
            said: None,
            deleting: None,
            whole: BTreeSet::new(),
            manifests: BTreeMap::new(),
            secret: None,
            opener: None,
            opened: None,
            search: None,
            branch_only: None,
            _typed: Vec::new(),
        };
        v.load(cx);
        v.watch(cx);
        v
    }

    /// Shows this instead of what the engine says, for pictures of the window: a `versions.list`;
    /// `ask`: the change that's asked for (`row`, `title`, and what it comes to: `plan`, or none for
    /// one that needs a password); `working`: what is done to the game's files.
    pub fn rehearse(&mut self, all: &Value, cx: &mut Context<Self>) {
        self.list = Some(List::read(all["list"].clone()));
        // (without any in the picture's words: still on their way)
        self.updates = Vec::deserialize(&all["updates"]).ok();
        self.updates_asked = true;
        self.working = all["working"].as_str().map(str::to_string);
        let ask = &all["ask"];
        let text = |k: &str| ask[k].as_str().unwrap_or_default().to_string();
        self.asking = ask.is_object().then(|| Ask {
            row: text("row"),
            what: Value::Null,
            title: text("title"),
            secret: ask["plan"].is_null(),
            plan: Plan::deserialize(&ask["plan"]).ok().map(Ok),
            keep: false,
        });
        cx.notify();
    }

    fn input(&self, more: Value) -> Value {
        let mut all = json!({ "game": format!("#{}", self.game) });
        // the copy that's shown, for a game that's on several stores
        if let Some(Ok(l)) = &self.list
            && let Some(store) = &l.rest.store
        {
            all["store"] = store.as_str().into();
        }
        if let (Some(all), Some(more)) = (all.as_object_mut(), more.as_object()) {
            all.extend(more.clone());
        }
        all
    }

    fn load(&self, cx: &mut Context<Self>) {
        let mut more = json!({});
        if let Some(p) = &self.opened {
            more["password"] = p.as_str().into();
        }
        data::call(
            &self.engine,
            "versions.list",
            self.input(more),
            cx,
            |this: &mut Versions, r: Result<Value, String>, cx| {
                this.list = Some(r.and_then(List::read));
                this.load_updates(cx);
            },
        );
    }

    /// Asks for the past updates, once, for a game whose builds go by their manifests. Without an
    /// answer there's just no list of them.
    fn load_updates(&mut self, cx: &mut Context<Self>) {
        let of_use = matches!(&self.list, Some(Ok(l)) if l.of.can.manifests);
        if self.updates_asked || !of_use {
            return;
        }
        self.updates_asked = true;
        data::call(
            &self.engine,
            "versions.updates",
            self.input(json!({})),
            cx,
            |this: &mut Versions, r: Result<Value, String>, _| {
                let all = r.ok().and_then(|v| Vec::deserialize(&v["updates"]).ok());
                this.updates = Some(all.unwrap_or_default());
            },
        );
    }

    /// Follows what's done to the game's files, here or from elsewhere, until it's over.
    fn watch(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "game.work",
            json!({ "game": format!("#{}", self.game) }),
            cx,
            |this: &mut Versions, r: Result<Value, String>, cx| {
                let was = this.working.take();
                this.working = r.ok().and_then(|v| v["work"].as_str().map(str::to_string));
                if this.working.is_none() {
                    if was.is_some() {
                        this.load(cx);
                    }
                    return;
                }
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    this.update(cx, |this, cx| this.watch(cx)).ok();
                })
                .detach();
            },
        );
    }

    /// What a row's Switch does, from its button or its menu.
    fn begin(&mut self, c: Change, cx: &mut Context<Self>) {
        self.secret = None;
        self.ask(c.row, c.what, c.title, c.secret, cx);
    }

    fn ask_to_delete(&mut self, kept: String, cx: &mut Context<Self>) {
        self.asking = None;
        self.deleting = Some(kept);
        cx.notify();
    }

    fn show_all(&mut self, cx: &mut Context<Self>) {
        self.branch_only = None;
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        let typed = self
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_string());
        typed.unwrap_or_default()
    }

    /// Asks what a change comes to, under the row it was asked on.
    fn ask(
        &mut self,
        row: String,
        what: Value,
        title: String,
        secret: bool,
        cx: &mut Context<Self>,
    ) {
        self.said = None;
        self.deleting = None;
        self.asking = Some(Ask {
            row,
            what: what.clone(),
            title,
            secret,
            plan: None,
            keep: false,
        });
        cx.notify();
        if secret {
            return;
        }
        let asked = what.clone();
        data::call(
            &self.engine,
            "versions.plan",
            self.input(what),
            cx,
            move |this: &mut Versions, r: Result<Plan, String>, _| {
                // another one was asked for meanwhile
                if let Some(a) = this.asking.as_mut().filter(|a| a.what == asked) {
                    a.plan = Some(r);
                }
            },
        );
    }

    fn switch(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.asking.take() else {
            return;
        };
        let mut input = self.input(a.what);
        if a.keep {
            input["keep"] = true.into();
        }
        if a.secret {
            let typed = self.secret.take().map(|s| s.read(cx).value().to_string());
            input["password"] = typed.unwrap_or_default().into();
        }
        self.working = Some("switch".into());
        self.said = None;
        data::call(
            &self.engine,
            "versions.switch",
            input,
            cx,
            |this: &mut Versions, r: Result<Value, String>, cx| {
                this.working = None;
                match r {
                    // the numbers that were typed are done with
                    Ok(_) => this.manifests.clear(),
                    Err(e) => this.said = Some(e),
                }
                this.load(cx);
            },
        );
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let input = json!({ "game": format!("#{}", self.game) });
        self.tell("game.cancel", input, cx);
    }

    /// Does something short, and says why when it doesn't work.
    fn tell(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            action,
            input,
            cx,
            |this: &mut Versions, r: Result<Value, String>, cx| {
                this.said = r.err();
                this.load(cx);
            },
        );
    }

    /// Holds something, or lets it go. It shows at once; the engine's answer follows.
    fn hold(&mut self, what: &'static str, on: bool, cx: &mut Context<Self>) {
        if let Some(Ok(l)) = &mut self.list {
            match what {
                "stay" => l.rest.stay = on,
                _ => l.rest.unchecked = on,
            }
        }
        self.tell("versions.hold", self.input(json!({ what: on })), cx);
        cx.notify();
    }

    fn delete(&mut self, kept: Option<String>, cx: &mut Context<Self>) {
        self.deleting = None;
        self.tell("versions.delete", self.input(json!({ "kept": kept })), cx);
        cx.notify();
    }

    /// A text box of this tab, made the first time it's drawn. Enter does `done`.
    fn field(
        placeholder: &'static str,
        masked: bool,
        done: fn(&mut Versions, &mut Context<Versions>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked)
        });
        let sub = cx.subscribe(&state, move |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => done(this, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        (state, sub)
    }

    fn is_asked(&self, row: &str) -> bool {
        self.asking.as_ref().is_some_and(|a| a.row == row)
    }

    // ---- what's drawn ----

    fn switch_button(&self, id: String) -> Button {
        controls::button(SharedString::from(id))
            .outline()
            .small()
            .label(t("versions-switch"))
            .off(self.working.is_some())
    }

    /// What a change comes to, under its row, with the button that begins it.
    fn asked(
        &mut self,
        row: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let a = self.asking.as_ref().filter(|a| a.row == row)?;
        let (secret, keep, title) = (a.secret, a.keep, a.title.clone());
        let plan = a.plan.clone();
        let field = secret.then(|| {
            if self.secret.is_none() {
                let done = |this: &mut Versions, cx: &mut Context<Versions>| {
                    if this.has_secret(cx) {
                        this.switch(cx);
                    }
                };
                let (state, sub) = Self::field(t("versions-password"), true, done, window, cx);
                self.secret = Some(state);
                self._typed.push(sub);
            }
            self.secret.clone()
        });
        let field = field.flatten();
        let mut lines: Vec<(String, gpui_kit::Rgba)> = Vec::new();
        let mut say = |s: String| lines.push((s, theme::text_dim()));
        let mut ready = false;
        let mut keeping = t("versions-keep-detail").to_string();
        match &plan {
            _ if secret => {
                say(t("versions-ask-password").into());
                ready = self.has_secret(cx);
            }
            None => {}
            Some(Ok(p)) if p.same => say(t("versions-ask-same").into()),
            Some(Ok(p)) => {
                ready = true;
                say(download(p));
                if let Some(free) = p.free {
                    say(tf("versions-ask-free", &[("size", size(free).into())]));
                }
                say(t("versions-ask-saves").into());
                if p.holds {
                    say(t("versions-ask-holds").into());
                }
                if let Some(k) = p.keeping {
                    keeping = tf("versions-keep-size", &[("size", size(k).into())]);
                }
            }
            Some(Err(e)) => lines.push((e.clone(), theme::danger())),
        }
        let loading = plan.is_none() && !secret;
        let words = div().flex().flex_col().gap_1().children(
            lines
                .into_iter()
                .map(|(l, color)| div().text_xs().text_color(color).child(l)),
        );
        let words = fade::swap(
            SharedString::from(format!("versions-plan-{row}")),
            (!loading).then(|| words.into_any_element()),
            || fade::lines(&[0.45, 0.35, 0.4]),
        );
        let keep_row = ready.then(|| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(Label::new("versions-keep", t("versions-keep")).detail(keeping))
                .child(
                    controls::switch("versions-keep-switch")
                        .checked(keep)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            if let Some(a) = &mut this.asking {
                                a.keep = *on;
                            }
                            cx.notify();
                        })),
                )
        });
        Some(
            div()
                .mx_3()
                .mb_3()
                .p_3()
                .rounded_md()
                .bg(theme::control())
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .child(tf("versions-ask", &[("build", title.into())])),
                )
                .child(words)
                .children(field.map(|f| {
                    div()
                        .max_w(px(260.))
                        .child(Input::new(&f).small().mask_toggle())
                }))
                .children(keep_row)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            controls::button("versions-ask-no")
                                .ghost()
                                .small()
                                .label(t("versions-cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.asking = None;
                                    this.secret = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            controls::button("versions-ask-yes")
                                .primary()
                                .small()
                                .label(t("versions-switch"))
                                .off(!ready || self.working.is_some())
                                .on_click(cx.listener(|this, _, _, cx| this.switch(cx))),
                        ),
                )
                .into_any_element(),
        )
    }

    fn has_secret(&self, cx: &Context<Self>) -> bool {
        let s = self.secret.as_ref();
        s.is_some_and(|s| !s.read(cx).value().is_empty())
    }

    /// What's installed, and what is held.
    fn now(&mut self, l: &List, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = l.of.now.clone().unwrap_or_default();
        let newest = l.of.newest.as_ref().map(|n| n.same(&now));
        let tag = newest.map(|n| match n {
            true => t("versions-tag-newest"),
            false => t("versions-tag-older"),
        });
        let label = Label::new("versions-installed", called(&now))
            .detail(about(&now, l.of.since))
            .badge(tag, false);
        let newest_change = (newest != Some(true)).then(|| Change {
            row: "newest".into(),
            what: json!({ "newest": true }),
            title: l
                .of
                .newest
                .as_ref()
                .map_or_else(|| t("versions-tag-newest").to_lowercase(), called),
            secret: false,
        });
        let to_newest = newest_change
            .clone()
            .filter(|_| !self.is_asked("newest"))
            .map(|c| {
                controls::button("versions-newest")
                    .outline()
                    .small()
                    .label(t("versions-newest-button"))
                    .off(self.working.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.begin(c.clone(), cx)))
            });
        let this = cx.entity().downgrade();
        let advice = (newest == Some(false) && !l.rest.stay && self.working.is_none()).then(|| {
            let this = this.clone();
            help::advice(
                "versions-newer",
                t("versions-newer-advice"),
                Some((
                    t("versions-stay-take").into(),
                    Box::new(move |_, cx| {
                        this.update(cx, |v, cx| v.hold("stay", true, cx)).ok();
                    }),
                )),
            )
        });
        let installed = {
            let (this, off) = (this.clone(), self.working.is_some());
            let (id, name, page) = (now.id.clone(), now.name.clone(), l.of.notes.clone());
            menus::context(
                div()
                    .id("versions-installed-row")
                    .child(help::row(label, div().children(to_newest))),
                move |menu, _, _| {
                    let menu = match &newest_change {
                        Some(c) => {
                            menu.item(switch_item(&this, c.clone(), "versions-newest-button", off))
                        }
                        None => menu,
                    };
                    let menu = copy_if(menu, "versions-copy-number", &id);
                    let menu = copy_if(menu, "versions-copy-name", &name);
                    match page.is_empty() {
                        true => menu,
                        false => menus::link_items(menu, &page),
                    }
                },
            )
        };
        let busy = self.working.is_some();
        let hold = |what: &'static str, title, words, on: bool, cx: &mut Context<Self>| {
            help::row(
                Label::new(SharedString::from(format!("versions-{what}")), t(title)).help(t(words)),
                controls::switch(SharedString::from(format!("versions-{what}-switch")))
                    .checked(on)
                    // a change of version says itself whether the game stays on it
                    .off(busy)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.hold(what, *on, cx))),
            )
        };
        let rows = help::rows()
            .child(installed)
            .children(self.asked("newest", window, cx))
            .children(advice)
            .children(self.at_work(cx))
            .children(self.said.clone().map(|e| help::note(e, theme::danger())))
            .child(hold(
                "stay",
                "versions-stay",
                "versions-stay-help",
                l.rest.stay,
                cx,
            ))
            .child(hold(
                "unchecked",
                "versions-unchecked",
                "versions-unchecked-help",
                l.rest.unchecked,
                cx,
            ))
            .children(l.rest.left.filter(|_| self.working.is_none()).map(|b| {
                let text = tf("versions-left", &[("size", size(b).into())]);
                help::plain(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme::text_dim())
                                .child(text),
                        )
                        .child(
                            controls::button("versions-left-delete")
                                .ghost()
                                .small()
                                .label(t("versions-delete"))
                                .on_click(cx.listener(|this, _, _, cx| this.delete(None, cx))),
                        ),
                )
            }));
        help::group(t("versions-now"), rows)
    }

    /// Something is done to the game's files.
    fn at_work(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let switching = self.working.as_deref()? == "switch";
        let words = match switching {
            true => t("versions-working"),
            false => t("versions-working-other"),
        };
        let stop = switching.then(|| {
            controls::button("versions-stop")
                .ghost()
                .small()
                .label(t("versions-stop"))
                .tooltip(t("versions-stop-hint"))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        });
        Some(help::plain(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().text_sm().child(words))
                .children(stop),
        ))
    }

    fn branches(
        &mut self,
        l: &List,
        found: &Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // the branch filter is on the builds alone
        if !l.of.can.branches || found.branch.is_some() {
            return None;
        }
        let on = l.of.now.as_ref().map(|n| n.branch.clone());
        let build_now = l.of.now.as_ref().map_or("", |n| n.id.as_str()).to_string();
        let shown: Vec<Branch> =
            l.of.branches
                .iter()
                .filter(|b| found.branch_shows(b))
                .cloned()
                .collect();
        if found.filtering() && shown.is_empty() {
            return None;
        }
        let (all, more) = match found.filtering() {
            true => (shown, false),
            false => self.some("branches", &shown),
        };
        let mut rows = help::rows();
        if !found.filtering() {
            rows = rows.child(dim(t("versions-branches-about")));
        }
        for b in &all {
            let id = format!("branch-{}", b.name);
            let build = match b.build.as_str() {
                "" => None,
                n if b.about == n => None,
                n => Some(tf("versions-build", &[("id", n.into())])),
            };
            let about = match (b.name.as_str(), b.about.as_str()) {
                ("", "") => t("versions-branch-public-about").to_string(),
                (_, about) => about.to_string(),
            };
            let day = (b.date > 0).then(|| date(b.date as i64));
            let detail: Vec<String> = [Some(about).filter(|a| !a.is_empty()), day, build]
                .into_iter()
                .flatten()
                .collect();
            let is_on = on.as_deref() == Some(b.name.as_str());
            // an older build of its branch isn't what the branch has now
            let whole = is_on && (b.build.is_empty() || build_now == b.build);
            let tag = match (is_on, whole, b.password) {
                (true, true, _) => Some(t("versions-tag-now")),
                (true, false, _) => Some(t("versions-tag-branch")),
                (false, _, true) => Some(t("versions-tag-password")),
                _ => None,
            };
            let label = Label::new(SharedString::from(id.clone()), branch_name(b))
                .detail(detail.join(" · "))
                .badge(tag, whole);
            // GOG's were opened with their password already
            let secret = b.password && self.opened.is_none();
            let what = match &self.opened {
                Some(p) if b.password => json!({ "branch": b.name, "password": p }),
                _ => json!({ "branch": b.name }),
            };
            let change = (!is_on).then(|| Change {
                row: id.clone(),
                what,
                title: branch_name(b),
                secret,
            });
            let button = change.clone().filter(|_| !self.is_asked(&id)).map(|c| {
                self.switch_button(format!("{id}-switch"))
                    .on_click(cx.listener(move |this, _, _, cx| this.begin(c.clone(), cx)))
            });
            let (this, off) = (cx.entity().downgrade(), self.working.is_some());
            let (name, number) = (b.name.clone(), b.build.clone());
            let row = menus::context(
                div()
                    .id(SharedString::from(format!("{id}-row")))
                    .child(help::row(label, div().children(button))),
                move |menu, _, _| {
                    let menu = match &change {
                        Some(c) => menu.item(switch_item(&this, c.clone(), "versions-switch", off)),
                        None => menu,
                    };
                    let menu = copy_if(menu, "versions-copy-branch", &name);
                    copy_if(menu, "versions-copy-number", &number)
                },
            );
            rows = rows.child(row).children(self.asked(&id, window, cx));
        }
        let rows = rows
            .children(more.then(|| self.more("branches", l.of.branches.len(), cx)))
            .children(l.of.hidden.then(|| self.opener(l, window, cx)))
            .children(l.of.problem.clone().map(dim))
            .children(as_of(l.of.as_of));
        Some(help::group(t("versions-branches"), rows))
    }

    /// Where the password goes that has GOG list the branches it opens.
    fn opener(&mut self, l: &List, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        fn open(this: &mut Versions, cx: &mut Context<Versions>) {
            let typed = this.opener.as_ref().map(|s| s.read(cx).value().to_string());
            this.opened = typed.filter(|p| !p.is_empty());
            this.load(cx);
        }
        if self.opener.is_none() {
            let (state, sub) = Self::field(t("versions-password"), true, open, window, cx);
            self.opener = Some(state);
            self._typed.push(sub);
        }
        let wrong = self.opened.is_some() && !l.of.branches.iter().any(|b| b.password);
        let detail = match wrong {
            true => t("versions-hidden-wrong"),
            false => t("versions-hidden-detail"),
        };
        let field = self.opener.clone().map(|f| {
            div()
                .w(px(160.))
                .child(Input::new(&f).small().mask_toggle())
        });
        help::row(
            Label::new("versions-hidden", t("versions-hidden")).detail(detail),
            div().flex().items_center().gap_2().children(field).child(
                controls::button("versions-hidden-show")
                    .outline()
                    .small()
                    .label(t("versions-hidden-show"))
                    .on_click(cx.listener(|this, _, _, cx| open(this, cx))),
            ),
        )
    }

    fn builds(
        &mut self,
        l: &List,
        found: &Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !l.of.can.builds {
            return None;
        }
        let list = l.builds();
        let (all, more) = match found.filtering() {
            true => {
                let shown = list.iter().filter(|(b, _)| found.build_shows(b));
                (shown.cloned().collect::<Vec<_>>(), false)
            }
            false => self.some("builds", &list),
        };
        if found.filtering() && all.is_empty() {
            return None;
        }
        let mut rows = help::rows();
        for (b, kept) in &all {
            rows = rows.children(self.build(b, kept.as_ref(), l, window, cx));
        }
        let title = match l.of.can.lists {
            true => t("versions-builds"),
            false => t("versions-builds-seen"),
        };
        // the one it has isn't one to go back to
        let empty = list.iter().all(|(b, _)| l.is_now(b));
        let said = match (l.of.can.lists, l.of.can.branches) {
            _ if found.filtering() => None,
            (false, false) => Some(t("versions-builds-epic")),
            _ if empty && l.of.problem.is_none() => Some(t("versions-builds-none")),
            _ => None,
        };
        if list.is_empty() && said.is_none() {
            return None;
        }
        let rows = rows
            .children(more.then(|| self.more("builds", list.len(), cx)))
            .children(said.map(dim));
        Some(help::group(title, rows))
    }

    fn build(
        &mut self,
        b: &Build,
        kept: Option<&Kept>,
        l: &List,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let id = row_of(b, kept);
        let on = kept.is_none() && l.is_now(b);
        let tag = match (on, kept) {
            (true, _) => Some(t("versions-tag-now")),
            (false, Some(_)) => Some(t("versions-tag-kept")),
            _ => None,
        };
        let label = Label::new(SharedString::from(id.clone()), called(b))
            .detail(about(b, l.of.since))
            .badge(tag, on);
        // what a kept one takes of the drive
        let takes = kept.map(|k| {
            div()
                .pr_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(size(k.bytes))
        });
        let change = (!on).then(|| Change {
            row: id.clone(),
            what: kept.map_or_else(|| wish(b), |k| json!({ "kept": k.name })),
            title: called(b),
            secret: false,
        });
        let bin = kept.map(|k| {
            let name = k.name.clone();
            controls::button(SharedString::from(format!("{id}-delete")))
                .ghost()
                .small()
                .icon(Icon::new(Lucide::Trash))
                .tooltip(t("versions-kept-delete"))
                .off(self.working.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.ask_to_delete(name.clone(), cx)))
        });
        let button = change.clone().filter(|_| !self.is_asked(&id)).map(|c| {
            self.switch_button(format!("{id}-switch"))
                .on_click(cx.listener(move |this, _, _, cx| this.begin(c.clone(), cx)))
        });
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .children(takes)
            .children(bin)
            .children(button);
        let (this, off) = (cx.entity().downgrade(), self.working.is_some());
        let (number, name) = (b.id.clone(), b.name.clone());
        let kept_name = kept.map(|k| k.name.clone());
        let row = menus::context(
            div()
                .id(SharedString::from(format!("{id}-row")))
                .child(help::row(label, controls)),
            move |menu, _, _| {
                let menu = match &change {
                    Some(c) => menu.item(switch_item(&this, c.clone(), "versions-switch", off)),
                    None => menu,
                };
                let menu = copy_if(menu, "versions-copy-number", &number);
                let menu = copy_if(menu, "versions-copy-name", &name);
                let Some(kept) = kept_name.clone() else {
                    return menu;
                };
                let this = this.clone();
                menu.separator().item(
                    controls::menu_item(Icon::new(Lucide::Trash), t("versions-kept-delete"), true)
                        .disabled(off)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |v, cx| v.ask_to_delete(kept.clone(), cx))
                                .ok();
                        }),
                )
            },
        );
        let mut out = vec![row.into_any_element()];
        out.extend(self.asked(&id, window, cx));
        out.extend(
            kept.filter(|k| self.deleting.as_ref() == Some(&k.name))
                .map(|k| delete_ask(k, cx)),
        );
        out
    }

    /// Any build, by its manifests' numbers.
    fn other(
        &mut self,
        l: &List,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !l.of.can.manifests || l.of.depots.is_empty() {
            return None;
        }
        let mut depots = l.of.depots.clone();
        // the game's own, the largest first: what changes most is there
        depots.sort_by_key(|d| (d.dlc.is_some(), std::cmp::Reverse(d.bytes)));
        let (some, more) = self.some("depots", &depots);
        let mut rows = help::rows().child(dim(t("versions-other-about")));
        for d in &some {
            rows = rows.child(self.depot(d, window, cx));
        }
        let texts: Vec<(u64, String)> = self
            .manifests
            .iter()
            .map(|(d, s)| (*d, s.read(cx).value().to_string()))
            .collect();
        let typed = typed(&texts);
        let wrong = typed.as_ref().err().map(|d| {
            let text = tf("versions-manifest-none", &[("id", d.to_string().into())]);
            help::note(text, theme::danger())
        });
        let what = typed.ok().flatten();
        let page = l.of.notes.clone();
        let foot = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .children((!page.is_empty()).then(|| {
                controls::button("versions-notes")
                    .ml(px(-8.))
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::ExternalLink))
                    .label(t("versions-other-notes"))
                    .on_click(move |_, _, _| crate::pages::open(&page))
            }))
            .child(div().flex_1())
            .child(
                self.switch_button("versions-parts-switch".into())
                    .off(what.is_none() || self.working.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(what) = what.clone() {
                            let title = t("versions-other").to_lowercase();
                            this.ask("parts".into(), what, title, false, cx);
                        }
                    })),
            );
        let rows = rows
            .children(more.then(|| self.more("depots", depots.len(), cx)))
            .children(wrong)
            .child(help::plain(foot))
            .children(self.asked("parts", window, cx));
        Some(help::group(t("versions-other"), rows))
    }

    /// The updates the game had, each with the page that has its manifests.
    fn past(&mut self, l: &List, found: &Found, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !l.of.can.manifests || self.updates.as_ref().is_some_and(|u| u.is_empty()) {
            return None;
        }
        // the branch filter is on the builds alone
        if found.filtering() && (found.branch.is_some() || !self.updates_match(found)) {
            return None;
        }
        let rows = self.updates.clone().map(|all| {
            let (some, more) = match found.filtering() {
                true => {
                    let shown = all.iter().filter(|u| found.update_shows(u));
                    (shown.cloned().collect::<Vec<_>>(), false)
                }
                false => self.some("updates", &all),
            };
            help::rows()
                .children((!found.filtering()).then(|| dim(t("versions-updates-about"))))
                .children(some.iter().map(|u| update_row(u, l)))
                .children(more.then(|| self.more("updates", all.len(), cx)))
                .into_any_element()
        });
        let bones = || {
            let widths = [120., 130., 110.];
            help::rows()
                .children(widths.map(|w| row_bone(w, true)))
                .into_any_element()
        };
        Some(help::group(
            t("versions-updates"),
            fade::swap("versions-updates", rows, bones),
        ))
    }

    fn updates_match(&self, found: &Found) -> bool {
        let all = self.updates.iter().flatten();
        all.into_iter().any(|u| found.update_shows(u))
    }

    /// The search box, the branch filter beside it and the chips of what's in use. `None` while
    /// there's little to look through.
    fn finding(
        &mut self,
        l: &List,
        found: &Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let builds = l.builds();
        let many = l.of.branches.len() + builds.len() + self.updates.iter().flatten().count();
        if many <= SEARCHED && !found.filtering() {
            return None;
        }
        if self.search.is_none() {
            let (state, sub) = Self::field(t("versions-search"), false, |_, _| {}, window, cx);
            self.search = Some(state);
            self._typed.push(sub);
        }
        let branches = branches_of(&builds);
        let pick = (branches.len() > 1).then(|| {
            let this = cx.entity().downgrade();
            let now = found.branch.clone();
            controls::button("versions-branch-only")
                .outline()
                .small()
                .label(match &now {
                    None => t("versions-branch-any").to_string(),
                    Some(b) => shown_branch(b),
                })
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let item = |words: String, of: Option<String>| {
                        let (this, on) = (this.clone(), of == now);
                        controls::menu_choice(words, on).on_click(move |_, _, cx| {
                            let of = of.clone();
                            this.update(cx, |v, cx| {
                                v.branch_only = of;
                                cx.notify();
                            })
                            .ok();
                        })
                    };
                    menu = menu.item(item(t("versions-branch-any").into(), None));
                    for b in &branches {
                        menu = menu.item(item(shown_branch(b), Some(b.clone())));
                    }
                    menu
                })
        });
        let search = self.search.as_ref().map(|s| {
            div().flex_1().min_w_0().child(
                Input::new(s)
                    .small()
                    .prefix(
                        Icon::new(IconName::Search)
                            .size(px(14.))
                            .text_color(theme::text_dim()),
                    )
                    .cleanable(true),
            )
        });
        let this = cx.entity().downgrade();
        let chip = found.branch.as_ref().map(|b| {
            let this = this.clone();
            sift::InUse::new(shown_branch(b), move |_, cx| {
                this.update(cx, |v, cx| v.show_all(cx)).ok();
            })
        });
        let chips = sift::bar(
            "versions-in-use",
            chip.into_iter().collect(),
            move |_, cx| {
                this.update(cx, |v, cx| v.show_all(cx)).ok();
            },
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .children(search)
                        .children(pick),
                )
                .children(chips)
                .into_any_element(),
        )
    }

    /// Said when the search leaves nothing, with the way back.
    fn nothing(&self, l: &List, found: &Found, cx: &mut Context<Self>) -> Option<AnyElement> {
        let updates = self.updates.as_deref().unwrap_or_default();
        if !found.filtering() || found.leaves(l, updates) {
            return None;
        }
        Some(
            help::card()
                .child(
                    help::rows().child(help::plain(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(theme::text_soft())
                                    .child(found.nothing()),
                            )
                            .child(
                                controls::button("versions-search-clear")
                                    .ghost()
                                    .small()
                                    .label(t("versions-search-clear"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(s) = &this.search {
                                            s.update(cx, |s, cx| s.set_value("", window, cx));
                                        }
                                        this.show_all(cx);
                                    })),
                            ),
                    )),
                )
                .into_any_element(),
        )
    }

    fn depot(&mut self, d: &Depot, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Entry::Vacant(place) = self.manifests.entry(d.id) {
            let (state, sub) = Self::field(t("versions-manifest"), false, |_, _| {}, window, cx);
            place.insert(state);
            self._typed.push(sub);
        }
        let dlc = d
            .dlc
            .map(|id| tf("versions-depot-dlc", &[("id", id.to_string().into())]));
        let bytes = (d.bytes > 0).then(|| size(d.bytes));
        let detail: Vec<String> = [dlc, bytes].into_iter().flatten().collect();
        let page = d.page.clone();
        let field = self
            .manifests
            .get(&d.id)
            .map(|f| menus::text_box(Input::new(f).small()).w(px(230.)));
        let (number, manifest, link) = (d.id.to_string(), d.manifest.clone(), d.page.clone());
        let row = help::row(
            Label::new(
                SharedString::from(format!("depot-{}", d.id)),
                tf("versions-depot", &[("id", d.id.to_string().into())]),
            )
            .detail(detail.join(" · ")),
            div().flex().items_center().gap_1().children(field).child(
                controls::button(SharedString::from(format!("depot-{}-page", d.id)))
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::ExternalLink))
                    .tooltip(t("versions-depot-page"))
                    .on_click(move |_, _, _| crate::pages::open(&page)),
            ),
        );
        menus::context(
            div()
                .id(ElementId::NamedInteger("depot-row".into(), d.id))
                .child(row),
            move |menu, _, _| {
                let menu = copy_if(menu, "versions-copy-depot", &number);
                let menu = copy_if(menu, "versions-copy-manifest", &manifest);
                match link.is_empty() {
                    true => menu,
                    false => menus::link_items(menu, &link),
                }
            },
        )
        .into_any_element()
    }

    /// The part of a long list that shows, and whether there's more of it.
    fn some<T: Clone>(&self, which: &'static str, all: &[T]) -> (Vec<T>, bool) {
        // one more is as long as the line that says so
        let whole = all.len() <= FIRST + 1 || self.whole.contains(which);
        let n = if whole { all.len() } else { FIRST };
        (all[..n].to_vec(), !whole)
    }

    fn more(&self, which: &'static str, count: usize, cx: &mut Context<Self>) -> AnyElement {
        help::plain(
            controls::button(SharedString::from(format!("versions-all-{which}")))
                // its words begin where the rows' do
                .ml(px(-8.))
                .ghost()
                .small()
                .label(tf("versions-all", &[("count", count.into())]))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.whole.insert(which);
                    cx.notify();
                })),
        )
    }
}

/// A past update: its day and its number, and its page.
fn update_row(u: &Update, l: &List) -> AnyElement {
    let is = |b: &Option<Build>| b.as_ref().is_some_and(|b| b.id == u.id);
    let on = is(&l.of.now);
    let tag = match (on, is(&l.of.newest)) {
        (true, _) => Some(t("versions-tag-now")),
        (false, true) => Some(t("versions-tag-newest")),
        _ => None,
    };
    let number = tf("versions-build", &[("id", u.id.as_str().into())]);
    let (title, detail) = match u.date {
        0 => (number, String::new()),
        at => (date(at as i64), number),
    };
    let page = u.page.clone();
    let (link, build) = (u.page.clone(), u.id.clone());
    let row = help::row(
        Label::new(SharedString::from(format!("update-{}", u.id)), title)
            .detail(detail)
            .badge(tag, on),
        controls::button(SharedString::from(format!("update-{}-page", u.id)))
            .ghost()
            .small()
            .icon(Icon::new(Lucide::ExternalLink))
            .tooltip(t("versions-depot-page"))
            .on_click(move |_, _, _| crate::pages::open(&page)),
    );
    menus::context(
        div()
            .id(SharedString::from(format!("update-{}-row", u.id)))
            .child(row),
        move |menu, _, _| {
            let menu = copy_if(menu, "versions-copy-number", &build);
            match link.is_empty() {
                true => menu,
                false => menus::link_items(menu, &link),
            }
        },
    )
    .into_any_element()
}

/// A branch as it's called where one is picked.
fn shown_branch(name: &str) -> String {
    match name {
        "" => t("versions-branch-public").into(),
        n => n.to_string(),
    }
}

/// "Switch" in a row's menu: the same as its button.
fn switch_item(
    this: &WeakEntity<Versions>,
    change: Change,
    words: &'static str,
    off: bool,
) -> PopupMenuItem {
    let this = this.clone();
    controls::menu_item(Icon::new(Lucide::ArrowRightLeft), t(words), false)
        .disabled(off)
        .on_click(move |_, _, cx| {
            let change = change.clone();
            this.update(cx, |v, cx| v.begin(change, cx)).ok();
        })
}

/// "Copy …" when there's something to copy.
fn copy_if(menu: PopupMenu, words: &'static str, text: &str) -> PopupMenu {
    match text.is_empty() {
        true => menu,
        false => menu.item(menus::copy_item(t(words), text.to_string())),
    }
}

/// When a store's list was brought up to date, when that's more than a day ago.
fn as_of(at: u64) -> Option<AnyElement> {
    let old = at > 0 && crate::notices::now().saturating_sub(at) > 86_400;
    old.then(|| {
        let day = date(at as i64);
        dim(tf("versions-as-of", &[("date", day.into())]))
    })
}

/// "Delete it?", under a kept version.
fn delete_ask(k: &Kept, cx: &mut Context<Versions>) -> AnyElement {
    let name = k.name.clone();
    help::question(
        tf("versions-kept-ask", &[("build", called(&k.build).into())]),
        controls::button("versions-kept-no")
            .label(t("versions-cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.deleting = None;
                cx.notify();
            })),
        controls::button("versions-kept-yes")
            .label(t("versions-delete"))
            .on_click(cx.listener(move |this, _, _, cx| this.delete(Some(name.clone()), cx))),
    )
}

impl Render for Versions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.list.clone().map(|l| match l {
            Err(e) => column()
                .child(help::card().child(help::rows().child(help::note(e, theme::danger()))))
                .into_any_element(),
            Ok(l) => match &l.rest.unsupported {
                Some(why) => column()
                    .child(help::card().child(help::rows().child(dim(none(why)))))
                    .into_any_element(),
                None => {
                    let found = Found {
                        query: self.query(cx),
                        branch: self.branch_only.clone(),
                    };
                    column()
                        .child(self.now(&l, window, cx))
                        .children(self.finding(&l, &found, window, cx))
                        .children(self.branches(&l, &found, window, cx))
                        .children(self.builds(&l, &found, window, cx))
                        .children(self.nothing(&l, &found, cx))
                        .children(self.other(&l, window, cx))
                        .children(self.past(&l, &found, cx))
                        .into_any_element()
                }
            },
        });
        fade::swap("versions-body", body, waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(id: &str, name: &str) -> Build {
        Build {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_build_goes_by_its_name_or_its_number() {
        assert_eq!(called(&build("7415221", "")), "Build 7415221");
        assert_eq!(called(&build("58", "2.1 beta")), "2.1 beta");
        assert_eq!(called(&build("++Prime-CL-5", "")), "++Prime-CL-5");
        assert_eq!(called(&Build::default()), t("versions-build-unnamed"));
        let b = Build {
            date: 1_730_802_675,
            branch: "beta".into(),
            ..build("58", "2.1 beta")
        };
        let said = about(&b, false);
        assert!(said.contains("58") && said.contains(" · beta · "), "{said}");
        assert_eq!(about(&build("58", ""), false), "");
    }

    #[test]
    fn a_branch_with_no_match_says_so() {
        let l = List::read(json!({
            "game": "Portal", "store": "steam",
            "branches": [{ "name": "" }, { "name": "beta" }],
            "builds": [{ "id": "7", "branch": "" }, { "id": "8", "branch": "beta" }],
            "can": { "builds": true, "branches": true },
        }))
        .unwrap();
        let found = |query: &str, branch: Option<&str>| Found {
            query: query.into(),
            branch: branch.map(Into::into),
        };
        assert!(found("7", None).leaves(&l, &[]));
        assert!(found("beta", None).leaves(&l, &[]));
        assert!(found("", Some("beta")).leaves(&l, &[]));
        // what matches is on the other branch, or is a branch: neither shows
        assert!(!found("7", Some("beta")).leaves(&l, &[]));
        assert!(!found("public", Some("beta")).leaves(&l, &[]));
        let said = found("7", Some("beta")).nothing();
        assert!(said.contains("beta") && said.contains("“7”"), "{said}");
        // no empty quotes
        assert!(!found("", Some("beta")).nothing().contains('“'));
    }

    #[test]
    fn each_build_has_a_row_of_its_own() {
        let part = |m: &str| Build {
            parts: [(1, m.to_string())].into(),
            ..Default::default()
        };
        let beta = Build {
            branch: "beta".into(),
            ..build("5", "")
        };
        let rows: BTreeSet<_> = [build("5", ""), beta, part("a"), part("b")]
            .iter()
            .map(|b| row_of(b, None))
            .collect();
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn what_was_typed_for_each_depot() {
        let m = "9024089880317800404";
        let none: &[(u64, String)] = &[(1, String::new()), (2, "  ".into())];
        assert_eq!(typed(none), Ok(None));
        let two = [
            (1, m.to_string()),
            (2, format!("https://steamdb.info/depot/3/manifests/#{m}")),
        ];
        let lines = format!("depot 1 {m}\ndepot 3 {m}");
        assert_eq!(typed(&two), Ok(Some(json!({ "manifest": lines }))));
        assert_eq!(typed(&[(2, "from May".into())]), Err(2));
    }

    #[test]
    fn a_build_without_a_number_is_asked_for_by_its_manifests() {
        assert_eq!(wish(&build("5", "x")), json!({ "build": "5" }));
        let b = Build {
            parts: [(1, "9024089880317800404".to_string())].into(),
            ..Default::default()
        };
        let line = "depot 1 9024089880317800404";
        assert_eq!(wish(&b), json!({ "manifest": line }));
        // as the engine reads it
        assert_eq!(pasted(line).unwrap().depot, Some(1));
    }

    #[test]
    fn a_kept_build_is_listed_once() {
        let l = List::read(json!({
            "game": "Portal", "store": "steam", "stay": true,
            "kept": [{ "name": "v1", "build": { "id": "3", "parts": { "10": "c" } }, "bytes": 5 }],
            "now": { "id": "2", "parts": { "10": "b" } },
            "builds": [{ "id": "2", "parts": { "10": "b" } }, { "id": "3", "parts": { "10": "c" } }],
            "can": { "builds": true },
        }))
        .unwrap();
        let all = l.builds();
        let ids: Vec<_> = all
            .iter()
            .map(|(b, k)| (b.id.as_str(), k.is_some()))
            .collect();
        assert_eq!(ids, [("3", true), ("2", false)]);
        assert!(l.is_now(&all[1].0) && !l.is_now(&all[0].0));
        assert!(l.rest.stay && l.rest.unsupported.is_none());
    }

    #[test]
    fn the_search_and_the_branch_narrow_the_lists() {
        let found = |query: &str, branch: Option<&str>| Found {
            query: query.into(),
            branch: branch.map(Into::into),
        };
        let b = Build {
            branch: "beta".into(),
            date: 1_730_802_675,
            ..build("58", "2.1 hotfix")
        };
        assert!(found("", None).build_shows(&b) && !found("", None).filtering());
        assert!(found("HOTFIX 58", None).build_shows(&b));
        assert!(found("beta", Some("beta")).build_shows(&b));
        assert!(!found("", Some("")).build_shows(&b));
        assert!(!found("59", None).build_shows(&b));
        let branch = Branch {
            about: "Old engine".into(),
            ..Default::default()
        };
        assert!(found("public engine", None).branch_shows(&branch));
        let u = Update {
            id: "777".into(),
            date: 0,
            page: String::new(),
        };
        assert!(found("77", None).update_shows(&u) && !found("x", None).update_shows(&u));
        let all = [(b, None), (build("1", ""), None)];
        assert_eq!(branches_of(&all), ["", "beta"]);
    }

    #[test]
    fn what_a_change_downloads() {
        let p = |download, files, most| {
            super::download(&Plan {
                download,
                files,
                most,
                ..Default::default()
            })
        };
        assert_eq!(p(Some(0), Some(0), None), t("versions-ask-download-none"));
        assert!(p(Some(5 << 30), Some(1), None).contains("1 file."));
        assert!(p(None, None, Some(5 << 30)).contains("at most"));
        assert_eq!(p(None, None, None), t("versions-ask-download-unknown"));
    }
}
