//! A game's settings, in a window over its page or on its own. First what isn't a setting of how it
//! runs: how it starts and was played, its pictures, versions and files ([`crate::game_tabs`]). Then
//! the engine's settings, built from `settings view`: exactly what the terminal and AI assistants
//! see, and every change goes through `settings set` and `settings reset` like theirs. The search
//! looks through all of it.

use crate::controls;
use crate::data::{self, GameInfo, Library};
use crate::fade;
use crate::float;
use crate::game_about::{self, About, Fresh, Part};
use crate::game_page::{
    Choice, GroupInfo, Setting, SettingsPage, maker_of_card, same, sections, setting_words, text_of,
};
use crate::game_presets::PresetAsk;
use crate::game_tabs::{self, Tab, Tabs};
use crate::help::{self, Label, Maker};
use crate::i18n::{t, tf};
use crate::menus;
use crate::proton_picker::{For, Offer, Picked, ProtonPicker};
use crate::shell::{Panel, Shell};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, App, Context, DismissEvent, ElementId, Entity, EventEmitter,
    Focusable as _, FontWeight, IntoElement, ParentElement, Render, SharedString, Subscription,
    WeakEntity, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// A text box's width where there's little room; it grows with the window.
const TEXT_WIDTH: f32 = 180.;
/// The least room a setting's name gets beside its value; a value that leaves less goes under it.
const LABEL_MIN: f32 = 240.;
const LABEL_MIN_NARROW: f32 = 140.;

/// The id of the tab that shows only what differs from Ludrift's defaults.
const CHANGED: &str = "changed";

/// The settings window of one game.
pub struct GameSettings {
    pub(crate) engine: Arc<Engine>,
    /// The game itself, as the library has it.
    about: Entity<About>,
    /// The tabs that aren't the engine's groups.
    tabs: Tabs,
    /// Which game, as the settings actions take it (null: its copies aren't known yet).
    pub(crate) which: Value,
    pub(crate) name: String,
    pub(crate) page: Option<SettingsPage>,
    pub(crate) error: Option<String>,
    /// A change is on its way.
    pub(crate) saving: bool,
    /// The text boxes, by setting, with the value last put in each.
    texts: HashMap<String, (Entity<InputState>, String)>,
    /// The settings whose value is being typed though they have choices ("Custom…" was picked).
    typing: BTreeSet<String>,
    /// In a window of its own (it fills it), not floating in Ludrift's.
    pub popped: bool,
    /// The tab shown, by its id: one of [`Tab`]'s, a group of settings, or [`CHANGED`].
    tab: String,
    /// The search box (made on the first draw: an input needs the window), and what's in it.
    search: Option<Entity<InputState>>,
    query: String,
    /// Scrolls the tab's settings.
    body: gpui_kit::ScrollHandle,
    /// How wide a text box is, by the room the window gives.
    text_width: f32,
    /// The least room a setting's name gets now.
    label_width: f32,
    /// What the last Share, preset or update did.
    pub(crate) note: Option<SharedString>,
    /// A preset's name, or whether to delete it, while it's asked.
    pub(crate) asking: Option<PresetAsk>,
    /// The Proton build being fetched for the game.
    pub(crate) fetching: Option<String>,
    /// Picks its Proton build.
    proton: Entity<ProtonPicker>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

/// Which tab is shown.
#[derive(Clone, Debug, PartialEq)]
enum At {
    Own(Tab),
    Group(String),
    Changed,
    /// One of the engine's, which hasn't told its groups yet.
    Coming,
}

/// Which tab to show for the one wanted: a tab the game hasn't got is General.
fn at(wanted: &str, own: &[Tab], groups: &[GroupInfo], coming: bool) -> At {
    match Tab::of(wanted) {
        Some(tab) if own.contains(&tab) => At::Own(tab),
        Some(_) => At::Own(Tab::General),
        None if coming => At::Coming,
        None if wanted == CHANGED && !groups.is_empty() => At::Changed,
        None if groups.iter().any(|g| g.id == wanted) => At::Group(wanted.to_string()),
        None => At::Own(Tab::General),
    }
}

/// A game as the settings actions take it, by the copy it starts from: Steam's by its app id, one
/// Ludrift starts itself by its store and id. Its settings file is made on the first change.
fn which(info: &GameInfo) -> Value {
    let name = &info.game.name;
    let copy = info.played_copy();
    let steam = copy
        .filter(|c| c.store == "steam")
        .and_then(|c| c.store_id.parse::<u64>().ok());
    match (steam, copy) {
        (Some(id), _) => json!({ "steam_id": id, "name": name }),
        (None, Some(c)) => json!({
            "store": c.store,
            "store_id": c.store_id,
            "name": name,
            "dir": c.install_dir,
        }),
        (None, None) => json!({ "game": name }),
    }
}

impl EventEmitter<DismissEvent> for GameSettings {}
impl EventEmitter<crate::prefs_panel::PopOut> for GameSettings {}

impl GameSettings {
    /// Under Compatibility: what players change to make the game run, on ProtonDB (a Steam game).
    fn reports_link(&self, cx: &gpui_kit::App) -> AnyElement {
        // its page there is by its Steam id, also when another copy is the one played
        let info = self.about.read(cx).info.as_ref();
        let game = match info.and_then(|i| i.id_on("steam")) {
            Some(id) => format!("steam:{id}"),
            None => self.name.clone(),
        };
        let name = self.name.clone();
        div()
            .id("game-settings-reports")
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(gpui_kit::Rgba {
                a: 0.45,
                ..theme::accent()
            })
            .bg(gpui_kit::Rgba {
                a: 0.08,
                ..theme::accent()
            })
            .cursor_pointer()
            .hover(|d| {
                d.bg(gpui_kit::Rgba {
                    a: 0.16,
                    ..theme::accent()
                })
            })
            .on_click(move |_, window, cx| {
                crate::proton::open(game.clone(), name.clone(), window, cx)
            })
            .child(div().flex_none().child(
                Icon::new(gpui_kit::assets::IconName::UsersRound).text_color(theme::accent()),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::accent())
                            .child(t("game-settings-reports")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(t("game-settings-reports-more")),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .child(Icon::new(IconName::ChevronRight).text_color(theme::accent())),
            )
            .into_any_element()
    }

    /// The settings of a game in the library: they open at once, and fill in as they're told.
    pub fn new(
        game: (i64, String),
        library: &Entity<Library>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> GameSettings {
        let engine = library.read(cx).engine().clone();
        let name = game.1.clone();
        let about = cx.new(|cx| About::new(game, library, shell, cx));
        let proton = cx.new(|cx| ProtonPicker::new(engine.clone(), For::Game, cx));
        let _subscriptions = vec![
            cx.subscribe(&proton, |this, _, Picked(name), cx| {
                this.set("runtime", json!(name), cx)
            }),
            cx.subscribe(&about, |this, _, _: &Fresh, cx| this.told(cx)),
            cx.observe(&about, |_, _, cx| cx.notify()),
        ];
        let mut panel = GameSettings {
            proton,
            engine,
            tabs: Tabs::new(about.clone()),
            about,
            which: Value::Null,
            name,
            page: None,
            error: None,
            saving: false,
            texts: HashMap::new(),
            typing: BTreeSet::new(),
            popped: false,
            tab: Tab::General.id().to_string(),
            search: None,
            query: String::new(),
            body: gpui_kit::ScrollHandle::new(),
            text_width: TEXT_WIDTH,
            label_width: LABEL_MIN,
            note: None,
            asking: None,
            fetching: None,
            _subscriptions,
        };
        panel.told(cx);
        panel
    }

    /// The library told about the game: its settings are asked for by its copies.
    fn told(&mut self, cx: &mut Context<Self>) {
        let about = self.about.read(cx);
        if about.gone {
            // (in a window of its own, drawing it closes it)
            cx.emit(DismissEvent);
            return;
        }
        self.name = about.name.clone();
        let Some(which) = about.info.as_ref().map(which) else {
            return;
        };
        if which != self.which {
            self.which = which;
            self.load("settings.view", self.which.clone(), cx);
            self.ask_default_build(cx);
        }
    }

    /// The Proton build the game starts with when none is picked: its store may ask for one.
    fn ask_default_build(&self, cx: &mut Context<Self>) {
        let Some(store) = self.which["store"].as_str() else {
            self.proton.update(cx, |p, cx| p.default_of_game(None, cx));
            return;
        };
        let id = self.which["store_id"].as_str().unwrap_or_default();
        data::call(
            &self.engine,
            "game.default-build",
            json!({ "game": format!("{store}:{id}"), "store": store }),
            cx,
            |this: &mut GameSettings, r: Result<Value, String>, cx| {
                let name = r.ok().and_then(|v| v["name"].as_str().map(str::to_string));
                this.proton.update(cx, |p, cx| p.default_of_game(name, cx));
            },
        );
    }

    pub(crate) fn load(&self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            action,
            input,
            cx,
            |this: &mut GameSettings, result: Result<SettingsPage, String>, _| {
                this.saving = false;
                match result {
                    Ok(page) => {
                        this.page = Some(page);
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    pub(crate) fn input(&self, extra: Value) -> Value {
        let mut input = self.which.clone();
        if let (Some(map), Value::Object(more)) = (input.as_object_mut(), extra) {
            map.extend(more);
        }
        input
    }

    /// The game (without the name and folder, which only `settings view` and `settings set` take)
    /// plus `extra`.
    fn which_only(&self, extra: Value) -> Value {
        match self.input(extra) {
            Value::Object(mut m) => {
                m.remove("name");
                m.remove("dir");
                Value::Object(m)
            }
            other => other,
        }
    }

    /// Gives the game its own value for a setting.
    pub(crate) fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        self.set_all(BTreeMap::from([(key.to_string(), value)]), cx);
    }

    /// Several at once: one change to undo.
    fn set_all(&mut self, values: BTreeMap<String, Value>, cx: &mut Context<Self>) {
        self.saving = true;
        self.typing.retain(|key| !values.contains_key(key));
        let input = self.input(json!({ "values": values }));
        self.load("settings.set", input, cx);
        cx.notify();
    }

    /// Hides a line of advice, for this game or for every one, or has it back.
    fn advice(&mut self, id: &str, shown: bool, everywhere: bool, cx: &mut Context<Self>) {
        let input = self.input(json!({ "advice": id, "shown": shown, "everywhere": everywhere }));
        self.load("settings.advice", input, cx);
    }

    /// Puts the settings back as they were before the last change.
    fn undo(&mut self, cx: &mut Context<Self>) {
        self.saving = true;
        let input = self.which_only(json!({}));
        self.load("settings.undo", input, cx);
        cx.notify();
    }

    /// Takes away the game's own value: the setting goes back to the default.
    fn reset(&mut self, key: &str, cx: &mut Context<Self>) {
        self.saving = true;
        self.typing.remove(key);
        let input = self.which_only(json!({ "keys": [key] }));
        self.load("settings.reset", input, cx);
        cx.notify();
    }

    /// The text box of a text setting, made the first time it's shown, and kept in step with the
    /// value when it changes elsewhere.
    fn text_box(
        &mut self,
        setting: &Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let value = text_of(&setting.value);
        if let Some((state, shown)) = self.texts.get_mut(&setting.key) {
            if *shown != value && !state.read(cx).focus_handle(cx).is_focused(window) {
                state.update(cx, |s, cx| s.set_value(value.clone(), window, cx));
                *shown = value;
            }
            return state.clone();
        }
        let placeholder = setting.placeholder.clone().unwrap_or_default();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value.clone())
        });
        let key = setting.key.clone();
        let of = setting.clone();
        let sub = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let text = state.read(cx).value().to_string();
                    let Some((_, shown)) = this.texts.get_mut(&key) else {
                        return;
                    };
                    if *shown != text {
                        *shown = text.clone();
                        let key = key.clone();
                        match of.value_of(&text) {
                            Some(value) => this.set(&key, value, cx),
                            None => {
                                this.error = Some(tf(
                                    "game-settings-not-a-number",
                                    &[("label", of.label.as_str().into()), ("value", text.into())],
                                ));
                                cx.notify();
                            }
                        }
                    }
                }
            },
        );
        self._subscriptions.push(sub);
        self.texts
            .insert(setting.key.clone(), (state.clone(), value));
        state
    }

    /// Lets a value be typed in place of the setting's choices.
    fn type_own(&mut self, s: &Setting, window: &mut Window, cx: &mut Context<Self>) {
        self.typing.insert(s.key.clone());
        let state = self.text_box(s, window, cx);
        state.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn control(&mut self, s: &Setting, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = |part: &str| ElementId::from(SharedString::from(format!("{part}-{}", s.key)));
        let key = s.key.clone();
        if s.key == "runtime" {
            let offers = s
                .choices
                .iter()
                .map(|c| Offer {
                    value: text_of(&c.value),
                    label: c.label.clone(),
                })
                .collect();
            self.proton
                .update(cx, |p, cx| p.offer(offers, text_of(&s.value), cx));
            return self.proton.clone().into_any_element();
        }
        match s.kind.as_str() {
            "toggle" => {
                let on = s.value.as_bool().unwrap_or(false);
                controls::switch(id("switch"))
                    .checked(on)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set(&key, Value::Bool(*checked), cx);
                    }))
                    .into_any_element()
            }
            "choice" => {
                let entity = cx.entity().downgrade();
                let typed = s.typed() || self.typing.contains(&s.key);
                let setting = s.clone();
                let cards = s.key == "gpu";
                let picker = controls::button(id("choice"))
                    .outline()
                    .small()
                    .map(|b| match maker_of_card(&s.value).filter(|_| cards) {
                        Some(m) => b.child(m.logo()),
                        None => b,
                    })
                    .label(if typed {
                        t("game-settings-custom").to_string()
                    } else {
                        s.show(&s.value)
                    })
                    .dropdown_caret(true)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        for c in &setting.choices {
                            let on = !typed && same(&c.value, &setting.value);
                            menu = menu.item(choice_item(&entity, &key, c, on, cards));
                        }
                        if setting.editable {
                            let (entity, setting) = (entity.clone(), setting.clone());
                            menu = menu.separator().item(
                                PopupMenuItem::new(t("game-settings-custom-type"))
                                    .checked(typed)
                                    .on_click(move |_, window, cx| {
                                        // once the menu has closed, which takes the focus back
                                        let (entity, setting) = (entity.clone(), setting.clone());
                                        window.defer(cx, move |window, cx| {
                                            entity
                                                .update(cx, |p, cx| {
                                                    p.type_own(&setting, window, cx)
                                                })
                                                .ok();
                                        });
                                    }),
                            );
                        }
                        menu
                    });
                if !typed {
                    return picker.into_any_element();
                }
                let state = self.text_box(s, window, cx);
                let number = s.choices.iter().any(|c| c.value.is_number());
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(if number { 96. } else { self.text_width }))
                            .when(s.mono, |d| d.font_family(theme::mono_font()))
                            .child(Input::new(&state).small().when_some(
                                s.unit.clone(),
                                |i, unit| {
                                    i.suffix(
                                        div().text_xs().text_color(theme::text_dim()).child(unit),
                                    )
                                },
                            )),
                    )
                    .child(picker)
                    .into_any_element()
            }
            "number" => {
                let value = s.value.as_f64().unwrap_or(0.);
                let step = s.step.unwrap_or(1.);
                let whole = s.value.is_i64() && step.fract() == 0.;
                let clamp = {
                    let (min, max) = (s.min, s.max);
                    move |v: f64| {
                        let v = min.map_or(v, |m| v.max(m));
                        max.map_or(v, |m| v.min(m))
                    }
                };
                let to_value = move |v: f64| {
                    if whole {
                        json!(v.round() as i64)
                    } else {
                        json!((v * 1000.).round() / 1000.)
                    }
                };
                let down = {
                    let key = key.clone();
                    cx.listener(move |this, _, _, cx| {
                        this.set(&key, to_value(clamp(value - step)), cx)
                    })
                };
                let up = cx.listener(move |this, _, _, cx| {
                    this.set(&key, to_value(clamp(value + step)), cx)
                });
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        controls::button(id("less"))
                            .ghost()
                            .small()
                            .label("−")
                            .on_click(down),
                    )
                    .child(
                        div()
                            .min_w(px(64.))
                            .text_center()
                            .text_sm()
                            .child(s.show(&s.value)),
                    )
                    .child(
                        controls::button(id("more"))
                            .ghost()
                            .small()
                            .label("+")
                            .on_click(up),
                    )
                    .into_any_element()
            }
            // text and resolution: a text box, saved on Enter or when it loses focus
            _ => {
                let state = self.text_box(s, window, cx);
                div()
                    .w(px(self.text_width))
                    .when(s.mono, |d| d.font_family(theme::mono_font()))
                    .child(Input::new(&state).small())
                    .into_any_element()
            }
        }
    }

    /// Where a setting's value comes from, as a small tag after its name: tinted where the value isn't
    /// Ludrift's default. Resting on it says what it stands in for.
    fn origin(&self, s: &Setting) -> Option<AnyElement> {
        let (tag, from) = match s.source.kind.as_str() {
            "game" => (
                t("game-settings-this-game").to_string(),
                t("game-settings-from-game").to_string(),
            ),
            "all_games" => (
                t("game-settings-all-games").to_string(),
                t("game-settings-from-all-games").to_string(),
            ),
            "preset" => {
                let name = self.preset_name(s.source.preset.as_deref()?);
                let args = [("preset", name.into())];
                (
                    tf("game-settings-preset", &args),
                    tf("game-settings-from-preset", &args),
                )
            }
            _ => return None,
        };
        let changed = s.changed();
        let tag = div()
            .id(SharedString::from(format!("gs-from-{}", s.key)))
            .flex_none()
            .px_1p5()
            .rounded_md()
            .bg(theme::control())
            .text_xs()
            .text_color(if changed {
                theme::accent()
            } else {
                theme::text_dim()
            })
            .child(tag);
        let instead = if changed {
            instead_of(s)
        } else {
            t("game-settings-as-default").to_string()
        };
        Some(help::hover(tag, format!("{from}\n{instead}")).into_any_element())
    }

    /// The line of advice under a setting, with the change it offers and an × that hides it.
    fn advice_line(&self, s: &Setting, cx: &mut Context<Self>) -> Option<AnyElement> {
        let advice = s.advice.clone()?;
        let panel = cx.entity().downgrade();
        let take = advice.change.map(|change| {
            let take = move |_: &mut Window, cx: &mut App| {
                let values = change.values.clone();
                panel.update(cx, |p, cx| p.set_all(values, cx)).ok();
            };
            (
                change.label.into(),
                Box::new(take) as Box<dyn Fn(&mut Window, &mut App)>,
            )
        });
        let id = advice.id;
        let hide = controls::button(SharedString::from(format!("gs-advice-hide-{}", s.key)))
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .tooltip(t("game-settings-advice-hide"))
            .on_click(cx.listener(move |this, _, _, cx| this.advice(&id, false, false, cx)));
        Some(
            div()
                .flex()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(help::advice(
                            format!("gs-advice-{}", s.key),
                            advice.text,
                            take,
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .pr_2()
                        .flex()
                        .items_center()
                        .bg(gpui_kit::Rgba {
                            a: 0.08,
                            ..theme::accent()
                        })
                        .child(hide),
                )
                .into_any_element(),
        )
    }

    /// A setting's row; `under`: it belongs to the one above it, `was`: with what it was changed from.
    fn row(
        &mut self,
        s: &Setting,
        under: bool,
        was: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // a value of the game's own (its preset's, while one is picked): Reset takes it away
        let own = s.own.is_some();
        let key = s.key.clone();
        let suggestion = s.suggestion.clone().map(|sg| {
            let key = s.key.clone();
            let value = sg.value.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Sparkles)
                        .size(px(12.))
                        .text_color(theme::accent()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme::accent())
                        .child(tf(
                            "game-settings-suggested",
                            &[
                                ("value", s.show(&sg.value).into()),
                                ("why", sg.why.as_str().into()),
                            ],
                        )),
                )
                .child(
                    controls::button(ElementId::from(SharedString::from(format!(
                        "use-{}",
                        s.key
                    ))))
                    .ghost()
                    .xsmall()
                    .label(t("game-settings-use"))
                    .on_click(cx.listener(move |this, _, _, cx| this.set(&key, value.clone(), cx))),
                )
        });
        // the value the community profile suggests: where it comes from, and why
        let followed = s.suggested_why.as_ref().map(|why| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    gpui_kit::component::Icon::new(gpui_kit::assets::IconName::UsersRound)
                        .size(px(12.))
                        .text_color(theme::text_dim()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(tf(
                            "game-settings-from-community",
                            &[("why", why.as_str().into())],
                        )),
                )
        });
        let control = self.control(s, window, cx);
        let label = Label::new(format!("gs-{}", s.key), s.label.clone())
            .help(s.help.clone())
            .maker(s.maker.as_deref().and_then(Maker::of));
        let origin = self.origin(s);
        let advice = self.advice_line(s, cx);
        // one that's only there while another is on stands a step in, along a line
        let line = || {
            div()
                .absolute()
                .left(px(18.))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(2.))
                .bg(theme::edge())
        };
        let row = div()
            .relative()
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .when(under, |d| d.pl(px(32.)).child(line()))
            // it isn't at Ludrift's default
            .when(s.changed(), |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(10.))
                        .bottom(px(10.))
                        .w(px(3.))
                        .rounded_r_full()
                        .bg(theme::accent()),
                )
            })
            // a value too long to fit beside the name (a Proton build's) goes under it, at the right:
            // the name keeps room to be read
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(self.label_width))
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().min_w_0().flex().child(label))
                                    .children(origin),
                            )
                            .when(was, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .child(instead_of(s)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_none()
                            .child(control)
                            .when(own, |d| {
                                d.child(
                                    controls::button(ElementId::from(SharedString::from(format!(
                                        "reset-{}",
                                        s.key
                                    ))))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(Lucide::RotateCcw))
                                    .tooltip(t("game-settings-reset"))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.reset(&key, cx)),
                                    ),
                                )
                            }),
                    ),
            )
            .children(suggestion)
            .children(followed);
        let whole = div()
            .id(SharedString::from(format!("gs-row-{}", s.key)))
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(theme::edge())
            .child(row)
            .children(advice.map(|a| {
                div()
                    .relative()
                    .when(under, |d| d.pl(px(20.)).child(line()))
                    .child(a)
            }));
        let panel = cx.entity().downgrade();
        let key = s.key.clone();
        menus::context(whole, move |menu, _, cx| {
            let Some(p) = panel.upgrade() else {
                return menu;
            };
            p.read(cx).row_menu(&key, menu, &panel)
        })
        .into_any_element()
    }

    /// What a right click on a setting offers.
    fn row_menu(&self, key: &str, mut menu: PopupMenu, panel: &WeakEntity<Self>) -> PopupMenu {
        let page = self.page.as_ref();
        let Some(s) = page.and_then(|p| p.settings.iter().find(|s| s.key == key)) else {
            return menu;
        };
        let item = |icon: Lucide, words: SharedString, act: Act| {
            let panel = panel.clone();
            controls::menu_item(Icon::new(icon), words, false)
                .on_click(move |_, _, cx| drop(panel.update(cx, |p, cx| act(p, cx))))
        };
        if let Some(sg) = s.suggestion.clone() {
            let words = tf(
                "game-settings-use-suggested",
                &[("value", s.show(&sg.value).into())],
            );
            let key = s.key.clone();
            let act: Act = Box::new(move |p, cx| p.set(&key, sg.value.clone(), cx));
            menu = menu.item(item(Lucide::Sparkles, words.into(), act));
        }
        if s.own.is_some() {
            let key = s.key.clone();
            let act: Act = Box::new(move |p, cx| p.reset(&key, cx));
            menu = menu.item(item(
                Lucide::RotateCcw,
                t("game-settings-reset").into(),
                act,
            ));
        }
        if page.is_some_and(|p| p.key.is_some()) {
            let act: Act = Box::new(|p, cx| p.undo(cx));
            menu = menu.item(item(Lucide::Undo2, t("game-settings-undo").into(), act));
        }
        let value = s.show(&s.value);
        menu = menu
            .separator()
            .item(menus::copy_item(
                t("game-settings-copy-value"),
                match &s.value {
                    // what was typed, not "(none)"
                    Value::String(_) if s.choices.is_empty() => text_of(&s.value),
                    _ => value.clone(),
                },
            ))
            .item(menus::copy_item(
                t("game-settings-copy-both"),
                format!("{}: {value}", s.label),
            ));
        if let Some(advice) = &s.advice {
            let hide = |everywhere| -> Act {
                let id = advice.id.clone();
                Box::new(move |p, cx| p.advice(&id, false, everywhere, cx))
            };
            menu = menu
                .separator()
                .item(item(
                    Lucide::X,
                    t("game-settings-advice-hide").into(),
                    hide(false),
                ))
                .item(item(
                    Lucide::EyeOff,
                    t("game-settings-advice-hide-all").into(),
                    hide(true),
                ));
        } else if let Some(id) = s.advice_hidden.clone() {
            let act: Act = Box::new(move |p, cx| p.advice(&id, true, false, cx));
            menu = menu.separator().item(item(
                Lucide::Lightbulb,
                t("game-settings-advice-show").into(),
                act,
            ));
        }
        menu
    }

    /// The rows of a card. One that needs another on the card (Gamescope's, under Gamescope) stands a
    /// step in. `was`: each with what it was changed from.
    fn rows(
        &mut self,
        settings: &[Setting],
        was: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let rows: Vec<AnyElement> = settings
            .iter()
            .enumerate()
            .map(|(n, s)| {
                let under = settings[..n]
                    .iter()
                    .any(|above| s.needs().any(|k| k == above.key));
                self.row(s, under, was, window, cx)
            })
            .collect();
        help::rows().children(rows)
    }

    /// The search box, made the first time it's drawn.
    fn search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(s) = &self.search {
            return s.clone();
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("prefs-search")));
        let sub = cx.subscribe(&state, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = state.read(cx).value().trim().to_string();
                cx.notify();
            }
        });
        self._subscriptions.push(sub);
        self.search = Some(state.clone());
        state
    }

    /// Opens at a tab, by its id (a new panel: nothing is searched for yet).
    pub fn open_tab(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.tab = tab.to_string();
        cx.notify();
    }

    /// Shows a tab, leaving the search.
    fn show_tab(&mut self, tab: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.body.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
        self.tab = tab.to_string();
        if !self.query.is_empty() {
            self.query.clear();
            if let Some(s) = &self.search {
                s.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
        cx.notify();
    }
}

/// The icon of a group of settings.
fn group_icon(id: &str) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as I;
    match id {
        "compat" => I::Layers,
        "graphics" => I::Gpu,
        "display" => I::Monitor,
        _ => I::SlidersHorizontal,
    }
}

/// What an item of a row's menu does.
type Act = Box<dyn Fn(&mut GameSettings, &mut Context<GameSettings>)>;

/// A choice in a setting's menu, with what it does under its name; a graphics card's, with its maker's
/// logo.
fn choice_item(
    panel: &WeakEntity<GameSettings>,
    key: &str,
    choice: &Choice,
    checked: bool,
    card: bool,
) -> PopupMenuItem {
    let panel = panel.clone();
    let key = key.to_string();
    let value = choice.value.clone();
    let label = SharedString::from(choice.label.clone());
    let maker = maker_of_card(&choice.value).filter(|_| card);
    let about = choice.about.clone().map(SharedString::from);
    let item =
        if maker.is_none() && about.is_none() {
            PopupMenuItem::new(label)
        } else {
            let said = label.clone();
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(about.is_some(), |d| d.py_1())
                    .children(maker.map(Maker::logo))
                    .child(div().flex().flex_col().child(label.clone()).children(
                        about.clone().map(|a| {
                            div()
                                .max_w(px(300.))
                                .text_xs()
                                .text_color(theme::text_dim())
                                .child(a)
                        }),
                    ))
            })
            .accessibility_label(said)
        };
    item.checked(checked).on_click(move |_, _, cx| {
        panel
            .update(cx, |p, cx| {
                p.typing.remove(&key);
                p.set(&key, value.clone(), cx)
            })
            .ok();
    })
}

/// What is looked for, or was changed: a line where there's none of it.
fn none(icon: Lucide, text: impl Into<SharedString>) -> AnyElement {
    crate::downloads_view::empty(icon, text, "", None)
}

impl GameSettings {
    /// The title bar: which profile the settings follow, and undo.
    fn bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let under = match &self.page {
            Some(p) if p.key.is_none() => t("game-settings-defaults").to_string(),
            Some(p) => match (&p.profile_name, p.profile_version) {
                (Some(profile), Some(version)) => tf(
                    "game-settings-profile",
                    &[
                        ("profile", profile.as_str().into()),
                        ("version", version.into()),
                    ],
                ),
                _ => t("game-settings-no-profile").into(),
            },
            None if self.error.is_some() => t("game-settings-unread").into(),
            None => t("game-settings-loading").into(),
        };
        let saving = self.saving.then(|| {
            div()
                .pr_2()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("game-settings-saving"))
                .into_any_element()
        });
        // undo the last change (a settings file exists once something was changed)
        let changed = self.page.as_ref().is_some_and(|p| p.key.is_some());
        let undo = changed.then(|| {
            controls::button("game-settings-undo")
                .ghost()
                .small()
                .icon(IconName::Undo2)
                .tooltip(t("game-settings-undo"))
                .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
                .into_any_element()
        });
        float::Bar::new(
            Panel::Game,
            gpui_kit::assets::IconName::SlidersHorizontal,
            self.name.clone(),
            self.popped,
        )
        .under(under)
        .extra(saving)
        .extra(undo)
        .draw(
            cx.listener(|_, _, _, cx| cx.emit(crate::prefs_panel::PopOut)),
            cx.listener(|_, _, _, cx| cx.emit(DismissEvent)),
            cx,
        )
    }

    /// The settings that do something now (one shows once what it needs is on), with their groups.
    fn settings(&self) -> Vec<(GroupInfo, Vec<Setting>)> {
        let Some(page) = &self.page else {
            return Vec::new();
        };
        let of = |g: &GroupInfo| -> Vec<Setting> {
            page.settings
                .iter()
                .filter(|s| s.applies && s.group == g.id)
                .cloned()
                .collect()
        };
        page.groups
            .iter()
            .map(|g| (g.clone(), of(g)))
            .filter(|(_, s)| !s.is_empty())
            .collect()
    }

    /// The parts of the tabs that aren't settings, that a search finds.
    fn found_parts(
        &mut self,
        own: &[Tab],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Tab, Vec<Part>)> {
        let mut found = Vec::new();
        for &tab in own {
            if tab.words().is_none() {
                self.tabs.make(tab, window, cx);
            }
            let mut parts = self.tabs.parts(tab, cx);
            parts.retain(|p| help::matches(&self.query, &format!("{} {}", tab.title(), p.words)));
            let itself = tab.words().is_some_and(|w| help::matches(&self.query, w));
            if itself || !parts.is_empty() {
                found.push((tab, parts));
            }
        }
        found
    }

    /// The tabs down the side. `found`: those a search found something in (None: no search).
    fn side(
        &self,
        own: &[Tab],
        settings: &[(GroupInfo, Vec<Setting>)],
        at: Option<&At>,
        found: Option<&[String]>,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut tabs: Vec<AnyElement> = Vec::new();
        let tab = |id: &str, icon, title: SharedString, on: bool, count: usize| {
            let there = found.is_none_or(|f| f.iter().any(|x| x == id));
            let to = id.to_string();
            help::tab(
                format!("gs-tab-{id}"),
                icon,
                title,
                on,
                there,
                count,
                narrow,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.show_tab(&to, window, cx)))
            .into_any_element()
        };
        let line = || {
            div()
                .flex_none()
                .my_1()
                .h(px(1.))
                .bg(theme::edge())
                .into_any_element()
        };
        for own in own {
            let on = at == Some(&At::Own(*own));
            tabs.push(tab(own.id(), own.icon(), own.title().into(), on, 0));
        }
        // the engine's are on their way
        if self.page.is_none() && self.error.is_none() {
            tabs.push(line());
            tabs.extend((0..3).map(|_| {
                fade::bone()
                    .my(px(5.))
                    .h(px(24.))
                    .w_full()
                    .into_any_element()
            }));
        }
        if settings.is_empty() {
            return tabs;
        }
        tabs.push(line());
        let mut all = 0;
        for (g, settings) in settings {
            let changed = settings.iter().filter(|s| s.changed()).count();
            all += changed;
            let on = at == Some(&At::Group(g.id.clone()));
            tabs.push(tab(
                &g.id,
                group_icon(&g.id),
                g.title.clone().into(),
                on,
                changed,
            ));
        }
        tabs.push(line());
        tabs.push(tab(
            CHANGED,
            gpui_kit::assets::IconName::Undo2,
            t("game-settings-changed-tab").into(),
            at == Some(&At::Changed),
            all,
        ));
        tabs
    }

    /// What a search found: the parts of the other tabs, then the settings, under their tabs' names.
    fn results(
        &mut self,
        parts: Vec<(Tab, Vec<Part>)>,
        settings: Vec<(GroupInfo, Vec<Setting>)>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if parts.is_empty() && settings.is_empty() {
            let query = &[("query", self.query.as_str().into())];
            return vec![none(Lucide::Search, tf("prefs-no-match", query))];
        }
        let mut body = Vec::new();
        for (tab, parts) in parts {
            if tab.words().is_some() {
                body.push(self.way_to(tab, cx));
                continue;
            }
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        Icon::new(tab.icon())
                            .size(px(14.))
                            .text_color(theme::text_dim()),
                    )
                    .child(tab.title())
                    .into_any_element(),
            );
            body.extend(game_tabs::lay(parts, width));
        }
        for (g, settings) in settings {
            let card = self.rows(&settings, false, window, cx);
            body.push(help::group(g.title.clone(), card));
        }
        body
    }

    /// A tab a search found that is one thing of its own: a click goes there.
    fn way_to(&self, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        help::card()
            .child(
                div()
                    .id(SharedString::from(format!("gs-to-{}", tab.id())))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .h(px(48.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .child(
                        Icon::new(tab.icon())
                            .size(px(16.))
                            .text_color(theme::text_dim()),
                    )
                    .child(div().flex_1().text_sm().child(tab.title()))
                    .child(Icon::new(IconName::ChevronRight).text_color(theme::text_dim()))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.show_tab(tab.id(), window, cx)),
                    ),
            )
            .into_any_element()
    }

    /// A group's settings, under their headings.
    fn group_body(
        &mut self,
        g: &GroupInfo,
        settings: Vec<Setting>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut parts: Vec<(usize, AnyElement)> = Vec::new();
        for (title, settings) in sections(settings) {
            let card = self.rows(&settings, false, window, cx);
            parts.push((settings.len(), help::group(title, card)));
            if g.id == "compat" && parts.len() == 1 {
                parts.push((1, self.reports_link(cx)));
            }
        }
        vec![help::title(g.title.clone()), help::flow(parts, width)]
    }

    /// Only what differs from Ludrift's defaults, of every group.
    fn changed_body(
        &mut self,
        settings: Vec<(GroupInfo, Vec<Setting>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut body = vec![help::title(t("game-settings-changed-tab"))];
        for (g, mut settings) in settings {
            settings.retain(Setting::changed);
            if !settings.is_empty() {
                let card = self.rows(&settings, true, window, cx);
                body.push(help::group(g.title.clone(), card));
            }
        }
        if body.len() == 1 {
            body.push(none(Lucide::Undo2, t("game-settings-nothing-changed")));
        }
        body
    }

    /// What Ludrift's window asks about the game, over a window of its own too: the button that asked
    /// is here.
    fn asked(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let about = self.about.read(cx);
        if !self.popped || !about.asking {
            return Vec::new();
        }
        let shell = about.shell.clone();
        let asked = shell.update(cx, |s, cx| {
            let confirm = s.confirm(cx);
            confirm.into_iter().chain(crate::libraries::question(s, cx))
        });
        asked.map(Iterator::collect).unwrap_or_default()
    }
}

/// What Ludrift has in place of a setting's value.
fn instead_of(s: &Setting) -> String {
    if text_of(&s.default).is_empty() && s.choices.is_empty() {
        return t("game-settings-instead-of-nothing").into();
    }
    let was = s.show(&s.default);
    tf("game-settings-instead-of", &[("default", was.into())])
}

impl Render for GameSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.popped && self.about.read(cx).gone {
            window.remove_window();
        }
        let shape = help::shape(float::room(Panel::Game, self.popped, window, cx).0);
        self.text_width = (help::column(shape.body) * 0.42).clamp(TEXT_WIDTH, 360.);
        self.label_width = if shape.narrow {
            LABEL_MIN_NARROW
        } else {
            LABEL_MIN
        };
        let bar = self.bar(cx);
        let search = self.search_box(window, cx);
        let own = self.tabs.there(window, cx);
        let settings = self.settings();
        let groups: Vec<GroupInfo> = settings.iter().map(|(g, _)| g.clone()).collect();
        let coming = self.page.is_none() && self.error.is_none();
        let at = at(&self.tab, &own, &groups, coming);

        let mut body: Vec<AnyElement> = Vec::new();
        let why = self.error.clone().or(self.about.read(cx).error.clone());
        body.extend(why.map(|e| {
            div()
                .p_3()
                .rounded_lg()
                .bg(theme::card())
                .text_sm()
                .text_color(theme::danger())
                .child(e)
                .into_any_element()
        }));
        let tabs;
        if self.query.is_empty() {
            tabs = self.side(&own, &settings, Some(&at), None, shape.narrow, cx);
            // the preset and what's about the profile are over the settings they're about
            if matches!(at, At::Group(_) | At::Changed) {
                body.extend(self.over(cx));
            }
            body.extend(match &at {
                At::Own(tab) => {
                    self.tabs.make(*tab, window, cx);
                    let mut own = vec![help::title(tab.title())];
                    own.extend(self.tabs.body(*tab, shape.body, cx));
                    own
                }
                At::Changed => self.changed_body(settings, window, cx),
                At::Group(id) => match settings.into_iter().find(|(g, _)| &g.id == id) {
                    Some((g, settings)) => self.group_body(&g, settings, shape.body, window, cx),
                    None => Vec::new(),
                },
                At::Coming => vec![help::card().child(game_about::bones(5)).into_any_element()],
            });
        } else {
            let parts = self.found_parts(&own, window, cx);
            let all = self.page.as_ref().map(|p| p.settings.clone());
            let all = all.unwrap_or_default();
            let mut hits = settings.clone();
            for (g, list) in &mut hits {
                list.retain(|s| help::matches(&self.query, &setting_words(s, &g.title, &all)));
            }
            hits.retain(|(_, list)| !list.is_empty());
            let mut found: Vec<String> = parts.iter().map(|(t, _)| t.id().to_string()).collect();
            found.extend(hits.iter().map(|(g, _)| g.id.clone()));
            if hits
                .iter()
                .any(|(_, list)| list.iter().any(Setting::changed))
            {
                found.push(CHANGED.to_string());
            }
            tabs = self.side(&own, &settings, None, Some(&found), shape.narrow, cx);
            body.extend(self.results(parts, hits, shape.body, window, cx));
        }
        let asked = self.asked(cx);
        float::filled(
            self.popped,
            bar,
            help::window_body("game-settings-body", shape, &search, tabs, &self.body, body),
        )
        .relative()
        .children(asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str) -> GroupInfo {
        GroupInfo {
            id: id.into(),
            title: id.into(),
        }
    }

    #[test]
    fn it_opens_at_the_tab_that_was_asked_for() {
        let own = [Tab::General, Tab::Pictures];
        let groups = [group("compat")];
        let at = |wanted: &str, coming| at(wanted, &own, &groups, coming);
        assert_eq!(at("general", false), At::Own(Tab::General));
        assert_eq!(at("pictures", true), At::Own(Tab::Pictures));
        assert_eq!(at("compat", false), At::Group("compat".into()));
        assert_eq!(at(CHANGED, false), At::Changed);
        // on its way, then not there
        assert_eq!(at("graphics", true), At::Coming);
        assert_eq!(at("graphics", false), At::Own(Tab::General));
        // a tab this game hasn't got
        assert_eq!(at("files", false), At::Own(Tab::General));
        // its settings couldn't be read: nothing was changed as far as is known
        assert_eq!(super::at(CHANGED, &own, &[], false), At::Own(Tab::General));
    }
}
