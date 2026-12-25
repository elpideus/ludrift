//! Redeeming a code for a game (`codes.redeem`): a dialog that asks for the code and whose it is.
//! Its shape tells most stores' codes apart, so a pasted one picks its store. Steam's is redeemed in
//! Ludrift; GOG's and Epic's on their own page, which opens with the code filled in.
//!
//! The dialog can be closed while a store is asked: it's kept, and shows how far it is when it's
//! opened again. What came of the code is told by a notification then.

use crate::controls::{self, Off as _};
use crate::data::{self, store_label};
use crate::downloads::error_line;
use crate::goto::{self, Goto};
use crate::i18n::{t, tf};
use crate::panels::{modal, radio};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, DismissEvent, Entity, EventEmitter, IntoElement,
    ParentElement, Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use ludrift_core::{Engine, Notification, Redeems, codes};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// A store whose codes can be redeemed (`codes.stores`).
#[derive(Clone, Debug, Deserialize)]
pub struct CodeStore {
    pub store: String,
    pub redeems: Redeems,
    #[serde(default)]
    pub signed_out: bool,
}

/// What came of a code (`codes.redeem`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Outcome {
    pub store: String,
    /// What it gave, as the store calls it.
    pub items: Vec<String>,
    /// The store's page that redeems it.
    pub page: Option<String>,
    pub wallet: bool,
    pub unsure: bool,
    pub games: Vec<Brought>,
}

/// A game it brought to the library.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Brought {
    pub id: i64,
    pub name: String,
}

impl Outcome {
    /// What it says first.
    fn words(&self) -> String {
        let store = [("store", store_label(&self.store).into())];
        if self.wallet {
            return tf("redeem-wallet", &store);
        }
        if self.page.is_some() {
            return tf("redeem-page-open", &store);
        }
        if self.unsure {
            return tf("redeem-unsure", &store);
        }
        let mut names: Vec<&str> = self.items.iter().map(String::as_str).collect();
        if names.is_empty() {
            names = self.games.iter().map(|g| g.name.as_str()).collect();
        }
        let [store] = store;
        match names.is_empty() {
            true => tf("redeem-added-unnamed", &[store]),
            false => tf(
                "redeem-added",
                &[store, ("items", names.join(", ").as_str().into())],
            ),
        }
    }

    /// The code was taken.
    fn taken(&self) -> bool {
        self.page.is_none() && !self.unsure
    }
}

/// How far it is.
#[derive(Clone, Debug, Default, PartialEq)]
enum Step {
    /// It asks for the code.
    #[default]
    Ask,
    /// The store is asked.
    Asking,
    /// This came of it.
    Told(Outcome),
}

/// The game to show after it (its id).
pub struct ShowGame(pub i64);
/// The stores are to be asked for new games.
pub struct ReloadGames;
/// The store answered: what to say, if the dialog is closed.
pub struct Answered(pub Notification);

/// The dialog.
pub struct Redeem {
    engine: Arc<Engine>,
    stores: Vec<CodeStore>,
    /// The store picked.
    store: Option<String>,
    /// It was picked with a click: the code's shape no longer does.
    by_hand: bool,
    code: Entity<InputState>,
    step: Step,
    error: Option<String>,
    /// Opens a page in the browser.
    browse: fn(&str),
    /// Its stores are pretend ones ([`Redeem::rehearse`]).
    pretend: bool,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for Redeem {}
impl EventEmitter<ShowGame> for Redeem {}
impl EventEmitter<ReloadGames> for Redeem {}
impl EventEmitter<Answered> for Redeem {}

/// A code for a store Ludrift knows, not just any text: what's on the clipboard may be anything.
fn is_code(text: &str) -> Option<String> {
    codes::tidy(text).filter(|c| codes::store_of(c).is_some())
}

/// What a store's codes look like.
fn example(store: &str) -> &'static str {
    match store {
        "steam" => "AAAAA-BBBBB-CCCCC",
        "epic" => "AAAAA-BBBBB-CCCCC-DDDDD",
        _ => "AAAAABBBBBCCCCCDDD",
    }
}

impl Redeem {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Redeem {
        let copied = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .and_then(|t| is_code(&t));
        let code = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder(example("steam"));
            match copied {
                Some(code) => state.default_value(code),
                None => state,
            }
        });
        code.update(cx, |c, cx| c.focus(window, cx));
        let typed = cx.subscribe_in(&code, window, |this, _, e: &InputEvent, window, cx| {
            match e {
                InputEvent::PressEnter { .. } => this.go(cx),
                InputEvent::Change => {
                    this.error = None;
                    this.pick_by_shape(window, cx);
                }
                _ => return,
            }
            cx.notify();
        });
        let mut dialog = Redeem {
            engine,
            stores: Vec::new(),
            store: None,
            by_hand: false,
            code,
            step: Step::Ask,
            error: None,
            browse: crate::pages::open,
            pretend: false,
            _typed: typed,
        };
        dialog.ask_stores(window, cx);
        dialog
    }

    /// Which stores take codes, and who is signed in.
    fn ask_stores(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let there = window.window_handle();
        data::call(
            &self.engine,
            "codes.stores",
            Value::Null,
            cx,
            move |_: &mut Redeem, r: Result<Vec<CodeStore>, String>, cx| {
                // the field's example is set with the window at hand
                let this = cx.entity();
                cx.defer(move |cx| {
                    there
                        .update(cx, |_, window, cx| {
                            this.update(cx, |this, cx| this.has(r, window, cx))
                        })
                        .ok();
                });
            },
        );
    }

    fn has(
        &mut self,
        stores: Result<Vec<CodeStore>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match stores {
            _ if self.pretend => return,
            Ok(stores) => self.stores = stores,
            Err(why) => self.error = Some(why),
        }
        if self.store.is_none() {
            let first = self.stores.first().map(|s| s.store.clone());
            self.pick(first, window, cx);
            self.pick_by_shape(window, cx);
        }
        cx.notify();
    }

    fn pick(&mut self, store: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.store == store {
            return;
        }
        if let Some(store) = &store {
            let example = example(store);
            self.code
                .update(cx, |c, cx| c.set_placeholder(example, window, cx));
        }
        self.store = store;
        self.error = None;
    }

    /// Picks the store the code looks like, unless one was picked by hand.
    fn pick_by_shape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.by_hand {
            return;
        }
        let shape = codes::tidy(&self.code.read(cx).value()).and_then(|c| codes::store_of(&c));
        if let Some(store) = shape.filter(|id| self.stores.iter().any(|s| s.store == *id)) {
            self.pick(Some(store.into()), window, cx);
        }
    }

    fn picked(&self) -> Option<&CodeStore> {
        let id = self.store.as_ref()?;
        self.stores.iter().find(|s| s.store == *id)
    }

    /// A store is being asked: closed, the dialog is kept.
    pub fn asking(&self) -> bool {
        self.step == Step::Asking
    }

    /// Redeems it.
    fn go(&mut self, cx: &mut Context<Self>) {
        let typed = self.code.read(cx).value().to_string();
        let Some(store) = self.picked().cloned() else {
            return;
        };
        let needs = store.redeems == Redeems::Here && store.signed_out;
        if self.step != Step::Ask || typed.trim().is_empty() || needs {
            return;
        }
        let Some(code) = codes::tidy(&typed) else {
            self.error = Some(t("redeem-not-a-code").into());
            cx.notify();
            return;
        };
        self.step = Step::Asking;
        self.error = None;
        data::call(
            &self.engine,
            "codes.redeem",
            json!({ "code": code, "store": store.store }),
            cx,
            |this: &mut Redeem, r: Result<Outcome, String>, cx| this.told(r, cx),
        );
        cx.notify();
    }

    fn told(&mut self, answer: Result<Outcome, String>, cx: &mut Context<Self>) {
        let mut note = Notification::default();
        match answer {
            Ok(o) => {
                note.title = t("redeem-title").into();
                note.body = o.words();
                note.game = o.games.first().map(|g| format!("#{}", g.id));
                // money is asked about first
                if let Some(page) = o.page.as_ref().filter(|_| !o.wallet) {
                    (self.browse)(page);
                }
                self.step = Step::Told(o);
            }
            Err(why) => {
                note.title = t("redeem-failed").into();
                note.body = why.clone();
                self.error = Some(why);
                self.step = Step::Ask;
            }
        }
        cx.emit(Answered(note));
        cx.notify();
    }

    /// Asks for another code.
    fn another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Ask;
        self.error = None;
        self.by_hand = false;
        self.code.update(cx, |c, cx| {
            c.set_value("", window, cx);
            c.focus(window, cx);
        });
        cx.notify();
    }

    // ---- what it shows ----

    /// The stores, one to pick.
    fn stores_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let one = |s: &CodeStore| {
            let on = self.store.as_ref() == Some(&s.store);
            let id = s.store.clone();
            div()
                .id(SharedString::from(format!("redeem-{id}")))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(theme::card())
                .border_1()
                .border_color(if on { theme::accent() } else { theme::edge() })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(theme::hover())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.by_hand = true;
                    this.pick(Some(id.clone()), window, cx);
                    this.code.update(cx, |c, cx| c.focus(window, cx));
                    cx.notify();
                }))
                .child(radio(on))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child(store_label(&s.store)))
                        .child(dim(match s.redeems {
                            Redeems::Here => t("redeem-here"),
                            Redeems::Page => t("redeem-page"),
                        })),
                )
        };
        div()
            .flex()
            .gap_2()
            .children(self.stores.iter().map(one))
            .into_any_element()
    }

    /// What happens with the code, or what's missing for it.
    fn about(&self) -> Option<AnyElement> {
        let s = self.picked()?;
        let store = [("store", store_label(&s.store).into())];
        let (words, sign_in) = match (s.redeems, s.signed_out) {
            (Redeems::Here, true) => (tf("redeem-signed-out", &store), true),
            (Redeems::Here, false) => (tf("redeem-about-here", &store), false),
            (Redeems::Page, _) => (tf("redeem-about-page", &store), false),
        };
        let unseen = (s.redeems == Redeems::Page && s.signed_out)
            .then(|| tf("redeem-signed-out-page", &store));
        let button = || goto::button("redeem-sign-in", Goto::Stores).into_any_element();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(match sign_in {
                    true => beside(dim(words), button()),
                    false => dim(words),
                })
                .children(unseen.map(|words| beside(dim(words), button())))
                .into_any_element(),
        )
    }

    fn ask(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = vec![
            dim(t("redeem-from")),
            self.stores_line(cx),
            Input::new(&self.code).cleanable(true).into_any_element(),
        ];
        body.extend(self.about());
        body.extend(error_line(self.error.as_ref()));
        body
    }

    fn told_lines(&self, o: &Outcome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (icon, colour) = match (o.taken(), o.unsure) {
            (true, _) => (Icon::new(Lucide::BadgeCheck), theme::accent()),
            (_, true) => (Icon::new(Lucide::TriangleAlert), theme::warning()),
            _ => (Icon::new(Lucide::ExternalLink), theme::text_soft()),
        };
        let mut lines = vec![
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .pt(px(2.))
                        .text_color(colour)
                        .child(icon.size(px(16.))),
                )
                .child(div().flex_1().min_w_0().text_sm().child(o.words()))
                .into_any_element(),
        ];
        if o.taken() && o.games.is_empty() {
            lines.push(dim(t("redeem-not-here-yet")));
        }
        // one game has the button below
        if o.games.len() > 1 {
            lines.extend(o.games.iter().map(|g| {
                let id = g.id;
                let show = controls::button(("redeem-show", id as u64))
                    .small()
                    .label(t("redeem-show"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ShowGame(id));
                        cx.emit(DismissEvent);
                    }));
                let name = controls::line(("redeem-game", id as u64), g.name.clone()).text_sm();
                beside(name.into_any_element(), show.into_any_element())
            }));
        }
        lines
    }

    fn buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = div().flex().items_center().gap_2();
        let gap = || div().flex_1();
        let close = |label: &'static str| {
            controls::button("redeem-close")
                .ghost()
                .label(label)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
        };
        let another = || {
            controls::button("redeem-another")
                .ghost()
                .label(t("redeem-another"))
                .on_click(cx.listener(|this, _, window, cx| this.another(window, cx)))
        };
        let reload = |main: bool| {
            controls::button("redeem-reload")
                .map(|b| if main { b.primary() } else { b.ghost() })
                .icon(IconName::RefreshCw)
                .label(t("redeem-reload"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ReloadGames);
                    cx.emit(DismissEvent);
                }))
        };
        let row = match &self.step {
            Step::Ask => {
                let s = self.picked();
                let label: SharedString = match s {
                    Some(s) if s.redeems == Redeems::Page => tf(
                        "redeem-open-page",
                        &[("store", store_label(&s.store).into())],
                    )
                    .into(),
                    _ => t("redeem-go").into(),
                };
                let needs = s.is_none_or(|s| s.redeems == Redeems::Here && s.signed_out);
                let empty = self.code.read(cx).value().trim().is_empty();
                row.child(gap()).child(close(t("redeem-cancel"))).child(
                    controls::button("redeem-go")
                        .primary()
                        .label(label)
                        .off(needs || empty)
                        .on_click(cx.listener(|this, _, _, cx| this.go(cx))),
                )
            }
            Step::Asking => row.child(gap()).child(close(t("redeem-close"))),
            Step::Told(o) => {
                let row = row
                    .child(another())
                    .child(gap())
                    .child(close(t("redeem-close")));
                match (&o.page, o.games.as_slice()) {
                    (Some(page), _) => {
                        let page = page.clone();
                        let open = controls::button("redeem-page-again")
                            .icon(IconName::ExternalLink)
                            .label(match o.wallet {
                                true => tf(
                                    "redeem-open-page",
                                    &[("store", store_label(&o.store).into())],
                                )
                                .into(),
                                false => SharedString::from(t("redeem-page-again")),
                            })
                            .on_click(cx.listener(move |this, _, _, _| (this.browse)(&page)));
                        match o.wallet {
                            true => row.child(open.primary()),
                            false => row.child(open.ghost()).child(reload(true)),
                        }
                    }
                    (None, [game]) => {
                        let id = game.id;
                        row.child(
                            controls::button("redeem-show-game")
                                .primary()
                                .label(t("redeem-show-game"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(ShowGame(id));
                                    cx.emit(DismissEvent);
                                })),
                        )
                    }
                    (None, []) => row.child(reload(true)),
                    _ => row,
                }
            }
        };
        row.into_any_element()
    }

    /// Stands at one of its steps, for pictures and tests: "asking", "added", "two", "unsure",
    /// "page", "wallet", "failed", "out"; a code: typed in.
    #[doc(hidden)]
    pub fn rehearse(&mut self, which: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.browse = |_| {};
        self.pretend = true;
        self.stores = [
            ("steam", Redeems::Here),
            ("epic", Redeems::Page),
            ("gog", Redeems::Page),
        ]
        .map(|(store, redeems)| CodeStore {
            store: store.into(),
            redeems,
            signed_out: which == "out",
        })
        .into();
        self.pick(Some("steam".into()), window, cx);
        let game = |id, name: &str| Brought {
            id,
            name: name.into(),
        };
        let told = |o: Outcome| {
            Step::Told(Outcome {
                store: "steam".into(),
                ..o
            })
        };
        let one = Outcome {
            items: vec!["Syberia".into()],
            games: vec![game(1, "Syberia")],
            ..Outcome::default()
        };
        match which {
            "" => {}
            "asking" => self.step = Step::Asking,
            "added" => self.step = told(one),
            "two" => {
                self.step = told(Outcome {
                    items: vec!["Syberia Collection".into()],
                    games: vec![game(1, "Syberia"), game(2, "Syberia II")],
                    ..one
                })
            }
            "unsure" => {
                self.step = told(Outcome {
                    unsure: true,
                    ..Outcome::default()
                })
            }
            "page" => {
                self.step = Step::Told(Outcome {
                    store: "gog".into(),
                    page: Some("https://www.gog.com/redeem/A".into()),
                    ..Outcome::default()
                })
            }
            "wallet" => {
                self.step = told(Outcome {
                    wallet: true,
                    page: Some("https://store.steampowered.com/".into()),
                    ..Outcome::default()
                })
            }
            "failed" => {
                self.error = Some(
                    "Steam doesn't know this code. Look for a typo: I, L and 1, V and Y, 0 and O look alike."
                        .into(),
                )
            }
            "out" => {}
            code => self.code.update(cx, |c, cx| {
                c.set_value(code.to_string(), window, cx);
            }),
        }
        // what a real field tells as it's typed in
        self.pick_by_shape(window, cx);
        cx.notify();
    }
}

fn dim(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(theme::text_dim())
        .child(text.into())
        .into_any_element()
}

/// Something with a button at its end.
fn beside(what: AnyElement, button: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex_1().min_w_0().child(what))
        .child(div().flex_none().child(button))
        .into_any_element()
}

impl Render for Redeem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.step.clone() {
            Step::Ask => self.ask(cx),
            Step::Asking => {
                let store = self.store.as_deref().map(store_label).unwrap_or_default();
                vec![
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Spinner::new().small().color(theme::accent().into()))
                        .child(
                            div()
                                .text_sm()
                                .child(tf("redeem-asking", &[("store", store.into())])),
                        )
                        .into_any_element(),
                    dim(t("redeem-goes-on")),
                ]
            }
            Step::Told(o) => self.told_lines(&o, cx),
        };
        modal(520., t("redeem-title"), body, self.buttons(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{HeadlessAppContext, size};
    use ludrift_core::{Module, ModuleInfo, Registrar, Safety, action};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// Redeems codes in the library's place: what it's asked is kept.
    struct Shops(Arc<Mutex<Vec<Value>>>);

    impl Module for Shops {
        fn info(&self) -> ModuleInfo {
            ModuleInfo {
                id: "shops",
                name: "Shops",
                summary: "For tests.",
            }
        }

        fn register(&self, r: &mut Registrar) {
            r.action(action("codes.stores", "", Safety::Reads, |_, _: Value| {
                Ok(json!([
                    { "store": "steam", "redeems": "here" },
                    { "store": "epic", "redeems": "page", "signed_out": true },
                ]))
            }));
            let asked = self.0.clone();
            r.action(action(
                "codes.redeem",
                "",
                Safety::NeverForAi,
                move |_, i: Value| {
                    let steam = i["store"] == "steam";
                    let bad = i["code"] == "WRONG-WRONG-WRONG";
                    asked.lock().unwrap().push(i);
                    match (steam, bad) {
                        (_, true) => Err(ludrift_core::ActionError::failed("No such code.")),
                        (true, _) => Ok(json!({ "store": "steam", "items": ["Syberia"],
                            "games": [{ "id": 7, "name": "Syberia" }] })),
                        _ => Ok(json!({ "store": "epic", "page": "https://epic/code" })),
                    }
                },
            ));
        }
    }

    struct Bench {
        cx: HeadlessAppContext,
        window: gpui_kit::AnyWindowHandle,
        dialog: Entity<Redeem>,
        asked: Arc<Mutex<Vec<Value>>>,
        said: Arc<Mutex<Vec<Notification>>>,
    }

    impl Bench {
        fn new() -> Bench {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let shops = Shops(asked.clone());
            let engine = Arc::new(Engine::builder().module(shops).build().unwrap());
            let text = gpui_kit::platform::current_platform(true).text_system();
            let mut cx = HeadlessAppContext::new(text);
            cx.update(gpui_kit::component::init);
            let mut made = None;
            let window = cx
                .open_window(size(px(800.), px(600.)), |window, cx| {
                    let dialog = cx.new(|cx| Redeem::new(engine, window, cx));
                    made = Some(dialog.clone());
                    cx.new(|cx| gpui_kit::component::Root::new(dialog, window, cx))
                })
                .unwrap();
            let dialog = made.unwrap();
            let said = Arc::new(Mutex::new(Vec::new()));
            let heard = said.clone();
            cx.update(|cx| {
                dialog.update(cx, |d, _| d.browse = |_| {});
                cx.subscribe(&dialog, move |_, a: &Answered, _| {
                    heard.lock().unwrap().push(a.0.clone())
                })
                .detach();
            });
            let mut bench = Bench {
                cx,
                window: window.into(),
                dialog,
                asked,
                said,
            };
            bench.until(|d| !d.stores.is_empty());
            bench
        }

        fn until(&mut self, ok: impl Fn(&Redeem) -> bool) {
            let began = Instant::now();
            loop {
                self.cx.run_until_parked();
                let dialog = self.dialog.clone();
                if self.cx.update(|cx| ok(dialog.read(cx))) {
                    return;
                }
                assert!(began.elapsed() < Duration::from_secs(10), "it never came");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn with(&mut self, f: impl FnOnce(&mut Redeem, &mut Window, &mut Context<Redeem>)) {
            let dialog = self.dialog.clone();
            self.cx
                .update_window(self.window, |_, w, cx| {
                    dialog.update(cx, |d, cx| f(d, w, cx))
                })
                .unwrap();
            self.cx.run_until_parked();
        }

        fn types(&mut self, code: &'static str) {
            self.with(|d, w, cx| {
                d.code.update(cx, |c, cx| c.set_value(code, w, cx));
                d.pick_by_shape(w, cx);
            });
        }

        fn store(&mut self) -> Option<String> {
            let dialog = self.dialog.clone();
            self.cx.update(|cx| dialog.read(cx).store.clone())
        }
    }

    #[test]
    fn a_code_picks_its_store_until_one_is_picked_by_hand() {
        let mut b = Bench::new();
        assert_eq!(b.store().as_deref(), Some("steam"));
        b.types("AAAAA-BBBBB-CCCCC-DDDDD");
        assert_eq!(b.store().as_deref(), Some("epic"));
        // no shape of any store's: it stays
        b.types("SUMMER2026");
        assert_eq!(b.store().as_deref(), Some("epic"));
        b.types("AAAAA-BBBBB-CCCCC");
        assert_eq!(b.store().as_deref(), Some("steam"));
        // GOG's, but there's no GOG here
        b.types("ABCDEF0123456789AB");
        assert_eq!(b.store().as_deref(), Some("steam"));
        b.with(|d, w, cx| {
            d.by_hand = true;
            d.pick(Some("epic".into()), w, cx);
        });
        b.types("AAAAA-BBBBB-CCCCC");
        assert_eq!(b.store().as_deref(), Some("epic"));
    }

    #[test]
    fn a_code_is_redeemed_and_what_came_is_said() {
        let mut b = Bench::new();
        // nothing typed, or nothing like a code: no store is asked
        b.with(|d, _, cx| d.go(cx));
        b.types("https://example.com");
        b.with(|d, _, cx| d.go(cx));
        b.until(|d| d.error.as_deref() == Some(t("redeem-not-a-code")));
        assert!(b.asked.lock().unwrap().is_empty());

        // a wrong one: it can be put right
        b.types("WRONG-WRONG-WRONG");
        b.with(|d, _, cx| d.go(cx));
        b.until(|d| d.step == Step::Ask && d.error.is_some());

        b.types(" GOODA-GOODA-GOODA ");
        b.with(|d, _, cx| {
            d.go(cx);
            // once, however often it's pressed
            d.go(cx);
            assert!(d.asking() && d.error.is_none());
        });
        b.until(|d| matches!(&d.step, Step::Told(o) if o.taken() && o.games.len() == 1));
        let asked = b.asked.lock().unwrap().clone();
        assert_eq!(
            asked[1..],
            [json!({ "code": "GOODA-GOODA-GOODA", "store": "steam" })]
        );
        let said = b.said.lock().unwrap().clone();
        assert_eq!(said[0].body, "No such code.");
        assert_eq!(said[1].body, "Added to your Steam account: Syberia");
        assert_eq!(said[1].game.as_deref(), Some("#7"));

        b.with(|d, w, cx| d.another(w, cx));
        b.types("AAAAA-BBBBB-CCCCC-DDDDD");
        b.with(|d, _, cx| d.go(cx));
        b.until(|d| matches!(&d.step, Step::Told(o) if o.page.is_some() && !o.taken()));
    }

    #[test]
    fn steam_without_a_sign_in_isnt_asked() {
        let mut b = Bench::new();
        b.types("AAAAA-BBBBB-CCCCC");
        b.with(|d, _, cx| {
            d.stores[0].signed_out = true;
            d.go(cx);
            assert_eq!(d.step, Step::Ask);
        });
        assert!(b.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn what_came_is_said_in_words() {
        let steam = |o: Outcome| {
            Outcome {
                store: "steam".into(),
                ..o
            }
            .words()
        };
        let none = Outcome::default;
        assert_eq!(steam(none()), "Added to your Steam account.");
        let game = |name: &str| Brought {
            id: 1,
            name: name.into(),
        };
        // the store didn't name it: the library does
        let games = vec![game("Syberia"), game("Syberia II")];
        assert_eq!(
            steam(Outcome { games, ..none() }),
            "Added to your Steam account: Syberia, Syberia II"
        );
        let unsure = steam(Outcome {
            unsure: true,
            ..none()
        });
        assert!(unsure.contains("may have worked"));
    }

    #[test]
    fn only_a_known_stores_code_is_taken_from_the_clipboard() {
        assert_eq!(
            is_code(" AAAAA-BBBBB-CCCCC\n").as_deref(),
            Some("AAAAA-BBBBB-CCCCC")
        );
        for no in [
            "hello",
            "SUMMER2026",
            "https://example.com/AAAAA-BBBBB-CCCCC",
        ] {
            assert_eq!(is_code(no), None, "{no}");
        }
    }
}
