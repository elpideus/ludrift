//! Two sections of Ludrift's Settings: Sync (the folder the library syncs through with your other
//! computers: `sync.*`) and Pictures (where logos sit, what no store has, SteamGridDB with your own
//! key and the kinds it comes first for: `art.*`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::{error_note, pick, setting};
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::pictures::place_name;
use crate::theme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use ludrift_core::prefs::LogoPlace;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// A settings row as [`crate::help::row`] lays it out, with its words built by hand: for a line
/// under the name that a label can't make (a folder to open, a path cut in the middle).
pub(crate) fn row_of(what: Vec<AnyElement>, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(48.))
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(what),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(control),
        )
        .into_any_element()
}

/// A settings row while it's on its way: its name, a line under it when it has one, its control.
pub(crate) fn row_shape(detail: bool) -> AnyElement {
    let (high, words): (f32, &[f32]) = if detail {
        (61., &[0.25, 0.4])
    } else {
        (48., &[0.25])
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(high))
        .px_3()
        .border_t_1()
        .border_color(theme::edge())
        .child(div().flex_1().child(fade::lines(words)))
        .child(fade::bone().w(px(56.)).h(px(24.)).flex_none())
        .into_any_element()
}

/// A line of text on a card while it's on its way (a [`crate::help::note`]).
pub(crate) fn note_shape() -> AnyElement {
    div()
        .flex()
        .items_center()
        .h(px(37.))
        .px_3()
        .border_t_1()
        .border_color(theme::edge())
        .child(fade::lines(&[0.3]))
        .into_any_element()
}

/// Sync while it's asked: the folder's row.
fn sync_shape() -> AnyElement {
    crate::help::rows()
        .child(row_shape(true))
        .into_any_element()
}

/// Pictures while they're asked: the logos' place, other sources, the key, the line over the kinds,
/// the four of them.
fn pictures_shape() -> AnyElement {
    crate::help::rows()
        .children((0..3).map(|_| row_shape(false)))
        .child(note_shape())
        .children((0..4).map(|_| row_shape(false)))
        .into_any_element()
}

/// Game profiles while they're asked: the three rows.
fn profiles_shape() -> AnyElement {
    crate::help::rows()
        .child(row_shape(true))
        .child(row_shape(false))
        .child(row_shape(false))
        .into_any_element()
}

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
        let list = crate::help::rows();
        let Some(status) = self.status.clone() else {
            // no answer yet: its shape; a failed one: why
            let failed = self.error.is_some().then(|| {
                list.children(error_note(self.error.as_ref()))
                    .into_any_element()
            });
            return fade::swap("sync-rows", failed, sync_shape).into_any_element();
        };
        let choose = controls::button("sync-choose")
            .ghost()
            .small()
            .label(t("more-settings-choose"))
            .loading(self.busy)
            .off(self.busy)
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
                    controls::button("sync-stop")
                        .ghost()
                        .small()
                        .label(t("more-settings-sync-stop"))
                        .off(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set(String::new(), cx))),
                )
            });
        let others = status.folder.is_some().then(|| {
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
            }
        });
        let folder = match &status.folder {
            None => setting(
                t("more-settings-sync-folder"),
                t("more-settings-sync-off"),
                t("more-settings-sync-about"),
                control,
            ),
            Some(f) => {
                let name = t("more-settings-sync-folder");
                let name = div()
                    .flex()
                    .child(Label::new(name, name).help(t("more-settings-sync-about")));
                let path = f.display().to_string();
                let place = div().flex().child(
                    crate::pages::folder_link("sync-folder", &path).text_color(theme::text_dim()),
                );
                row_of(
                    vec![name.into_any_element(), place.into_any_element()],
                    control,
                )
            }
        };
        let rows = list
            .child(folder)
            .children(others.map(|o| crate::help::note(o, theme::text_dim())))
            .children(error_note(self.error.as_ref()))
            .into_any_element();
        fade::swap("sync-rows", Some(rows), sync_shape).into_any_element()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ArtSettings {
    steamgriddb_key: bool,
    steamgriddb_first: Vec<String>,
    /// What no store has is looked for elsewhere, and how many games are still to look at.
    elsewhere: bool,
    left: usize,
    /// Why SteamGridDB couldn't be asked.
    trouble: Option<String>,
    logo_place: LogoPlace,
}

/// How often it's asked how far the search for missing pictures is, while one goes on.
const LOOK: std::time::Duration = std::time::Duration::from_secs(3);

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
    /// It's asked again soon how far the search is.
    waiting: bool,
}

impl PictureSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> PictureSettings {
        let s = PictureSettings {
            engine,
            art: None,
            key: None,
            error: None,
            note: None,
            waiting: false,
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
            |this: &mut PictureSettings, r: Result<ArtSettings, String>, cx| match r {
                Ok(a) => {
                    if a.left > 0 && !std::mem::replace(&mut this.waiting, true) {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(LOOK).await;
                            this.update(cx, |this, cx| {
                                this.waiting = false;
                                this.load(cx);
                            })
                            .ok();
                        })
                        .detach();
                    }
                    this.art = Some(a);
                }
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// Looks for what no store has, now that more can be found. It goes on by itself; the window
    /// shows each one as it's found.
    fn search(&mut self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "art.look",
            json!({}),
            cx,
            |this: &mut PictureSettings, _: Result<Value, String>, cx| this.load(cx),
        );
        // it has counted the games by then
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOOK / 3).await;
            this.update(cx, |this, cx| this.load(cx)).ok();
        })
        .detach();
    }

    fn act(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.error = None;
        self.note = None;
        let finds_more = (action == "art.elsewhere" && input["on"] == true)
            || (action == "art.key" && input["key"] != "");
        data::call(
            &self.engine,
            action,
            input,
            cx,
            move |this: &mut PictureSettings, r: Result<Value, String>, cx| {
                match r {
                    Ok(_) if action == "art.update" => this.note = Some("more-settings-fetched"),
                    Ok(_) if finds_more => this.search(cx),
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
        let list = crate::help::rows();
        let Some(art) = self.art.clone() else {
            let failed = self.error.is_some().then(|| {
                list.children(error_note(self.error.as_ref()))
                    .into_any_element()
            });
            return fade::swap("picture-rows", failed, pictures_shape).into_any_element();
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
        let entity = cx.entity().downgrade();
        let place = art.logo_place;
        let place_row = setting(
            t("more-settings-logo-place"),
            "",
            t("more-settings-logo-place-help"),
            controls::button("art-logo-place")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(place_name(place))
                .dropdown_menu(move |mut menu, _, _| {
                    for p in [LogoPlace::Maker, LogoPlace::BottomLeft, LogoPlace::Center] {
                        let entity = entity.clone();
                        menu =
                            menu.item(controls::menu_choice(place_name(p), p == place).on_click(
                                move |_, _, cx| {
                                    let input = json!({ "place": p });
                                    entity
                                        .update(cx, |this, cx| {
                                            if let Some(a) = &mut this.art {
                                                a.logo_place = p;
                                            }
                                            this.act("art.logo-place", input, cx)
                                        })
                                        .ok();
                                },
                            ));
                    }
                    menu
                }),
        );
        let left = match art.left {
            0 => String::new(),
            n => tf("more-settings-elsewhere-left", &[("count", n.into())]),
        };
        let elsewhere_row = setting(
            t("more-settings-elsewhere"),
            if art.elsewhere { &left } else { "" },
            t("more-settings-elsewhere-help"),
            controls::switch("art-elsewhere")
                .checked(art.elsewhere)
                .on_click(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(a) = &mut this.art {
                        a.elsewhere = *on;
                    }
                    this.act("art.elsewhere", json!({ "on": on }), cx)
                })),
        );
        let wants_key = art.elsewhere && !art.steamgriddb_key;
        let trouble = art.trouble.clone().filter(|_| art.elsewhere);
        let key_row = if art.steamgriddb_key {
            setting(
                t("more-settings-key"),
                t("more-settings-key-kept"),
                t("more-settings-key-where"),
                controls::button("art-key-forget")
                    .ghost()
                    .small()
                    .label(t("more-settings-key-forget"))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.act("art.key", json!({ "key": "" }), cx)),
                    ),
            )
        } else {
            setting(
                t("more-settings-key"),
                "",
                t("more-settings-key-where"),
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(200.))
                            .child(Input::new(&key).small().mask_toggle()),
                    )
                    .child(
                        controls::button("art-key-save")
                            .small()
                            .label(t("more-settings-key-save"))
                            .off(!typed)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let value = key.read(cx).value().trim().to_string();
                                key.update(cx, |k, cx| k.set_value("", window, cx));
                                this.act("art.key", json!({ "key": value }), cx);
                            })),
                    ),
            )
        };
        let switches = KINDS.iter().map(|&(kind, label)| {
            let on = art.steamgriddb_first.iter().any(|k| k == kind);
            setting(
                t(label),
                "",
                "",
                controls::switch(SharedString::from(format!("art-first-{kind}")))
                    .checked(on && art.steamgriddb_key)
                    .off(!art.steamgriddb_key)
                    .on_click(
                        cx.listener(move |this, on: &bool, _, cx| this.set_first(kind, *on, cx)),
                    ),
            )
        });
        let rows = list
            .child(place_row)
            .child(elsewhere_row)
            .children(
                wants_key.then(|| help::note(t("more-settings-elsewhere-key"), theme::text_dim())),
            )
            .children(trouble.map(|e| help::note(e, theme::warning())))
            .child(key_row)
            .child(crate::help::note(
                t("more-settings-first"),
                theme::text_dim(),
            ))
            .children(switches)
            .when(
                art.steamgriddb_key && !art.steamgriddb_first.is_empty(),
                |d| {
                    d.child(crate::help::plain(
                        controls::button("art-update")
                            .ghost()
                            .small()
                            .label(t("more-settings-fetch-now"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.act("art.update", json!({ "only_missing": false }), cx)
                            })),
                    ))
                },
            )
            .children(
                self.note
                    .map(|n| crate::help::note(t(n), theme::text_dim())),
            )
            .children(error_note(self.error.as_ref()))
            .into_any_element();
        fade::swap("picture-rows", Some(rows), pictures_shape).into_any_element()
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
        let list = crate::help::rows();
        let Some(l) = self.list.clone() else {
            let failed = self.error.is_some().then(|| {
                list.children(error_note(self.error.as_ref()))
                    .into_any_element()
            });
            return fade::swap("profile-rows", failed, profiles_shape).into_any_element();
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
        let rows = list
            .child(setting(
                t("more-settings-profiles"),
                state,
                "",
                controls::button("profiles-update")
                    .ghost()
                    .small()
                    .label(t("more-settings-profiles-update"))
                    .loading(self.busy)
                    .off(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.update(cx))),
            ))
            .child(setting(
                t("more-settings-profiles-auto"),
                "",
                t("more-settings-profiles-auto-what"),
                controls::switch("profiles-auto")
                    .checked(l.automatic)
                    .on_click(cx.listener(|this, on: &bool, _, cx| this.set_automatic(*on, cx))),
            ))
            .when(!l.waiting.is_empty() && !l.automatic, |d| {
                let names: Vec<&str> = l.waiting.iter().map(|w| w.name.as_str()).collect();
                d.child(crate::help::note(
                    tf(
                        "more-settings-profiles-waiting",
                        &[("names", names.join(", ").into())],
                    ),
                    theme::accent(),
                ))
            })
            .child(setting(
                t("more-settings-profiles-share"),
                "",
                t("more-settings-profiles-share-how"),
                controls::button("profiles-repository")
                    .ghost()
                    .small()
                    .label(t("more-settings-profiles-open"))
                    .on_click(move |_, _, _| crate::pages::open(&repository)),
            ))
            .children(
                self.note
                    .clone()
                    .map(|n| crate::help::note(n, theme::text_dim())),
            )
            .children(error_note(self.error.as_ref()))
            .into_any_element();
        fade::swap("profile-rows", Some(rows), profiles_shape).into_any_element()
    }
}
