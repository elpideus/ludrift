//! A game's versions, in its settings: which build it's on, the others there are (its branches, older
//! builds, any by its number), and what is held: the version it stays on, and its files
//! (`versions.list`, `versions.updates`, `versions.plan`, `versions.switch`, `versions.hold`,
//! `versions.delete`).

use crate::controls::{self, Off as _};
use crate::data::{self, date, size};
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Subscription,
    Window, div, prelude::*, px,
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
    match b.name.as_str() {
        "" => t("versions-branch-public").into(),
        n => n.to_string(),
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
        "twintail" => t("versions-none-twintail").into(),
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
        let to_newest = (newest != Some(true) && !self.is_asked("newest")).then(|| {
            controls::button("versions-newest")
                .outline()
                .small()
                .label(t("versions-newest-button"))
                .off(self.working.is_some())
                .on_click(cx.listener({
                    let title =
                        l.of.newest
                            .as_ref()
                            .map_or_else(|| t("versions-tag-newest").to_lowercase(), called);
                    move |this, _, _, cx| {
                        let what = json!({ "newest": true });
                        this.ask("newest".into(), what, title.clone(), false, cx);
                    }
                }))
        });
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
            .child(help::row(label, div().children(to_newest)))
            .children(self.asked("newest", window, cx))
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !l.of.can.branches {
            return None;
        }
        let on = l.of.now.as_ref().map(|n| n.branch.clone());
        let build_now = l.of.now.as_ref().map_or("", |n| n.id.as_str()).to_string();
        let (all, more) = self.some("branches", &l.of.branches);
        let mut rows = help::rows();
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
            let (row, name) = (id.clone(), b.name.clone());
            let title = branch_name(b);
            let what = match &self.opened {
                Some(p) if b.password => json!({ "branch": name, "password": p }),
                _ => json!({ "branch": name }),
            };
            let button = (!is_on && !self.is_asked(&id)).then(|| {
                self.switch_button(format!("{id}-switch"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.secret = None;
                        this.ask(row.clone(), what.clone(), title.clone(), secret, cx)
                    }))
            });
            rows = rows
                .child(help::row(label, div().children(button)))
                .children(self.asked(&id, window, cx));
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !l.of.can.builds {
            return None;
        }
        let list = l.builds();
        let (all, more) = self.some("builds", &list);
        let mut rows = help::rows();
        for (n, (b, kept)) in all.iter().enumerate() {
            rows = rows.children(self.build(n, b, kept.as_ref(), l, window, cx));
        }
        let title = match l.of.can.lists {
            true => t("versions-builds"),
            false => t("versions-builds-seen"),
        };
        // the one it has isn't one to go back to
        let empty = list.iter().all(|(b, _)| l.is_now(b));
        let said = match (l.of.can.lists, l.of.can.branches) {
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
        n: usize,
        b: &Build,
        kept: Option<&Kept>,
        l: &List,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let id = match kept {
            Some(k) => format!("kept-{}", k.name),
            None => format!("build-{n}-{}", b.id),
        };
        let on = kept.is_none() && l.is_now(b);
        let tag = match (on, kept) {
            (true, _) => Some(t("versions-tag-now")),
            (false, Some(_)) => Some(t("versions-tag-kept")),
            _ => None,
        };
        let mut detail = about(b, l.of.since);
        if let Some(k) = kept {
            let takes = tf("versions-kept-size", &[("size", size(k.bytes).into())]);
            detail = match detail.is_empty() {
                true => takes,
                false => format!("{detail} · {takes}"),
            };
        }
        let label = Label::new(SharedString::from(id.clone()), called(b))
            .detail(detail)
            .badge(tag, on);
        let what = kept.map_or_else(|| wish(b), |k| json!({ "kept": k.name }));
        let (row, title) = (id.clone(), called(b));
        let bin = kept.map(|k| {
            let name = k.name.clone();
            controls::button(SharedString::from(format!("{id}-delete")))
                .ghost()
                .small()
                .icon(Icon::new(Lucide::Trash))
                .tooltip(t("versions-kept-delete"))
                .off(self.working.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.asking = None;
                    this.deleting = Some(name.clone());
                    cx.notify();
                }))
        });
        let button = (!on && !self.is_asked(&id)).then(|| {
            self.switch_button(format!("{id}-switch"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask(row.clone(), what.clone(), title.clone(), false, cx)
                }))
        });
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .children(bin)
            .children(button);
        let mut out = vec![help::row(label, controls)];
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
    fn past(&mut self, l: &List, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !l.of.can.manifests || self.updates.as_ref().is_some_and(|u| u.is_empty()) {
            return None;
        }
        let rows = self.updates.clone().map(|all| {
            let (some, more) = self.some("updates", &all);
            help::rows()
                .child(dim(t("versions-updates-about")))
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
            .map(|f| div().w(px(230.)).child(Input::new(f).small()));
        help::row(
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
        )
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
    help::row(
        Label::new(SharedString::from(format!("update-{}", u.id)), title)
            .detail(detail)
            .badge(tag, on),
        controls::button(SharedString::from(format!("update-{}-page", u.id)))
            .ghost()
            .small()
            .icon(Icon::new(Lucide::ExternalLink))
            .tooltip(t("versions-depot-page"))
            .on_click(move |_, _, _| crate::pages::open(&page)),
    )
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
    let text = tf("versions-kept-ask", &[("build", called(&k.build).into())]);
    div()
        .mx_3()
        .mb_3()
        .p_3()
        .rounded_md()
        .bg(theme::control())
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().text_sm().child(text))
        .child(
            controls::button("versions-kept-no")
                .ghost()
                .small()
                .label(t("versions-cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.deleting = None;
                    cx.notify();
                })),
        )
        .child(
            controls::button("versions-kept-yes")
                .danger()
                .small()
                .label(t("versions-delete"))
                .on_click(cx.listener(move |this, _, _, cx| this.delete(Some(name.clone()), cx))),
        )
        .into_any_element()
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
                None => column()
                    .child(self.now(&l, window, cx))
                    .children(self.branches(&l, window, cx))
                    .children(self.builds(&l, window, cx))
                    .children(self.other(&l, window, cx))
                    .children(self.past(&l, cx))
                    .into_any_element(),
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
