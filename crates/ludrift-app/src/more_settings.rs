//! Two sections of Ludrift's Settings: Sync (the folder the library syncs through with your other
//! computers: `sync.*`) and Pictures (SteamGridDB with your own key, the kinds it comes first for:
//! `art.*`).

use crate::data;
use crate::downloads::{error_line, pick, setting, short};
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString, Window,
    div, prelude::*,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct SyncStatus {
    folder: Option<PathBuf>,
    others: Vec<String>,
}

/// The Sync section.
pub struct SyncSettings {
    engine: Arc<Engine>,
    status: Option<SyncStatus>,
    error: Option<String>,
    busy: bool,
}

impl SyncSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> SyncSettings {
        let s = SyncSettings {
            engine,
            status: None,
            error: None,
            busy: false,
        };
        s.load(cx);
        s
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "sync.status",
            Value::Null,
            cx,
            |this: &mut SyncSettings, r: Result<SyncStatus, String>, _| match r {
                Ok(s) => this.status = Some(s),
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// Syncs through this folder from now on (empty: stops syncing).
    fn set(&mut self, folder: String, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        data::call(
            &self.engine,
            "sync.set",
            json!({ "folder": folder }),
            cx,
            |this: &mut SyncSettings, r: Result<Value, String>, cx| {
                this.busy = false;
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load(cx);
            },
        );
        cx.notify();
    }
}

impl Render for SyncSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div().flex().flex_col().gap_2();
        let Some(status) = self.status.clone() else {
            return list.children(error_line(self.error.as_ref()));
        };
        let about = match &status.folder {
            Some(f) => short(f),
            None => t("more-settings-sync-off").into(),
        };
        let choose = Button::new("sync-choose")
            .ghost()
            .small()
            .label(t("more-settings-choose"))
            .loading(self.busy)
            .disabled(self.busy)
            .on_click(cx.listener(|_, _, _, cx| {
                pick(
                    false,
                    t("more-settings-sync-prompt"),
                    cx,
                    |this: &mut SyncSettings, r, cx| match r {
                        Ok(folder) => this.set(folder.display().to_string(), cx),
                        Err(e) => {
                            this.error = Some(e);
                            cx.notify();
                        }
                    },
                )
            }));
        let control = div()
            .flex()
            .gap_1()
            .child(choose)
            .when(status.folder.is_some(), |d| {
                d.child(
                    Button::new("sync-stop")
                        .ghost()
                        .small()
                        .label(t("more-settings-sync-stop"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set(String::new(), cx))),
                )
            });
        list.child(
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("more-settings-sync-about")),
        )
        .child(setting(t("more-settings-sync-folder"), about, control))
        .when(status.folder.is_some(), |d| {
            d.child(div().text_xs().text_color(theme::text_dim()).child(
                if status.others.is_empty() {
                    t("more-settings-sync-alone").to_string()
                } else {
                    tf(
                        "more-settings-sync-others",
                        &[
                            ("count", status.others.len().into()),
                            ("names", status.others.join(", ").into()),
                        ],
                    )
                },
            ))
        })
        .children(error_line(self.error.as_ref()))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ArtSettings {
    steamgriddb_key: bool,
    steamgriddb_first: Vec<String>,
}

/// The kinds of pictures, and how the Pictures section names them.
const KINDS: [(&str, &str); 4] = [
    ("cover", "more-settings-covers"),
    ("hero", "more-settings-backgrounds"),
    ("logo", "more-settings-logos"),
    ("icon", "more-settings-icons"),
];

/// The Pictures section.
pub struct PictureSettings {
    engine: Arc<Engine>,
    art: Option<ArtSettings>,
    /// The key being typed (made on the first draw: an input needs the window).
    key: Option<Entity<InputState>>,
    error: Option<String>,
    note: Option<&'static str>,
}

impl PictureSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> PictureSettings {
        let s = PictureSettings {
            engine,
            art: None,
            key: None,
            error: None,
            note: None,
        };
        s.load(cx);
        s
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "art.settings",
            Value::Null,
            cx,
            |this: &mut PictureSettings, r: Result<ArtSettings, String>, _| match r {
                Ok(a) => this.art = Some(a),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn act(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.error = None;
        self.note = None;
        data::call(
            &self.engine,
            action,
            input,
            cx,
            move |this: &mut PictureSettings, r: Result<Value, String>, cx| {
                match r {
                    Ok(_) if action == "art.update" => this.note = Some("more-settings-fetched"),
                    Ok(_) => {}
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
            },
        );
        cx.notify();
    }

    fn set_first(&mut self, kind: &str, on: bool, cx: &mut Context<Self>) {
        let mut kinds = self
            .art
            .as_ref()
            .map(|a| a.steamgriddb_first.clone())
            .unwrap_or_default();
        kinds.retain(|k| k != kind);
        if on {
            kinds.push(kind.to_string());
        }
        self.act("art.sources", json!({ "steamgriddb_first": kinds }), cx);
    }
}

impl Render for PictureSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div().flex().flex_col().gap_2();
        let Some(art) = self.art.clone() else {
            return list.children(error_line(self.error.as_ref()));
        };
        let key = self
            .key
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(t("more-settings-key-hint"))
                        .masked(true)
                })
            })
            .clone();
        let typed = !key.read(cx).value().trim().is_empty();
        let key_row = if art.steamgriddb_key {
            setting(
                t("more-settings-key"),
                t("more-settings-key-kept"),
                Button::new("art-key-forget")
                    .ghost()
                    .small()
                    .label(t("more-settings-key-forget"))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.act("art.key", json!({ "key": "" }), cx)),
                    ),
            )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(t("more-settings-key")))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(t("more-settings-key-where")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&key).small().mask_toggle()))
                        .child(
                            Button::new("art-key-save")
                                .small()
                                .label(t("more-settings-key-save"))
                                .disabled(!typed)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let value = key.read(cx).value().trim().to_string();
                                    key.update(cx, |k, cx| k.set_value("", window, cx));
                                    this.act("art.key", json!({ "key": value }), cx);
                                })),
                        ),
                )
                .into_any_element()
        };
        let switches =
            KINDS.iter().map(|&(kind, label)| {
                let on = art.steamgriddb_first.iter().any(|k| k == kind);
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_sm().child(t(label)))
                    .child(
                        Switch::new(SharedString::from(format!("art-first-{kind}")))
                            .checked(on && art.steamgriddb_key)
                            .disabled(!art.steamgriddb_key)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.set_first(kind, *on, cx)
                            })),
                    )
            });
        list.child(key_row)
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("more-settings-first")),
            )
            .children(switches)
            .when(
                art.steamgriddb_key && !art.steamgriddb_first.is_empty(),
                |d| {
                    d.child(
                        div().flex().child(
                            Button::new("art-update")
                                .ghost()
                                .small()
                                .label(t("more-settings-fetch-now"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.act("art.update", json!({ "only_missing": false }), cx)
                                })),
                        ),
                    )
                },
            )
            .children(self.note.map(|n| {
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t(n))
                    .into_any_element()
            }))
            .children(error_line(self.error.as_ref()))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ProfileList {
    updated: Option<u64>,
    automatic: bool,
    profiles: Vec<Value>,
    waiting: Vec<WaitingProfile>,
    repository: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct WaitingProfile {
    name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Updated {
    new: Vec<String>,
    updates: Vec<String>,
}

/// The Game profiles section: the community's profiles (`profiles.*`), when they were last
/// downloaded, and whether their updates are taken as they come.
pub struct ProfileSettings {
    engine: Arc<Engine>,
    list: Option<ProfileList>,
    /// Downloading now.
    busy: bool,
    error: Option<String>,
    note: Option<String>,
}

impl ProfileSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> ProfileSettings {
        let s = ProfileSettings {
            engine,
            list: None,
            busy: false,
            error: None,
            note: None,
        };
        s.load(cx);
        s
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "profiles.list",
            Value::Null,
            cx,
            |this: &mut ProfileSettings, r: Result<ProfileList, String>, _| match r {
                Ok(l) => this.list = Some(l),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.note = None;
        data::call(
            &self.engine,
            "profiles.update",
            Value::Null,
            cx,
            |this: &mut ProfileSettings, r: Result<Updated, String>, cx| {
                this.busy = false;
                match r {
                    Ok(u) if u.new.is_empty() && u.updates.is_empty() => {
                        this.note = Some(t("more-settings-profiles-current").into())
                    }
                    Ok(u) => {
                        this.note = Some(tf(
                            "more-settings-profiles-got",
                            &[
                                ("new", u.new.len().into()),
                                ("updates", u.updates.len().into()),
                            ],
                        ))
                    }
                    Err(e) => this.error = Some(e),
                }
                this.load(cx);
            },
        );
        cx.notify();
    }

    fn set_automatic(&mut self, on: bool, cx: &mut Context<Self>) {
        self.error = None;
        data::call(
            &self.engine,
            "profiles.automatic",
            json!({ "on": on }),
            cx,
            |this: &mut ProfileSettings, r: Result<Value, String>, cx| {
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load(cx);
            },
        );
    }
}

impl Render for ProfileSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div().flex().flex_col().gap_2();
        let Some(l) = self.list.clone() else {
            return list.children(error_line(self.error.as_ref()));
        };
        let state = match l.updated {
            Some(at) => tf(
                "more-settings-profiles-count",
                &[
                    ("count", l.profiles.len().into()),
                    (
                        "ago",
                        match crate::notices::now().saturating_sub(at) {
                            0..60 => t("more-settings-profiles-just").to_string(),
                            _ => crate::notices::ago(at, crate::notices::now()),
                        }
                        .into(),
                    ),
                ],
            ),
            None => t("more-settings-profiles-never").into(),
        };
        let repository = l.repository.clone();
        list.child(setting(
            t("more-settings-profiles"),
            state,
            Button::new("profiles-update")
                .ghost()
                .small()
                .label(t("more-settings-profiles-update"))
                .loading(self.busy)
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.update(cx))),
        ))
        .child(setting(
            t("more-settings-profiles-auto"),
            t("more-settings-profiles-auto-what"),
            Switch::new("profiles-auto")
                .checked(l.automatic)
                .on_click(cx.listener(|this, on: &bool, _, cx| this.set_automatic(*on, cx))),
        ))
        .when(!l.waiting.is_empty() && !l.automatic, |d| {
            let names: Vec<&str> = l.waiting.iter().map(|w| w.name.as_str()).collect();
            d.child(div().text_xs().text_color(theme::accent()).child(tf(
                "more-settings-profiles-waiting",
                &[("names", names.join(", ").into())],
            )))
        })
        .child(setting(
            t("more-settings-profiles-share"),
            t("more-settings-profiles-share-how"),
            Button::new("profiles-repository")
                .ghost()
                .small()
                .label(t("more-settings-profiles-open"))
                .on_click(move |_, _, _| crate::pages::open(&repository)),
        ))
        .children(self.note.clone().map(|n| {
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(n)
                .into_any_element()
        }))
        .children(error_line(self.error.as_ref()))
    }
}
