//! Two sections of Ludrift's Settings: Sync (the folder the library syncs through with your other
//! computers: `sync.*`) and Pictures (where logos sit, what no store has, SteamGridDB with your own
//! key and the kinds it comes first for: `art.*`).

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::{error_note, pick, setting};
use crate::fade;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::menus;
use crate::pictures::place_name;
use crate::prefs_panel::{menu_row, reset};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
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

/// The words the settings' search finds the Sync and Game profiles sections by.
pub(crate) const SYNC_WORDS: [&str; 2] = ["more-settings-sync-folder", "more-settings-sync-about"];
pub(crate) const PROFILE_WORDS: [&str; 6] = [
    "more-settings-profiles",
    "more-settings-profiles-about",
    "more-settings-profiles-auto",
    "more-settings-profiles-auto-what",
    "more-settings-profiles-share",
    "more-settings-profiles-share-how",
];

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
    /// The folder isn't there now (its drive is away, or it was moved).
    missing: bool,
    error: Option<String>,
    busy: bool,
}

impl SyncSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> SyncSettings {
        let s = SyncSettings {
            engine,
            status: None,
            missing: false,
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
            |this: &mut SyncSettings, r: Result<SyncStatus, String>, cx| match r {
                Ok(s) => {
                    this.look_for(s.folder.clone(), cx);
                    this.status = Some(s);
                }
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// Whether the folder is there, off the window's thread: it may be on a drive that's slow.
    fn look_for(&self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let missing = cx
                .background_executor()
                .spawn(async move { folder.is_some_and(|f| !f.is_dir()) })
                .await;
            this.update(cx, |this, cx| {
                this.missing = missing;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks for the folder with the desktop's folder picker.
    fn choose(cx: &mut Context<Self>) {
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
    }

    /// The folder row's right-click menu: what its buttons do, and its folder.
    fn menu(&self, row: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let folder = self
            .status
            .as_ref()
            .and_then(|s| s.folder.as_ref())
            .map(|f| f.display().to_string());
        let (this, missing, busy) = (cx.entity().downgrade(), self.missing, self.busy);
        menus::context(div().id("sync-folder-row").child(row), move |menu, _, _| {
            let chooses = this.clone();
            let mut menu = menu.item(
                controls::menu_item(
                    Icon::new(Lucide::FolderInput),
                    t("more-settings-choose"),
                    false,
                )
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    chooses.update(cx, |_, cx| Self::choose(cx)).ok();
                }),
            );
            let Some(folder) = folder.clone() else {
                return menu.item(menus::copy_item(
                    t("prefs-panel-copy-name"),
                    t("more-settings-sync-folder"),
                ));
            };
            if !missing {
                menu = menu.item(menus::folder_item(folder.clone()));
            }
            let stops = this.clone();
            menu.item(menus::copy_item(t("prefs-panel-copy-path"), folder))
                .item(PopupMenuItem::separator())
                .item(
                    controls::menu_item(
                        Icon::new(IconName::Close),
                        t("more-settings-sync-stop-item"),
                        false,
                    )
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        stops
                            .update(cx, |this, cx| this.set(String::new(), cx))
                            .ok();
                    }),
                )
        })
        .into_any_element()
    }

    /// Syncs through this folder from now on (empty: stops syncing).
    fn set(&mut self, folder: String, cx: &mut Context<Self>) {
        // the folder picker or a menu may have been open since before
        if self.busy {
            return;
        }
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
            .outline()
            .small()
            .label(t("more-settings-choose"))
            .loading(self.busy)
            .off(self.busy)
            .on_click(cx.listener(|_, _, _, cx| Self::choose(cx)));
        let control = div()
            .flex()
            .gap_1()
            .child(choose)
            .when(status.folder.is_some(), |d| {
                d.child(
                    controls::button("sync-stop")
                        .outline()
                        .small()
                        .label(t("more-settings-sync-stop"))
                        .tooltip(t("more-settings-sync-stop-tip"))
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
        let advice = match (&status.folder, self.missing) {
            (None, _) => Some(t("more-settings-sync-advice")),
            (Some(_), true) => Some(t("more-settings-sync-missing")),
            _ => None,
        };
        let rows = list
            .child(self.menu(folder, cx))
            .children(advice.map(|a| crate::help::advice("sync-advice", a, None)))
            .children(others.map(|o| crate::help::note(o, theme::text_soft())))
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
    name_with_logo: bool,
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
        // (nothing to choose while the logos sit elsewhere)
        let name_row = (place == LogoPlace::Center).then(|| {
            setting(
                t("more-settings-name-with-logo"),
                "",
                t("more-settings-name-with-logo-help"),
                controls::switch("art-name-with-logo")
                    .checked(art.name_with_logo)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(a) = &mut this.art {
                            a.name_with_logo = *on;
                        }
                        this.act("art.name-with-logo", json!({ "on": on }), cx)
                    })),
            )
        });
        let left = match art.left {
            _ if !art.elsewhere => String::new(),
            0 if !art.steamgriddb_key => t("more-settings-elsewhere-key").into(),
            0 => String::new(),
            n => tf("more-settings-elsewhere-left", &[("count", n.into())]),
        };
        let elsewhere_row = setting(
            t("more-settings-elsewhere"),
            &left,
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
        let trouble = art.trouble.clone().filter(|_| art.elsewhere);
        let key_row = if art.steamgriddb_key {
            setting(
                t("more-settings-key"),
                t("more-settings-key-kept"),
                t("more-settings-key-where"),
                controls::button("art-key-forget")
                    .outline()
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
                            .outline()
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
            .children(name_row)
            .child(elsewhere_row)
            .children(trouble.map(|e| help::note(e, theme::warning())))
            .child(key_row)
            .child(crate::help::note(
                t(match art.steamgriddb_key {
                    true => "more-settings-first",
                    false => "more-settings-first-no-key",
                }),
                theme::text_soft(),
            ))
            .children(switches)
            .when(
                art.steamgriddb_key && !art.steamgriddb_first.is_empty(),
                |d| {
                    d.child(crate::help::plain(
                        controls::button("art-update")
                            .outline()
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
                    .map(|n| crate::help::note(t(n), theme::text_soft())),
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
        let community = setting(
            t("more-settings-profiles"),
            state,
            t("more-settings-profiles-about"),
            controls::button("profiles-update")
                .outline()
                .small()
                .label(t("more-settings-profiles-update"))
                .loading(self.busy)
                .off(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.update(cx))),
        );
        let (this, busy, site) = (cx.entity().downgrade(), self.busy, repository.clone());
        let community = menus::context(
            div().id("profiles-community-row").child(community),
            move |mut menu, _, _| {
                if !busy {
                    let this = this.clone();
                    menu = menu.item(
                        controls::menu_item(
                            Icon::new(Lucide::RefreshCw),
                            t("more-settings-profiles-update"),
                            false,
                        )
                        .on_click(move |_, _, cx| {
                            this.update(cx, |p, cx| p.update(cx)).ok();
                        }),
                    );
                }
                menus::link_items(menu, site.clone())
            },
        );
        let automatic = menu_row(
            "profiles-auto-row",
            setting(
                t("more-settings-profiles-auto"),
                "",
                t("more-settings-profiles-auto-what"),
                controls::switch("profiles-auto")
                    .checked(l.automatic)
                    .on_click(cx.listener(|this, on: &bool, _, cx| this.set_automatic(*on, cx))),
            ),
            t("more-settings-profiles-auto"),
            reset(l.automatic, cx, |p: &mut Self, cx| {
                p.set_automatic(false, cx)
            }),
        );
        let rows = list
            .child(community)
            .child(automatic)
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
            .child({
                let page = repository.clone();
                let share = setting(
                    t("more-settings-profiles-share"),
                    "",
                    t("more-settings-profiles-share-how"),
                    controls::button("profiles-repository")
                        .outline()
                        .small()
                        .label(t("more-settings-profiles-open"))
                        .on_click(move |_, _, _| crate::pages::open(&page)),
                );
                menus::context(
                    div().id("profiles-share-row").child(share),
                    move |menu, _, _| menus::link_items(menu, repository.clone()),
                )
            })
            .children(
                self.note
                    .clone()
                    .map(|n| crate::help::note(n, theme::text_soft())),
            )
            .children(error_note(self.error.as_ref()))
            .into_any_element();
        fade::swap("profile-rows", Some(rows), profiles_shape).into_any_element()
    }
}
