//! A game's settings, in a floating panel over its page (never a page of its own: your round 1
//! answer). Built from `settings view`, so it shows exactly what the terminal and AI assistants see,
//! and every change goes through `settings set` and `settings reset` like theirs.

use crate::data::{self, GameInfo};
use crate::drag;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, DismissEvent, ElementId, Entity, EventEmitter, Focusable as _, FontWeight,
    IntoElement, ParentElement, Render, SharedString, Subscription, WeakEntity, Window, div,
    prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The width of the settings panel, floating (less when the window is narrower).
const WIDTH: f32 = 800.;
/// The tabs' column.
const SIDEBAR: f32 = 196.;
/// The least room a setting's name gets beside its value; a value that leaves less goes under it.
const LABEL_MIN: f32 = 240.;

// What `settings view` returns: the fields the panel needs.

#[derive(Clone, Debug, Deserialize)]
pub struct SettingsPage {
    pub name: String,
    pub key: Option<String>,
    pub profile: Option<String>,
    #[serde(default)]
    pub profile_name: Option<String>,
    #[serde(default)]
    pub profile_version: Option<u32>,
    /// The Proton the profile's suggestions were tried with.
    #[serde(default)]
    pub proton: Option<String>,
    /// A newer version of the profile, waiting.
    #[serde(default)]
    pub update: Option<ProfileUpdate>,
    /// An update was taken lately: Undo puts the profile before it back.
    #[serde(default)]
    pub undo_update: bool,
    #[serde(default)]
    pub presets: Vec<PresetInfo>,
    /// The Proton build the game names that isn't on this PC (fetched before it starts).
    #[serde(default)]
    pub missing_build: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub preset: Option<String>,
    #[serde(default)]
    pub groups: Vec<GroupInfo>,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// What's asked under the Preset button.
enum PresetAsk {
    /// A name: for a new preset of the game's settings, or for this one (renamed).
    Name {
        input: Entity<InputState>,
        rename: Option<String>,
    },
    /// Whether to delete this one.
    Delete(String),
}

#[derive(Clone, Debug, Deserialize)]
pub struct PresetInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub help: String,
    /// offered by the game's community profile
    #[serde(default)]
    pub profile: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProfileUpdate {
    pub version: u32,
    /// What it changes (`profile::Change`, tagged by `type`).
    #[serde(default)]
    pub changes: Vec<Value>,
}

/// A profile made from the game's settings (`profiles draft`).
#[derive(Clone, Debug, Deserialize)]
struct Draft {
    id: String,
    text: String,
    submit: String,
}

/// What Share does with the game's settings as a profile.
#[derive(Clone, Copy, PartialEq)]
enum Share {
    Copy,
    Save,
    Submit,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GroupInfo {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Source {
    pub kind: String,
    pub preset: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Suggestion {
    pub value: Value,
    pub why: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: String,
    pub group: String,
    /// toggle, choice, number, text or resolution
    pub kind: String,
    pub value: Value,
    pub source: Source,
    pub own: Option<Value>,
    pub applies: bool,
    pub suggestion: Option<Suggestion>,
    /// The value is the one the community profile suggests: its reason.
    #[serde(default)]
    pub suggested_why: Option<String>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub placeholder: Option<String>,
    #[serde(default)]
    pub mono: bool,
    pub off: Option<String>,
}

impl Setting {
    /// A value as the panel shows it: the choice's label, or the value itself.
    fn show(&self, value: &Value) -> String {
        if let Some(c) = self.choices.iter().find(|c| same(&c.value, value)) {
            return c.label.clone();
        }
        match value {
            Value::Bool(true) => t("game-settings-on").into(),
            Value::Bool(false) => t("game-settings-off").into(),
            Value::String(s) if s.is_empty() => t("game-settings-none").into(),
            Value::String(s) => s.clone(),
            Value::Number(n) => match &self.unit {
                Some(u) => format!("{n} {u}"),
                None => n.to_string(),
            },
            other => other.to_string(),
        }
    }
}

/// Two values are the same setting value (1 and 1.0 are).
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-9,
        _ => a == b,
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The settings panel of one game.
pub struct GameSettings {
    engine: Arc<Engine>,
    /// Which game, as the settings actions take it.
    which: Value,
    name: String,
    page: Option<SettingsPage>,
    error: Option<String>,
    /// A change is on its way.
    saving: bool,
    /// The text boxes, by setting, with the value last put in each.
    texts: HashMap<String, (Entity<InputState>, String)>,
    position: drag::Position,
    /// In a window of its own (it fills it), not floating in Ludrift's.
    pub popped: bool,
    /// Only what differs from Ludrift's defaults (the Changed tab).
    changed_only: bool,
    /// The group whose tab is shown (else the first).
    tab: Option<String>,
    /// The search box (made on the first draw: an input needs the window), and what's in it.
    search: Option<Entity<InputState>>,
    query: String,
    /// What the last Share, preset or update did.
    note: Option<SharedString>,
    /// A preset's name, or whether to delete it, while it's asked.
    asking: Option<PresetAsk>,
    /// The Proton build being fetched for the game.
    fetching: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for GameSettings {}
impl EventEmitter<crate::prefs_panel::PopOut> for GameSettings {}

impl drag::Movable for GameSettings {
    fn position(&mut self) -> &mut drag::Position {
        &mut self.position
    }
}

impl GameSettings {
    /// Under Compatibility: what players change to make the game run, on ProtonDB (a Steam game).
    fn reports_link(&self) -> AnyElement {
        let game = match self.which["steam_id"].as_u64() {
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

    /// Opens the settings of a game, as `game.info` describes it.
    pub fn new(engine: Arc<Engine>, info: &GameInfo, cx: &mut Context<Self>) -> GameSettings {
        let name = info.game.name.clone();
        // a Steam game is found by its app id (its settings file is made on the first change);
        // other games by name
        // a Steam game by its app id; a game Ludrift starts itself by its store and id (its
        // settings file is made on the first change, either way)
        let steam = info
            .copies
            .iter()
            .find(|c| c.store == "steam")
            .and_then(|c| c.store_id.parse::<u64>().ok());
        let which = match (steam, info.copies.first()) {
            (Some(id), _) => json!({ "steam_id": id, "name": name }),
            (None, Some(c)) => json!({
                "store": c.store,
                "store_id": c.store_id,
                "name": name,
                "dir": c.install_dir,
            }),
            (None, None) => json!({ "game": name }),
        };
        let panel = GameSettings {
            engine,
            which,
            name,
            page: None,
            error: None,
            saving: false,
            texts: HashMap::new(),
            position: drag::Position::default(),
            popped: false,
            changed_only: false,
            tab: None,
            search: None,
            query: String::new(),
            note: None,
            asking: None,
            fetching: None,
            _subscriptions: Vec::new(),
        };
        panel.load("settings.view", panel.which.clone(), cx);
        panel
    }

    fn load(&self, action: &'static str, input: Value, cx: &mut Context<Self>) {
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

    fn input(&self, extra: Value) -> Value {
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
    fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        self.saving = true;
        let mut values = BTreeMap::new();
        values.insert(key.to_string(), value);
        let input = self.input(json!({ "values": values }));
        self.load("settings.set", input, cx);
        cx.notify();
    }

    /// Runs a presets action that answers with the game's page; `done` says what it did.
    fn preset_action(
        &mut self,
        action: &'static str,
        extra: Value,
        done: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        self.note = None;
        self.error = None;
        data::call(
            &self.engine,
            action,
            self.input(extra),
            cx,
            move |this: &mut GameSettings, r: Result<SettingsPage, String>, cx| {
                this.saving = false;
                match r {
                    Ok(page) => {
                        // a picked preset's Proton build comes at once: one click is all it takes
                        let fetch = page
                            .missing_build
                            .clone()
                            .filter(|_| action == "presets.pick");
                        this.page = Some(page);
                        this.asking = None;
                        this.note = done.clone();
                        if let Some(build) = fetch {
                            this.fetch_build(build, cx);
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }

    /// Fetches the Proton build the game names (its progress shows with the other jobs), then
    /// shows the page again.
    fn fetch_build(&mut self, build: String, cx: &mut Context<Self>) {
        if self.fetching.is_some() {
            return;
        }
        self.fetching = Some(build.clone());
        self.error = None;
        data::call(
            &self.engine,
            "runtimes.ensure",
            json!({ "name": build }),
            cx,
            move |this: &mut GameSettings, r: Result<Value, String>, cx| {
                this.fetching = None;
                match r {
                    Ok(got) => {
                        this.note = Some(
                            tf(
                                "game-settings-build-ready",
                                &[("build", build.as_str().into())],
                            )
                            .into(),
                        );
                        // asked for by its release tag, it may be listed under another name: the
                        // game (its preset) names it so from now on
                        match got["name"].as_str().filter(|n| *n != build) {
                            Some(listed) => this.set("runtime", json!(listed), cx),
                            None => this.load("settings.view", this.which.clone(), cx),
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }

    /// Picks the preset this game uses (None: its own settings).
    fn pick_preset(&mut self, preset: Option<String>, cx: &mut Context<Self>) {
        self.asking = None;
        self.preset_action("presets.pick", json!({ "preset": preset }), None, cx);
    }

    /// Asks a preset's name under the Preset button: a new one's, or this one's (`rename`).
    fn ask_name(&mut self, rename: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.note = None;
        self.error = None;
        let name = rename
            .as_deref()
            .map(|id| self.preset_name(id))
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game-settings-preset-name"))
                .default_value(name)
        });
        let sub = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.name_given(cx);
            }
        });
        self._subscriptions.push(sub);
        input.update(cx, |s, cx| s.focus(window, cx));
        self.asking = Some(PresetAsk::Name { input, rename });
        cx.notify();
    }

    /// The name was given: a new preset of the game's settings (the game picks it), or a new name.
    fn name_given(&mut self, cx: &mut Context<Self>) {
        let Some(PresetAsk::Name { input, rename }) = &self.asking else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        match rename.clone() {
            Some(id) => self.preset_action(
                "presets.rename",
                json!({ "preset": id, "preset_name": name }),
                None,
                cx,
            ),
            None => {
                let done = tf(
                    "game-settings-preset-saved",
                    &[("preset", name.as_str().into())],
                );
                self.preset_action(
                    "presets.save",
                    json!({ "preset_name": name }),
                    Some(done.into()),
                    cx,
                )
            }
        }
    }

    /// Deletes one of the game's presets (asked first).
    fn delete_preset(&mut self, id: String, cx: &mut Context<Self>) {
        let name = self.preset_name(&id);
        let done = tf(
            "game-settings-preset-deleted",
            &[("preset", name.as_str().into())],
        );
        self.preset_action(
            "presets.delete",
            json!({ "preset": id }),
            Some(done.into()),
            cx,
        );
    }

    /// The name of a preset the game can pick (its id if it's gone).
    fn preset_name(&self, id: &str) -> String {
        self.page
            .as_ref()
            .and_then(|p| p.presets.iter().find(|x| x.id == id))
            .map_or_else(|| id.to_string(), |p| p.name.clone())
    }

    /// Takes the profile update that waits, or undoes the last one taken.
    fn profile_update(&mut self, take: bool, cx: &mut Context<Self>) {
        let Some(id) = self.page.as_ref().and_then(|p| p.profile.clone()) else {
            return;
        };
        self.saving = true;
        self.note = None;
        data::call(
            &self.engine,
            if take {
                "profiles.take"
            } else {
                "profiles.undo"
            },
            json!({ "id": id }),
            cx,
            |this: &mut GameSettings, r: Result<Value, String>, cx| {
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load("settings.view", this.which.clone(), cx);
            },
        );
        cx.notify();
    }

    /// The game's settings as a profile: copied, saved to a file, or opened in the browser to
    /// submit to the community's repository.
    fn share(&mut self, how: Share, cx: &mut Context<Self>) {
        self.note = None;
        self.error = None;
        data::call(
            &self.engine,
            "profiles.draft",
            self.input(json!({})),
            cx,
            move |this: &mut GameSettings, r: Result<Draft, String>, cx| match r {
                Err(e) => this.error = Some(e),
                Ok(d) => match how {
                    Share::Copy => {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(d.text));
                        this.note = Some(t("game-settings-copied").into());
                    }
                    Share::Submit => {
                        crate::pages::open(&d.submit);
                        this.note = Some(t("game-settings-submitted").into());
                    }
                    Share::Save => this.save_as(&d.id, cx),
                },
            },
        );
        cx.notify();
    }

    /// Asks where to save the profile, then writes it there (`profiles export`).
    fn save_as(&mut self, id: &str, cx: &mut Context<Self>) {
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let asked = cx.prompt_for_new_path(&home, Some(&format!("{id}.toml")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(file))) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let file = file.display().to_string();
                data::call(
                    &this.engine,
                    "profiles.export",
                    this.input(json!({ "file": file })),
                    cx,
                    move |this: &mut GameSettings, r: Result<Value, String>, _| match r {
                        Ok(_) => {
                            this.note = Some(
                                tf("game-settings-saved", &[("file", file.clone().into())]).into(),
                            )
                        }
                        Err(e) => this.error = Some(e),
                    },
                );
            })
            .ok();
        })
        .detach();
    }

    /// One change a profile update makes, in words.
    fn change_text(&self, c: &Value) -> String {
        let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
        let label = s("label");
        match c["type"].as_str().unwrap_or_default() {
            "new_setting" => tf("game-settings-change-new", &[("label", label.into())]),
            "removed_setting" => tf(
                "game-settings-change-removed",
                &[("label", label.into()), ("why", s("why").into())],
            ),
            "suggestion" => {
                let value = self
                    .page
                    .as_ref()
                    .and_then(|p| p.settings.iter().find(|x| x.key == s("key")))
                    .map(|x| x.show(&c["value"]))
                    .unwrap_or_else(|| c["value"].to_string());
                tf(
                    "game-settings-change-suggests",
                    &[
                        ("label", label.into()),
                        ("value", value.into()),
                        ("why", s("why").into()),
                    ],
                )
            }
            "dropped_suggestion" => tf("game-settings-change-dropped", &[("label", label.into())]),
            "new_choice" => tf(
                "game-settings-change-choice",
                &[("label", label.into()), ("choice", s("choice").into())],
            ),
            "new_preset" => tf("game-settings-change-preset", &[("name", s("name").into())]),
            "notes" => t("game-settings-change-notes").into(),
            "name" => tf("game-settings-change-name", &[("name", s("name").into())]),
            _ => String::new(),
        }
    }

    /// The row under the header: the preset this game uses, and Share.
    fn tools(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = self.page.as_ref()?;
        let label = page.preset.as_deref().map_or_else(
            || t("game-settings-preset-none").to_string(),
            |p| self.preset_name(p),
        );
        // the preset picked, when it's one of the game's own (a profile's is copied on picking)
        let own = page
            .preset
            .clone()
            .filter(|id| page.presets.iter().any(|p| &p.id == id && !p.profile));
        let own_name = own.as_deref().map(|id| self.preset_name(id));
        let entity = cx.entity().downgrade();
        let presets = page.presets.clone();
        let picked = page.preset.clone();
        let picker = Button::new("game-settings-preset")
            .outline()
            .small()
            .label(tf(
                "game-settings-preset-button",
                &[("preset", label.into())],
            ))
            .dropdown_menu(move |mut menu, _, _| {
                let pick = |preset: Option<String>| {
                    let entity = entity.clone();
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
                        entity
                            .update(cx, |p, cx| p.pick_preset(preset.clone(), cx))
                            .ok();
                    }
                };
                menu = menu.item(
                    PopupMenuItem::new(t("game-settings-preset-none"))
                        .checked(picked.is_none())
                        .on_click(pick(None)),
                );
                for p in &presets {
                    let label = if p.profile {
                        tf(
                            "game-settings-preset-profile",
                            &[("preset", p.name.as_str().into())],
                        )
                    } else {
                        p.name.clone()
                    };
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(picked.as_deref() == Some(p.id.as_str()))
                            .on_click(pick(Some(p.id.clone()))),
                    );
                }
                menu = menu.separator();
                let save = entity.clone();
                menu = menu.item(PopupMenuItem::new(t("game-settings-preset-save")).on_click(
                    move |_, window, cx| {
                        save.update(cx, |p, cx| p.ask_name(None, window, cx)).ok();
                    },
                ));
                if let (Some(id), Some(name)) = (&own, &own_name) {
                    let (rename, id_r) = (entity.clone(), id.clone());
                    menu = menu.item(
                        PopupMenuItem::new(tf(
                            "game-settings-preset-rename",
                            &[("preset", name.as_str().into())],
                        ))
                        .on_click(move |_, window, cx| {
                            rename
                                .update(cx, |p, cx| p.ask_name(Some(id_r.clone()), window, cx))
                                .ok();
                        }),
                    );
                    let (delete, id_d) = (entity.clone(), id.clone());
                    menu = menu.item(
                        PopupMenuItem::new(tf(
                            "game-settings-preset-delete",
                            &[("preset", name.as_str().into())],
                        ))
                        .on_click(move |_, _, cx| {
                            delete
                                .update(cx, |p, cx| {
                                    p.asking = Some(PresetAsk::Delete(id_d.clone()));
                                    p.note = None;
                                    cx.notify();
                                })
                                .ok();
                        }),
                    );
                }
                menu
            });
        let picker = Some(picker);
        let entity = cx.entity().downgrade();
        let share = page.key.is_some().then(|| {
            Button::new("game-settings-share")
                .ghost()
                .small()
                .label(t("game-settings-share"))
                .dropdown_menu(move |mut menu, _, _| {
                    for (how, words) in [
                        (Share::Copy, "game-settings-share-copy"),
                        (Share::Save, "game-settings-share-save"),
                        (Share::Submit, "game-settings-share-submit"),
                    ] {
                        let entity = entity.clone();
                        menu = menu.item(PopupMenuItem::new(t(words)).on_click(move |_, _, cx| {
                            entity.update(cx, |p, cx| p.share(how, cx)).ok();
                        }));
                    }
                    menu
                })
        });
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .children(picker)
                .child(div().flex_1())
                .children(share)
                .into_any_element(),
        )
    }

    /// The card for a profile update that waits (with what it changes), or Undo after one.
    fn update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = self.page.as_ref()?;
        if let Some(u) = &page.update {
            let lines: Vec<String> = u
                .changes
                .iter()
                .map(|c| self.change_text(c))
                .filter(|l| !l.is_empty())
                .collect();
            return Some(
                div()
                    .mb_2()
                    .p_3()
                    .rounded_lg()
                    .bg(theme::card())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tf(
                                        "game-settings-update",
                                        &[("version", u.version.into())],
                                    )),
                            )
                            .child(
                                Button::new("game-settings-update-take")
                                    .small()
                                    .label(t("game-settings-update-take"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.profile_update(true, cx)),
                                    ),
                            ),
                    )
                    .children(
                        lines
                            .into_iter()
                            .map(|l| div().text_xs().text_color(theme::text_dim()).child(l)),
                    )
                    .into_any_element(),
            );
        }
        page.undo_update.then(|| {
            div()
                .mb_2()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(theme::text_dim())
                .child(div().flex_1().child(t("game-settings-updated")))
                .child(
                    Button::new("game-settings-update-undo")
                        .ghost()
                        .small()
                        .label(t("game-settings-update-undo"))
                        .on_click(cx.listener(|this, _, _, cx| this.profile_update(false, cx))),
                )
                .into_any_element()
        })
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
                        this.set(&key, Value::String(text), cx);
                    }
                }
            },
        );
        self._subscriptions.push(sub);
        self.texts
            .insert(setting.key.clone(), (state.clone(), value));
        state
    }

    fn control(&mut self, s: &Setting, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = |part: &str| ElementId::from(SharedString::from(format!("{part}-{}", s.key)));
        let key = s.key.clone();
        match s.kind.as_str() {
            "toggle" => {
                let on = s.value.as_bool().unwrap_or(false);
                Switch::new(id("switch"))
                    .checked(on)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set(&key, Value::Bool(*checked), cx);
                    }))
                    .into_any_element()
            }
            "choice" => {
                let entity = cx.entity().downgrade();
                let choices = s.choices.clone();
                let current = s.value.clone();
                Button::new(id("choice"))
                    .outline()
                    .small()
                    .label(s.show(&s.value))
                    .dropdown_menu(move |mut menu, _, _| {
                        for c in &choices {
                            menu =
                                menu.item(choice_item(&entity, &key, c, same(&c.value, &current)));
                        }
                        menu
                    })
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
                        Button::new(id("less"))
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
                        Button::new(id("more"))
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
                    .w(px(200.))
                    .when(s.mono, |d| d.font_family(theme::mono_font()))
                    .child(Input::new(&state).small())
                    .into_any_element()
            }
        }
    }

    fn row(&mut self, s: &Setting, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let badge = match s.source.kind.as_str() {
            "game" => Some(t("game-settings-this-game").to_string()),
            "all_games" => Some(t("game-settings-all-games").to_string()),
            "preset" => s.source.preset.as_deref().map(|p| {
                tf(
                    "game-settings-preset",
                    &[("preset", self.preset_name(p).into())],
                )
            }),
            _ => None,
        };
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
                    Button::new(ElementId::from(SharedString::from(format!(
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
            .detail(if s.applies {
                String::new()
            } else {
                s.off.clone().unwrap_or_default()
            })
            .dim(!s.applies)
            .badge(badge, own);
        div()
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            // a value too long to fit beside the name (a Proton build's) goes under it, at the right:
            // the name keeps room to be read
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_2()
                    .child(div().flex_1().min_w(px(LABEL_MIN)).flex().child(label))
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
                                    Button::new(ElementId::from(SharedString::from(format!(
                                        "reset-{}",
                                        s.key
                                    ))))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Undo2)
                                    .tooltip(t("game-settings-reset"))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.reset(&key, cx)),
                                    ),
                                )
                            }),
                    ),
            )
            .children(suggestion)
            .children(followed)
            .into_any_element()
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

    /// Shows a group's tab (None: the Changed view), leaving the search.
    fn show_tab(&mut self, tab: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.changed_only = tab.is_none();
        if tab.is_some() {
            self.tab = tab;
        }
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
        "runner" => I::Rocket,
        "compat" => I::Layers,
        "screen" => I::Monitor,
        "pacing" => I::Gauge,
        "overlay" => I::MonitorPlay,
        "graphics" => I::Sparkles,
        "mouse" => I::Crosshair,
        "game" => I::Gamepad2,
        _ => I::SlidersHorizontal,
    }
}

/// The words a search finds a setting by: its name, what it is, its choices, its group.
fn setting_words(s: &Setting, group: &str) -> String {
    let mut words = format!("{} {} {} {group}", s.label, s.help, s.key);
    for c in &s.choices {
        words.push(' ');
        words.push_str(&c.label);
    }
    words
}

/// A choice in a setting's menu.
fn choice_item(
    panel: &WeakEntity<GameSettings>,
    key: &str,
    choice: &Choice,
    checked: bool,
) -> PopupMenuItem {
    let panel = panel.clone();
    let key = key.to_string();
    let value = choice.value.clone();
    PopupMenuItem::new(choice.label.clone())
        .checked(checked)
        .on_click(move |_, _, cx| {
            panel
                .update(cx, |p, cx| p.set(&key, value.clone(), cx))
                .ok();
        })
}

impl Render for GameSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = px(WIDTH).min(viewport.width - px(32.));
        let at = drag::place(&self.position, f32::from(width), window);
        let header = div()
            .id("game-settings-header")
            .cursor_grab()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(self.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(match &self.page {
                                Some(p) if p.key.is_none() => {
                                    t("game-settings-defaults").to_string()
                                }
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
                                None => t("game-settings-loading").into(),
                            }),
                    ),
            )
            .when(self.saving, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(t("game-settings-saving")),
                )
            })
            // undo the last change (a settings file exists once something was changed)
            .when(self.page.as_ref().is_some_and(|p| p.key.is_some()), |d| {
                d.child(
                    Button::new("game-settings-undo")
                        .ghost()
                        .small()
                        .icon(IconName::Undo2)
                        .tooltip(t("game-settings-undo"))
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                )
            })
            .when(!self.popped, |d| {
                d.child(
                    Button::new("game-settings-pop-out")
                        .ghost()
                        .small()
                        .icon(gpui_kit::component::Icon::new(
                            gpui_kit::assets::IconName::ExternalLink,
                        ))
                        .tooltip(t("prefs-panel-pop-out"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(crate::prefs_panel::PopOut))),
                )
            })
            .child(
                Button::new("game-settings-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(t("game-settings-close"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.popped {
                            window.remove_window();
                        } else {
                            cx.emit(DismissEvent)
                        }
                    })),
            );

        let tools = self.tools(cx);
        // a preset's name, or whether to delete it, asked under the Preset button
        let asking = self.asking.as_ref().map(|ask| {
            let cancel = Button::new("game-settings-preset-cancel")
                .ghost()
                .small()
                .label(t("game-settings-preset-cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.asking = None;
                    cx.notify();
                }));
            let row = div().flex().items_center().gap_2();
            match ask {
                PresetAsk::Name { input, rename } => row
                    .child(div().flex_1().child(Input::new(input).small()))
                    .child(
                        Button::new("game-settings-preset-name-save")
                            .primary()
                            .small()
                            .label(if rename.is_some() {
                                t("game-settings-preset-rename-button")
                            } else {
                                t("game-settings-preset-save-button")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.name_given(cx))),
                    )
                    .child(cancel),
                PresetAsk::Delete(id) => {
                    let id = id.clone();
                    row.child(div().flex_1().min_w_0().text_sm().child(tf(
                        "game-settings-preset-delete-ask",
                        &[
                            ("preset", self.preset_name(&id).into()),
                            ("game", self.name.as_str().into()),
                        ],
                    )))
                    .child(
                        Button::new("game-settings-preset-delete-yes")
                            .danger()
                            .small()
                            .label(t("game-settings-preset-delete-button"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_preset(id.clone(), cx)
                            })),
                    )
                    .child(cancel)
                }
            }
        });
        // over both columns: what Share did, a profile update, an error, the profile's notes
        let mut top: Vec<AnyElement> = Vec::new();
        if let Some(n) = &self.note {
            top.push(
                div()
                    .text_xs()
                    .text_color(theme::accent())
                    .child(n.clone())
                    .into_any_element(),
            );
        }
        // the Proton build the game names: on its way, or not on this PC yet
        if let Some(build) = &self.fetching {
            top.push(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(tf(
                        "game-settings-build-getting",
                        &[("build", build.as_str().into())],
                    ))
                    .into_any_element(),
            );
        } else if let Some(build) = self.page.as_ref().and_then(|p| p.missing_build.clone()) {
            top.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(tf(
                                "game-settings-build-missing",
                                &[
                                    ("build", build.as_str().into()),
                                    ("game", self.name.as_str().into()),
                                ],
                            )),
                    )
                    .child(
                        Button::new("game-settings-build-get")
                            .small()
                            .label(t("game-settings-build-get"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.fetch_build(build.clone(), cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        top.extend(self.update_card(cx));
        if let Some(e) = &self.error {
            top.push(
                div()
                    .p_3()
                    .rounded_lg()
                    .bg(theme::card())
                    .text_sm()
                    .text_color(theme::danger())
                    .child(e.clone())
                    .into_any_element(),
            );
        }
        let page = self.page.clone();
        if let Some(page) = &page {
            // the profile's notes, and the Proton its suggestions were tried with
            let lines: Vec<String> = page
                .notes
                .iter()
                .cloned()
                .chain(
                    page.proton
                        .as_ref()
                        .map(|p| tf("game-settings-proton", &[("proton", p.as_str().into())])),
                )
                .collect();
            if !lines.is_empty() {
                top.push(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(theme::card())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .children(lines.into_iter().map(|l| div().child(l)))
                        .into_any_element(),
                );
            }
        }

        let search = self.search_box(window, cx);
        let searching = !self.query.is_empty();
        let groups: Vec<GroupInfo> = page
            .as_ref()
            .map(|p| {
                p.groups
                    .iter()
                    .filter(|g| p.settings.iter().any(|s| s.group == g.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let tab = self
            .tab
            .clone()
            .filter(|t| groups.iter().any(|g| &g.id == t))
            .or_else(|| groups.first().map(|g| g.id.clone()));
        let changed = |s: &Setting| s.source.kind != "default";
        // what each group shows: matching the search, only the changed ones, or all of the tab's
        let shown: Vec<(GroupInfo, Vec<Setting>)> = groups
            .iter()
            .map(|g| {
                let settings = page
                    .as_ref()
                    .map(|p| {
                        p.settings
                            .iter()
                            .filter(|s| s.group == g.id)
                            .filter(|s| {
                                if searching {
                                    help::matches(&self.query, &setting_words(s, &g.title))
                                } else if self.changed_only {
                                    changed(s)
                                } else {
                                    tab.as_deref() == Some(g.id.as_str())
                                }
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                (g.clone(), settings)
            })
            .filter(|(_, s): &(GroupInfo, Vec<Setting>)| !s.is_empty())
            .collect();
        let changed_count = page
            .as_ref()
            .map_or(0, |p| p.settings.iter().filter(|s| changed(s)).count());

        let mut sidebar = div()
            .w(px(SIDEBAR))
            .flex_none()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(help::search_box(&search));
        for g in &groups {
            let n = page.as_ref().map_or(0, |p| {
                p.settings
                    .iter()
                    .filter(|s| s.group == g.id && changed(s))
                    .count()
            });
            let found = !searching || shown.iter().any(|(s, _)| s.id == g.id);
            let id = g.id.clone();
            sidebar = sidebar.child(
                help::tab(
                    format!("gs-tab-{}", g.id),
                    group_icon(&g.id),
                    g.title.clone(),
                    !searching && !self.changed_only && tab.as_deref() == Some(g.id.as_str()),
                    found,
                    (n > 0).then(|| help::count(n)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_tab(Some(id.clone()), window, cx)
                })),
            );
        }
        if !groups.is_empty() {
            sidebar = sidebar
                .child(div().my_1().h(px(1.)).bg(theme::edge()))
                .child(
                    help::tab(
                        "gs-tab-changed",
                        gpui_kit::assets::IconName::Undo2,
                        t("game-settings-changed-tab"),
                        !searching && self.changed_only,
                        !searching || changed_count > 0,
                        (changed_count > 0).then(|| help::count(changed_count)),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.show_tab(None, window, cx))),
                );
        }

        let mut body: Vec<AnyElement> = Vec::new();
        if searching || self.changed_only {
            // several groups: each under its heading
            if !searching {
                body.push(title(t("game-settings-changed-tab")));
            }
            for (g, settings) in &shown {
                let rows: Vec<AnyElement> =
                    settings.iter().map(|s| self.row(s, window, cx)).collect();
                body.push(help::group(g.title.clone(), help::rows().children(rows)));
            }
            if shown.is_empty() {
                body.push(
                    div()
                        .pt_8()
                        .flex()
                        .justify_center()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(if searching {
                            tf("prefs-no-match", &[("query", self.query.as_str().into())])
                        } else {
                            t("game-settings-nothing-changed").to_string()
                        })
                        .into_any_element(),
                );
            }
        } else if let Some((g, settings)) = shown.first() {
            body.push(title(&g.title));
            let rows: Vec<AnyElement> = settings.iter().map(|s| self.row(s, window, cx)).collect();
            body.push(
                help::card()
                    .child(help::rows().children(rows))
                    .into_any_element(),
            );
            if g.id == "compat" {
                body.push(self.reports_link());
            }
        }

        let header = drag::handle(header, gpui_kit::point(px(16.), px(16.)), cx);
        let root = div()
            .map(|d| match self.popped {
                // its own window: it fills it
                true => d.size_full(),
                false => d
                    .absolute()
                    .left(at.x.max(px(16.)))
                    .top(px(16.))
                    .bottom(px(16.))
                    .w(width)
                    .rounded_2xl()
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg(),
            })
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme::flyout())
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .occlude()
            .child(header)
            .children(tools)
            .children(asking)
            .children(top)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap_4()
                    .child(sidebar)
                    .child(
                        div()
                            .id("game-settings-body")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(div().flex().flex_col().gap_4().pr_3().pb_2().children(body)),
                    ),
            );
        drag::follow(root, true, cx)
    }
}

/// The heading over a tab's settings.
fn title(text: impl Into<SharedString>) -> AnyElement {
    div()
        .px_1()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .child(text.into())
        .into_any_element()
}
