//! The first-start setup (SPEC.md section 8): Ludrift's own launchers (install Ludrift's Steam and
//! sign in once; sign in to Epic Games and GOG), the main Ludrift folder, and a system check of what
//! needs root. Moving games in from other launchers comes next.

use crate::data;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, DismissEvent, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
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
    checks: Vec<Check>,
    steam: SteamStatus,
    epic: SignIn,
    gog: SignIn,
    epic_code: Entity<InputState>,
    gog_code: Entity<InputState>,
    /// What's being done (steam, epic, gog), so its button waits.
    busy: Option<&'static str>,
    /// A line under each launcher: what happened, or what went wrong.
    notes: HashMap<&'static str, String>,
    error: Option<String>,
}

impl EventEmitter<DismissEvent> for Setup {}

impl Setup {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Setup {
        let folder = cx.new(|cx| InputState::new(window, cx).placeholder("~/Games/Ludrift"));
        let epic_code = cx.new(|cx| InputState::new(window, cx).placeholder("What the page shows"));
        let gog_code =
            cx.new(|cx| InputState::new(window, cx).placeholder("The address the page ends on"));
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
                this.checks = r.unwrap_or_default();
            },
        );
        let setup = Setup {
            engine,
            folder,
            folder_shown: false,
            folder_text: None,
            checks: Vec::new(),
            steam: SteamStatus::default(),
            epic: SignIn::default(),
            gog: SignIn::default(),
            epic_code,
            gog_code,
            busy: None,
            notes: HashMap::new(),
            error: None,
        };
        setup.refresh(cx);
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
                if let Ok(s) = r {
                    this.steam = s;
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
        data::call(
            &self.engine,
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
        cx.notify();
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

    fn steam_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy == Some("steam");
        let (state, button): (&str, Option<(&str, &'static str, &'static str)>) =
            match (&self.steam.installed, &self.steam.account) {
                (false, _) => (
                    "Not installed.",
                    Some(("Install", "steam.install", "Installed. Now sign in.")),
                ),
                (true, None) => (
                    "Installed. Sign in once.",
                    Some((
                        "Sign in",
                        "steam.sign-in",
                        "Sign in in Steam's window, then close it.",
                    )),
                ),
                (true, Some(_)) => ("Signed in.", None),
            };
        let controls = button
            .map(|(label, action, done)| {
                Button::new("setup-steam")
                    .small()
                    .label(if busy { "Working…" } else { label })
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act("steam", action, Value::Null, done, cx)
                    }))
                    .into_any_element()
            })
            .into_iter()
            .collect();
        self.launcher("Steam", "steam", state, controls)
    }

    /// Epic or GOG: open the sign-in page, paste what it gives back, sign in.
    fn sign_in_row(
        &self,
        name: &'static str,
        which: &'static str,
        status: &SignIn,
        code: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if status.signed_in {
            return self.launcher(name, which, "Signed in.", Vec::new());
        }
        let page = status.sign_in_page.clone();
        let busy = self.busy == Some(which);
        let action = if which == "epic" {
            "epic.sign-in"
        } else {
            "gog.sign-in"
        };
        let code_entity = code.clone();
        let open = Button::new(SharedString::from(format!("setup-{which}-page")))
            .small()
            .ghost()
            .icon(IconName::ExternalLink)
            .label("Open sign-in page")
            .on_click(move |_, _, _| crate::pages::open(&page))
            .into_any_element();
        let row = self.launcher(name, which, "Not signed in.", vec![open]);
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
                    .child(div().flex_1().min_w_0().child(Input::new(code).small()))
                    .child(
                        Button::new(SharedString::from(format!("setup-{which}-sign-in")))
                            .small()
                            .label(if busy { "Working…" } else { "Sign in" })
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let text = code_entity.read(cx).value().to_string();
                                this.act(which, action, json!({ "code": text }), "Signed in.", cx)
                            })),
                    ),
            )
            .into_any_element()
    }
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
        let check_rows: Vec<_> =
            self.checks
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
                .collect();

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
                    .w(px(580.))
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
                                    .child("Set up Ludrift"),
                            ),
                    )
                    .child(heading("Launchers"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child("Ludrift's own, apart from any you have. Sign in once each."),
                    )
                    .child(steam)
                    .child(epic)
                    .child(gog)
                    .child(heading("Main folder"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child("Launchers, games, prefixes, runtimes and clips go here."),
                    )
                    .child(Input::new(&self.folder))
                    .child(heading("System check"))
                    .children(check_rows)
                    .children(self.error.clone().map(|e| div().text_sm().child(e)))
                    .child(
                        div().pt_3().flex().justify_end().child(
                            Button::new("setup-done")
                                .primary()
                                .label("Done")
                                .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                        ),
                    ),
            )
    }
}
