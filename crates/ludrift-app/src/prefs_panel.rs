//! Ludrift's own settings, in a floating panel (the rail's Settings): what AI assistants may do,
//! and what this Ludrift is. Reads and changes them through actions, like every front end.

use crate::data;
use crate::drag;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    Context, DismissEvent, ElementId, EventEmitter, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
struct Access {
    access: String,
    offered_actions: usize,
}

/// The AI access levels: (value, label, what it means).
const LEVELS: [(&str, &str, &str); 4] = [
    ("off", "Off", "No access."),
    ("read_only", "Read only", "Can look. Can't change anything."),
    ("ask", "Ask", "Can look. Each change needs your approval."),
    (
        "allow",
        "Allow",
        "Can look and change. Until Ludrift closes.",
    ),
];

pub struct PrefsPanel {
    engine: Arc<Engine>,
    access: Option<Access>,
    version: String,
    error: Option<String>,
    position: drag::Position,
}

impl drag::Movable for PrefsPanel {
    fn position(&mut self) -> &mut drag::Position {
        &mut self.position
    }
}

impl EventEmitter<DismissEvent> for PrefsPanel {}

impl PrefsPanel {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> PrefsPanel {
        let panel = PrefsPanel {
            engine,
            access: None,
            version: String::new(),
            error: None,
            position: drag::Position::default(),
        };
        panel.load(cx);
        data::call(
            &panel.engine,
            "ludrift.version",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, v: Result<String, String>, _| {
                this.version = v.unwrap_or_default();
            },
        );
        panel
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "ai.access",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Access, String>, _| match r {
                Ok(a) => this.access = Some(a),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn set_access(&mut self, level: &'static str, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "ai.set-access",
            json!({ "access": level }),
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| match r {
                Ok(_) => {
                    this.error = None;
                    this.load(cx);
                }
                Err(e) => this.error = Some(e),
            },
        );
    }
}

fn section(title: &'static str) -> gpui_kit::Div {
    div()
        .pt_3()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::accent())
        .child(title)
}

fn line(label: &'static str, value: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .flex()
        .gap_2()
        .text_xs()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_color(theme::text_dim())
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value.into()))
}

impl Render for PrefsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let at = drag::place(&self.position, theme::PANEL_WIDTH, window);
        let current = self.access.as_ref().map(|a| a.access.clone());
        let levels: Vec<_> = LEVELS
            .iter()
            .map(|&(value, label, meaning)| {
                let on = current.as_deref() == Some(value);
                div()
                    .id(ElementId::from(SharedString::from(format!("ai-{value}"))))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { theme::accent() } else { theme::edge() })
                    .when(on, |d| d.bg(theme::card()))
                    .hover(|s| s.bg(theme::hover()))
                    .child(
                        div()
                            .size(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(if on {
                                theme::accent()
                            } else {
                                theme::text_dim()
                            })
                            .when(on, |d| d.bg(theme::accent())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child(label))
                            .child(div().text_xs().text_color(theme::text_dim()).child(meaning)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_access(value, cx)))
            })
            .collect();
        let offered = self
            .access
            .as_ref()
            .map(|a| {
                format!(
                    "{} actions offered to AI. Connect with: ludrift mcp",
                    a.offered_actions
                )
            })
            .unwrap_or_default();

        let header = drag::handle(
            div()
                .id("prefs-header")
                .flex()
                .items_center()
                .cursor_grab()
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("Settings"),
                )
                .child(
                    Button::new("prefs-close")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip("Close")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                ),
            gpui_kit::point(px(16.), px(16.)),
            cx,
        );
        let root = div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(theme::PANEL_WIDTH))
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_2xl()
            .bg(theme::flyout())
            .border_1()
            .border_color(theme::edge())
            .shadow_lg()
            .occlude()
            .child(header)
            .children(self.error.clone().map(|e| {
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(theme::card())
                    .text_xs()
                    .child(e)
            }))
            .child(section("AI assistants"))
            .children(levels)
            .child(div().text_xs().text_color(theme::text_dim()).child(offered))
            .child(section("Theme"))
            .child(line("Mode", "Dark. Light mode: not built yet."))
            .child(section("About"))
            .child(line("Version", self.version.clone()))
            .child(line(
                "Preferences",
                ludrift_core::prefs::path().display().to_string(),
            ));
        drag::follow(root, false, cx)
    }
}
