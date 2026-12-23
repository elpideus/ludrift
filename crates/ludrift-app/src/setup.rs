//! The first-start setup (SPEC.md section 8): Ludrift's own launchers (install Ludrift's Steam and
//! sign in once; sign in to Epic Games and GOG), moving games in from other launchers (only when the
//! user presses the button; then each moved game to check, and "Ludrift will take it from here"),
//! the main Ludrift folder, and a system check of what needs root.

use crate::controls::{self, Off as _};
use crate::data;
use crate::fade;
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, DismissEvent, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Deserialize)]
struct Check {
    check: String,
    ok: bool,
    fix: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct SteamStatus {
    installed: bool,
    account: Option<u32>,
}

/// A game another launcher installed (`migrate scan`).
#[derive(Clone, Debug, Deserialize)]
struct Candidate {
    id: String,
    name: String,
    launcher: String,
}

/// What moving one game did (`migrate move`).
#[derive(Clone, Debug, Deserialize)]
struct Moved {
    name: String,
    moved: bool,
    note: String,
}

/// Ludrift's own Twintail (`twintail status`).
#[derive(Clone, Debug, Default, Deserialize)]
struct TwintailStatus {
    installed: bool,
    /// System packages its window needs that are missing.
    missing: Vec<String>,
    games: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct SignIn {
    signed_in: bool,
    sign_in_page: String,
}

pub struct Setup {
    engine: Arc<Engine>,
    folder: Entity<InputState>,
    /// The folder's text arrived and is in the box.
    folder_shown: bool,
    folder_text: Option<String>,
    /// The system check, once it's done.
    checks: Option<Vec<Check>>,
    /// The launchers that have said how they stand (until then, shapes stand for it).
    read: HashSet<&'static str>,
    steam: SteamStatus,
    epic: SignIn,
    gog: SignIn,
    twintail: TwintailStatus,
    epic_code: Entity<InputState>,
    gog_code: Entity<InputState>,
    /// What's being done (steam, epic, gog), so its button waits.
    busy: Option<&'static str>,
    /// Launchers showing the paste-a-code fallback (epic, gog).
    paste: HashSet<&'static str>,
    /// A line under each launcher: what happened, or what went wrong.
    notes: HashMap<&'static str, String>,
    error: Option<String>,
    /// Games other launchers installed, that can move in.
    candidates: Vec<Candidate>,
    /// What moving them in did, once the user pressed the button.
    moved: Option<Vec<Moved>>,
}

impl EventEmitter<DismissEvent> for Setup {}

impl Setup {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Setup {
        let folder = cx.new(|cx| InputState::new(window, cx).placeholder("~/Games/Ludrift"));
        let epic_code =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("setup-epic-code-placeholder")));
        let gog_code =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("setup-gog-code-placeholder")));
        data::call(
            &engine,
            "setup.status",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<Value, String>, _| {
                this.folder_text = r
                    .ok()
                    .and_then(|v| v["folder"].as_str().map(str::to_string));
            },
        );
        data::call(
            &engine,
            "system.check",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<Vec<Check>, String>, _| {
                this.checks = Some(r.unwrap_or_default());
            },
        );
        let setup = Setup {
            engine,
            folder,
            folder_shown: false,
            folder_text: None,
            checks: None,
            read: HashSet::new(),
            steam: SteamStatus::default(),
            epic: SignIn::default(),
            gog: SignIn::default(),
            twintail: TwintailStatus::default(),
            epic_code,
            gog_code,
            busy: None,
            paste: HashSet::new(),
            notes: HashMap::new(),
            error: None,
            candidates: Vec::new(),
            moved: None,
        };
        setup.refresh(cx);
        setup.scan(cx);
        // Steam's sign-in happens in its own window: look again now and then
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                if this.update(cx, |s, cx| s.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        setup
    }

    fn refresh(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "steam.status",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<SteamStatus, String>, _| {
                this.read.insert("steam");
                if let Ok(s) = r {
                    this.steam = s;
                }
            },
        );
        data::call(
            &self.engine,
            "twintail.status",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<TwintailStatus, String>, _| {
                this.read.insert("twintail");
                if let Ok(s) = r {
                    this.twintail = s;
                }
            },
        );
        for (action, which) in [("epic.status", "epic"), ("gog.status", "gog")] {
            data::call(
                &self.engine,
                action,
                Value::Null,
                cx,
                move |this: &mut Setup, r: Result<SignIn, String>, _| {
                    this.read.insert(which);
                    if let Ok(s) = r {
                        match which {
                            "epic" => this.epic = s,
                            _ => this.gog = s,
                        }
                    }
                },
            );
        }
    }

    /// Runs one launcher's action, with a note under it when it's done.
    fn act(
        &mut self,
        which: &'static str,
        action: &'static str,
        input: Value,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.busy = Some(which);
        self.notes.remove(which);
        // the main folder first: launchers install into it
        let folder = self.folder.read(cx).value().to_string();
        data::call(
            &self.engine,
            "setup.folder",
            json!({ "folder": folder }),
            cx,
            move |this: &mut Setup, saved: Result<Value, String>, cx| {
                if let Err(e) = saved {
                    this.busy = None;
                    this.notes.insert(which, e);
                    cx.notify();
                    return;
                }
                data::call(
                    &this.engine,
                    action,
                    input,
                    cx,
                    move |this: &mut Setup, r: Result<Value, String>, cx| {
                        this.busy = None;
                        this.notes.insert(
                            which,
                            match r {
                                Ok(v) => v["next"].as_str().unwrap_or(done).to_string(),
                                Err(e) => e,
                            },
                        );
                        this.refresh(cx);
                    },
                );
            },
        );
        cx.notify();
    }

    /// Looks for games other launchers installed (reading only).
    fn scan(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "migrate.scan",
            Value::Null,
            cx,
            |this: &mut Setup, r: Result<Vec<Candidate>, String>, _| {
                this.candidates = r.unwrap_or_default();
            },
        );
    }

    /// Moves the found games in: only when the user presses the button.
    fn move_in(&mut self, cx: &mut Context<Self>) {
        self.busy = Some("move");
        let games: Vec<String> = self.candidates.iter().map(|c| c.id.clone()).collect();
        data::call(
            &self.engine,
            "migrate.move",
            json!({ "games": games }),
            cx,
            |this: &mut Setup, r: Result<Vec<Moved>, String>, cx| {
                this.busy = None;
                match r {
                    Ok(list) => this.moved = Some(list),
                    Err(e) => this.error = Some(e),
                }
                // the stores read their games again, from where they are now
                data::call(
                    &this.engine,
                    "library.refresh",
                    Value::Null,
                    cx,
                    |_: &mut Setup, _: Result<Value, String>, _| {},
                );
                this.scan(cx);
            },
        );
        cx.notify();
    }

    /// Starts a moved game, to check it.
    fn play(&self, name: String, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "game.launch",
            json!({ "game": name }),
            cx,
            |this: &mut Setup, r: Result<Value, String>, _| {
                if let Err(e) = r {
                    this.error = Some(e);
                }
            },
        );
    }

    /// The move-in step: the games found, the button, then each moved game to check.
    fn move_in_step(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(moved) = &self.moved {
            out.push(heading(t("setup-moved-in")).into_any_element());
            for (i, m) in moved.iter().enumerate() {
                let name = m.name.clone();
                out.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(if m.moved {
                                IconName::CircleCheck
                            } else {
                                IconName::CircleX
                            })
                            .small()
                            .text_color(if m.moved {
                                theme::accent()
                            } else {
                                theme::text()
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    controls::line(("setup-moved-name", i), m.name.clone())
                                        .text_sm(),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .child(m.note.clone()),
                                ),
                        )
                        .when(m.moved, |d| {
                            d.child(
                                controls::button(("setup-play", i))
                                    .small()
                                    .ghost()
                                    .icon(IconName::Play)
                                    .label(t("setup-play"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.play(name.clone(), cx)
                                    })),
                            )
                        })
                        .into_any_element(),
                );
            }
            if moved.iter().any(|m| m.moved) {
                out.push(
                    div()
                        .pt_1()
                        .text_sm()
                        .child(t("setup-moved-check"))
                        .into_any_element(),
                );
            }
            return out;
        }
        if self.candidates.is_empty() {
            return out;
        }
        let n = self.candidates.len();
        let mut names: Vec<String> = self
            .candidates
            .iter()
            .take(5)
            .map(|c| format!("{} ({})", c.name, c.launcher))
            .collect();
        if n > 5 {
            names.push(tf("setup-and-more", &[("count", (n - 5).into())]));
        }
        let busy = self.busy == Some("move");
        out.push(heading(t("setup-other-launchers")).into_any_element());
        out.push(
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(tf("setup-move-intro", &[("count", n.into())]))
                .into_any_element(),
        );
        out.push(div().text_sm().child(names.join(", ")).into_any_element());
        out.push(
            div()
                .flex()
                .justify_end()
                .child(
                    controls::button("setup-move-in")
                        .small()
                        .label(if busy {
                            t("setup-moving")
                        } else {
                            t("setup-move-in")
                        })
                        .off(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.move_in(cx))),
                )
                .into_any_element(),
        );
        out
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.read(cx).value().to_string();
        data::call(
            &self.engine,
            "setup.finish",
            json!({ "folder": folder }),
            cx,
            |this: &mut Setup, r: Result<Value, String>, cx| match r {
                Ok(_) => cx.emit(DismissEvent),
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// One launcher: its name, where it stands, and what to do next.
    fn launcher(
        &self,
        name: &'static str,
        which: &'static str,
        state: &str,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .py_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(100.)).text_sm().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(state.to_string()),
                    )
                    .children(controls),
            )
            .children(self.notes.get(which).map(|n| {
                div()
                    .pl(px(108.))
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(n.clone())
            }))
            .into_any_element()
    }

    /// A launcher's row once it has said how it stands; until then its name, and shapes for the
    /// rest (with the line to paste a code, under Epic's and GOG's).
    fn arriving(
        &self,
        which: &'static str,
        name: &'static str,
        row: AnyElement,
        paste: bool,
    ) -> AnyElement {
        let row = self.read.contains(which).then_some(row);
        let id = SharedString::from(format!("setup-{which}-line"));
        fade::swap(id, row, move || launcher_shape(name, paste)).into_any_element()
    }

    fn steam_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy == Some("steam");
        let (state, button): (&str, Option<(&str, &'static str, &'static str)>) =
            match (&self.steam.installed, &self.steam.account) {
                (false, _) => (
                    t("setup-not-installed"),
                    Some((
                        t("setup-install"),
                        "steam.install",
                        t("setup-steam-installed"),
                    )),
                ),
                (true, None) => (
                    t("setup-steam-sign-in-once"),
                    Some((
                        t("setup-sign-in"),
                        "steam.sign-in",
                        t("setup-steam-sign-in-window"),
                    )),
                ),
                (true, Some(_)) => (t("setup-signed-in"), None),
            };
        let controls = button
            .map(|(label, action, done)| {
                controls::button("setup-steam")
                    .small()
                    .label(if busy { t("setup-working") } else { label })
                    .off(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act("steam", action, Value::Null, done, cx)
                    }))
                    .into_any_element()
            })
            .into_iter()
            .collect();
        self.launcher("Steam", "steam", state, controls)
    }

    /// Twintail (Genshin Impact, Honkai, Zenless Zone Zero…): fetch it, then open it to install games.
    fn twintail_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy == Some("twintail");
        let tw = &self.twintail;
        let state = if !tw.installed {
            t("setup-twintail-for").to_string()
        } else if !tw.missing.is_empty() {
            tf(
                "setup-twintail-missing",
                &[("packages", tw.missing.join(", ").into())],
            )
        } else if tw.games == 0 {
            t("setup-twintail-empty").to_string()
        } else {
            tf("setup-twintail-games", &[("count", tw.games.into())])
        };
        let button = if tw.installed {
            controls::button("setup-twintail")
                .small()
                .ghost()
                .label(t("setup-open"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.act(
                        "twintail",
                        "twintail.open",
                        Value::Null,
                        t("setup-twintail-opened"),
                        cx,
                    )
                }))
        } else {
            controls::button("setup-twintail")
                .small()
                .label(if busy {
                    t("setup-installing")
                } else {
                    t("setup-install")
                })
                .off(busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.act(
                        "twintail",
                        "twintail.install",
                        Value::Null,
                        t("setup-installed"),
                        cx,
                    )
                }))
        };
        self.launcher(
            "Twintail",
            "twintail",
            &state,
            vec![button.into_any_element()],
        )
    }

    /// Epic or GOG: Sign in opens Ludrift's sign-in window, which takes the code itself. Pasting a
    /// code from the browser stays as a fallback.
    fn sign_in_row(
        &self,
        name: &'static str,
        which: &'static str,
        status: &SignIn,
        code: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if status.signed_in {
            return self.launcher(name, which, t("setup-signed-in"), Vec::new());
        }
        let page = status.sign_in_page.clone();
        let busy = self.busy == Some(which);
        let action = if which == "epic" {
            "epic.sign-in"
        } else {
            "gog.sign-in"
        };
        let sign_in = controls::button(SharedString::from(format!("setup-{which}-window")))
            .small()
            .label(if busy {
                t("setup-signing-in")
            } else {
                t("setup-sign-in")
            })
            .off(busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.act(which, action, json!({}), t("setup-signed-in"), cx)
            }))
            .into_any_element();
        let state = if busy {
            t("setup-sign-in-window")
        } else {
            t("setup-signed-out")
        };
        let row = self.launcher(name, which, state, vec![sign_in]);
        if !self.paste.contains(which) {
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .child(row)
                .child(
                    div().pl(px(108.)).child(
                        div()
                            .id(SharedString::from(format!("setup-{which}-paste")))
                            .text_xs()
                            .text_color(theme::text_dim())
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::text()))
                            .child(t("setup-paste-instead"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.paste.insert(which);
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element();
        }
        let code_entity = code.clone();
        let open = controls::button(SharedString::from(format!("setup-{which}-page")))
            .small()
            .ghost()
            .icon(IconName::ExternalLink)
            .label(t("setup-open-page"))
            .on_click(move |_, _, _| crate::pages::open(&page));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(row)
            .child(
                div()
                    .pl(px(108.))
                    .flex()
                    .gap_2()
                    .child(open)
                    .child(div().flex_1().min_w_0().child(Input::new(code).small()))
                    .child(
                        controls::button(SharedString::from(format!("setup-{which}-sign-in")))
                            .small()
                            .label(if busy {
                                t("setup-working")
                            } else {
                                t("setup-use-code")
                            })
                            .off(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let text = code_entity.read(cx).value().to_string();
                                this.act(
                                    which,
                                    action,
                                    json!({ "code": text }),
                                    t("setup-signed-in"),
                                    cx,
                                )
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn launcher_shape(name: &'static str, paste: bool) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .py_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(24.))
                .child(div().w(px(100.)).text_sm().child(name))
                .child(
                    div()
                        .flex_1()
                        .child(fade::bone().w(px(150.)).h(px(11.)).rounded_sm()),
                )
                .child(fade::bone().w(px(64.)).h(px(24.)).flex_none()),
        )
        .when(paste, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(19.))
                    .pl(px(108.))
                    .child(fade::bone().w(px(120.)).h(px(11.)).rounded_sm()),
            )
        })
        .into_any_element()
}

/// The system check while it runs: its five lines.
fn checks_shape() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children((0..5).map(|_| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(22.5))
                .child(fade::bone().size(px(14.)).flex_none().rounded_full())
                .child(fade::bone().w(px(180.)).h(px(11.)).rounded_sm())
        }))
        .into_any_element()
}

fn heading(text: &'static str) -> gpui_kit::Div {
    div()
        .pt_2()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::accent())
        .child(text)
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.folder_shown
            && let Some(f) = self.folder_text.clone()
        {
            self.folder.update(cx, |s, cx| s.set_value(f, window, cx));
            self.folder_shown = true;
        }
        let steam = self.steam_row(cx);
        let epic = self.sign_in_row(
            "Epic Games",
            "epic",
            &self.epic.clone(),
            &self.epic_code.clone(),
            cx,
        );
        let gog = self.sign_in_row("GOG", "gog", &self.gog.clone(), &self.gog_code.clone(), cx);
        let twintail = self.twintail_row(cx);
        let move_in = self.move_in_step(cx);
        let steam = self.arriving("steam", "Steam", steam, false);
        let epic = self.arriving("epic", "Epic Games", epic, true);
        let gog = self.arriving("gog", "GOG", gog, true);
        let twintail = self.arriving("twintail", "Twintail", twintail, false);
        let check_rows: Option<Vec<_>> = self.checks.as_ref().map(|checks| {
            checks
                .iter()
                .map(|c| {
                    div()
                        .flex()
                        .gap_2()
                        .items_start()
                        .child(
                            Icon::new(if c.ok {
                                IconName::CircleCheck
                            } else {
                                IconName::CircleX
                            })
                            .small()
                            .text_color(if c.ok {
                                theme::accent()
                            } else {
                                theme::text()
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(div().text_sm().child(c.check.clone()))
                                .children(c.fix.clone().map(|f| {
                                    div().text_xs().text_color(theme::text_dim()).child(f)
                                })),
                        )
                })
                .collect()
        });
        let checks = check_rows.map(|rows| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(rows)
                .into_any_element()
        });

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgba(0x00000099))
            .occlude()
            .child(
                div()
                    .id("setup-card")
                    .w(px(580.))
                    // taller than the window: it scrolls
                    .max_h(window.viewport_size().height - px(32.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                gpui_kit::svg()
                                    .path(crate::assets::SYMBOL)
                                    .size(px(28.))
                                    .text_color(theme::accent()),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child(t("setup-title")),
                            ),
                    )
                    .child(heading(t("setup-main-folder")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(t("setup-main-folder-what")),
                    )
                    .child(Input::new(&self.folder))
                    .child(heading(t("setup-launchers")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(t("setup-launchers-what")),
                    )
                    .child(steam)
                    .child(epic)
                    .child(gog)
                    .child(twintail)
                    .children(move_in)
                    .child(heading(t("setup-system-check")))
                    .child(fade::swap("setup-checks", checks, checks_shape))
                    .children(self.error.clone().map(|e| div().text_sm().child(e)))
                    .child(
                        div().pt_3().flex().justify_end().child(
                            controls::button("setup-done")
                                .primary()
                                .label(t("setup-done"))
                                .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                        ),
                    ),
            )
    }
}
