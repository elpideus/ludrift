//! Over a game's settings: the preset it uses, its community profile (an update that waits, its
//! notes), and sharing its settings as one.

use crate::controls;
use crate::data;
use crate::game_page::SettingsPage;
use crate::game_settings::GameSettings;
use crate::help;
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString,
    Window, div, prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// What's asked under the Preset button.
pub(crate) enum PresetAsk {
    /// A name: for a new preset of the game's settings, or for this one (renamed).
    Name {
        input: Entity<InputState>,
        rename: Option<String>,
    },
    /// Whether to delete this one.
    Delete(String),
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

impl GameSettings {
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
    pub(crate) fn fetch_build(&mut self, build: String, cx: &mut Context<Self>) {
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
                                &[("build", this.build_words(&build).into())],
                            )
                            .into(),
                        );
                        // asked for by its release tag, it may be listed under another name: the
                        // game (its preset) names it so from now on. A source's latest stays that.
                        let listed = got["id"].as_str().filter(|n| *n != build);
                        match listed.filter(|_| got["latest"] != true) {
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

    /// A build by its choice's words: a source's latest is saved as the source's id.
    fn build_words(&self, build: &str) -> String {
        let settings = self.page.iter().flat_map(|p| &p.settings);
        let mut choices = settings
            .filter(|s| s.key == "runtime")
            .flat_map(|s| &s.choices);
        let choice = choices.find(|c| c.value == build);
        choice.map_or_else(|| build.to_string(), |c| c.label.clone())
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
    pub(crate) fn preset_name(&self, id: &str) -> String {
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
        let picker = controls::button("game-settings-preset")
            .outline()
            .small()
            .label(label)
            .dropdown_caret(true)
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
                    controls::menu_choice(t("game-settings-preset-none"), picked.is_none())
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
                        controls::menu_choice(label, picked.as_deref() == Some(p.id.as_str()))
                            .on_click(pick(Some(p.id.clone()))),
                    );
                }
                menu = menu.separator();
                let save = entity.clone();
                menu = menu.item(
                    controls::menu_item(IconName::Plus, t("game-settings-preset-save"), false)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |p, cx| p.ask_name(None, window, cx)).ok();
                        }),
                );
                if let (Some(id), Some(name)) = (&own, &own_name) {
                    let (rename, id_r) = (entity.clone(), id.clone());
                    menu = menu.item(
                        controls::menu_item(
                            Icon::new(Lucide::Pencil),
                            tf(
                                "game-settings-preset-rename",
                                &[("preset", name.as_str().into())],
                            ),
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            rename
                                .update(cx, |p, cx| p.ask_name(Some(id_r.clone()), window, cx))
                                .ok();
                        }),
                    );
                    let (delete, id_d) = (entity.clone(), id.clone());
                    menu = menu.separator().item(
                        controls::menu_item(
                            Icon::new(Lucide::Trash),
                            tf(
                                "game-settings-preset-delete",
                                &[("preset", name.as_str().into())],
                            ),
                            true,
                        )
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
            controls::button("game-settings-share")
                .ghost()
                .small()
                .label(t("game-settings-share"))
                .dropdown_caret(true)
                .tooltip(t("game-settings-share-tip"))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for (how, icon, words) in [
                        (Share::Copy, Lucide::Copy, "game-settings-share-copy"),
                        (Share::Save, Lucide::FileDown, "game-settings-share-save"),
                        (
                            Share::Submit,
                            Lucide::ExternalLink,
                            "game-settings-share-submit",
                        ),
                    ] {
                        let entity = entity.clone();
                        menu = menu.item(
                            controls::menu_item(Icon::new(icon), t(words), false).on_click(
                                move |_, _, cx| {
                                    entity.update(cx, |p, cx| p.share(how, cx)).ok();
                                },
                            ),
                        );
                    }
                    menu
                })
        });
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                // room for the name and its (i): a label takes all it's given
                .child(
                    div().flex_none().w(px(72.)).child(
                        help::Label::new(
                            "game-settings-preset-label",
                            t("game-settings-preset-word"),
                        )
                        .help(t("game-settings-preset-help")),
                    ),
                )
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
                help::card()
                    .mb_2()
                    .p_3()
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
                                controls::button("game-settings-update-take")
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
                            .map(|l| div().text_sm().text_color(theme::text_soft()).child(l)),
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
                    controls::button("game-settings-update-undo")
                        .ghost()
                        .small()
                        .label(t("game-settings-update-undo"))
                        .on_click(cx.listener(|this, _, _, cx| this.profile_update(false, cx))),
                )
                .into_any_element()
        })
    }

    /// A preset's name, or whether to delete it, asked under the Preset button.
    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.asking.as_ref()?;
        let cancel = controls::button("game-settings-preset-cancel")
            .label(t("game-settings-preset-cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.asking = None;
                cx.notify();
            }));
        Some(match ask {
            PresetAsk::Name { input, rename } => div()
                .flex()
                .items_center()
                .gap_2()
                // room for the ring around the box: what scrolls cuts it off
                .pl(px(3.))
                .child(div().flex_1().child(Input::new(input).small()))
                .child(cancel.ghost().small())
                .child(
                    controls::button("game-settings-preset-name-save")
                        .primary()
                        .small()
                        .label(if rename.is_some() {
                            t("game-settings-preset-rename-button")
                        } else {
                            t("game-settings-preset-save-button")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.name_given(cx))),
                )
                .into_any_element(),
            PresetAsk::Delete(id) => {
                let id = id.clone();
                let ask = help::question(
                    tf(
                        "game-settings-preset-delete-ask",
                        &[
                            ("preset", self.preset_name(&id).into()),
                            ("game", self.name.as_str().into()),
                        ],
                    ),
                    cancel,
                    controls::button("game-settings-preset-delete-yes")
                        .label(t("game-settings-preset-delete-button"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.delete_preset(id.clone(), cx)),
                        ),
                );
                help::card()
                    .child(help::rows().child(ask))
                    .into_any_element()
            }
        })
    }

    /// What's over the settings themselves: the preset and Share, what they did, a profile update, the
    /// profile's notes.
    pub(crate) fn over(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut top: Vec<AnyElement> = Vec::new();
        top.extend(self.tools(cx));
        top.extend(self.question(cx));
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
                    .text_sm()
                    .text_color(theme::text_soft())
                    .child(tf(
                        "game-settings-build-getting",
                        &[("build", self.build_words(build).into())],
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
                            .text_sm()
                            .text_color(theme::text_soft())
                            .child(tf(
                                "game-settings-build-missing",
                                &[
                                    ("build", self.build_words(&build).into()),
                                    ("game", self.name.as_str().into()),
                                ],
                            )),
                    )
                    .child(
                        controls::button("game-settings-build-get")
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
        if let Some(page) = &self.page {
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
                    help::card()
                        .px_3()
                        .py_2()
                        .gap_1()
                        .text_sm()
                        .text_color(theme::text_soft())
                        .children(lines.into_iter().map(|l| div().child(l)))
                        .into_any_element(),
                );
            }
        }

        top
    }
}
