//! The frame of the window: the rail on the left, the page area, and floating panels on top.
//!
//! The rail's items are either **pages**, which replace the page area (Library, Store, Clips), or
//! **panels**, which float over it (Stats, Downloads, Settings). Only one panel of each kind is open
//! at a time. See SPEC.md section 7.

use crate::data::Library;
use crate::{pages, panels, theme};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{Icon, IconName, IndexPath, Sizable as _};
use gpui_kit::{
    Context, Entity, FontWeight, IntoElement, SharedString, Subscription, Window, div, prelude::*,
    px,
};
use std::sync::Arc;

/// Something in the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailItem {
    Library,
    Store,
    Stats,
    Clips,
    Downloads,
    Settings,
    BigPicture,
}

impl RailItem {
    pub fn label(self) -> &'static str {
        match self {
            RailItem::Library => "Library",
            RailItem::Store => "Store",
            RailItem::Stats => "Stats",
            RailItem::Clips => "Clips",
            RailItem::Downloads => "Downloads",
            RailItem::Settings => "Settings",
            RailItem::BigPicture => "Big Picture",
        }
    }

    fn icon(self) -> Icon {
        match self {
            RailItem::Library => Icon::new(Lucide::Library),
            RailItem::Store => Icon::new(Lucide::Store),
            RailItem::Stats => Icon::new(Lucide::ChartColumn),
            RailItem::Clips => Icon::new(Lucide::Clapperboard),
            RailItem::Downloads => Icon::new(Lucide::Download),
            RailItem::Settings => Icon::new(IconName::Settings),
            RailItem::BigPicture => Icon::new(Lucide::Gamepad2),
        }
    }

    /// What clicking it opens.
    pub fn kind(self) -> Kind {
        match self {
            RailItem::Library => Kind::Page(Page::Library),
            RailItem::Store => Kind::Page(Page::Store),
            RailItem::Clips => Kind::Page(Page::Clips),
            RailItem::Stats => Kind::Panel(Panel::Stats),
            RailItem::Downloads => Kind::Panel(Panel::Downloads),
            RailItem::Settings => Kind::Panel(Panel::Settings),
            RailItem::BigPicture => Kind::Unavailable,
        }
    }
}

const RAIL_TOP: [RailItem; 4] = [
    RailItem::Library,
    RailItem::Store,
    RailItem::Stats,
    RailItem::Clips,
];
const RAIL_BOTTOM: [RailItem; 3] = [
    RailItem::Downloads,
    RailItem::Settings,
    RailItem::BigPicture,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page(Page),
    Panel(Panel),
    /// Shown greyed out: comes later (Big Picture).
    Unavailable,
}

/// A page: fills the area right of the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Library,
    Store,
    Clips,
}

/// A floating panel, over the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Stats,
    Downloads,
    Settings,
}

/// The game statuses, in the order the status menu shows them: (library key, label).
pub const STATUSES: [(&str, &str); 7] = [
    ("not-played", "Not played"),
    ("plan-to-play", "Plan to play"),
    ("playing", "Playing"),
    ("on-hold", "On hold"),
    ("beaten", "Beaten"),
    ("completed", "Completed"),
    ("abandoned", "Abandoned"),
];

/// The window's root view.
pub struct Shell {
    pub(crate) library: Entity<Library>,
    pub(crate) search: Entity<InputState>,
    pub(crate) status: Entity<SelectState<Vec<SharedString>>>,
    /// The game and status the status menu shows, to update it only when they change.
    status_shown: Option<(i64, String)>,
    page: Page,
    panel: Option<Panel>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search games…"));
        let labels: Vec<SharedString> = STATUSES
            .iter()
            .map(|(_, l)| SharedString::from(*l))
            .collect();
        let status = cx.new(|cx| SelectState::new(labels, None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    let text = state.read(cx).value().to_string();
                    this.library.update(cx, |l, cx| {
                        l.search = text;
                        cx.notify();
                    });
                }
            }),
            cx.subscribe_in(
                &status,
                window,
                |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let Some((key, _)) = STATUSES.iter().find(|(_, l)| *l == label.as_ref()) else {
                        return;
                    };
                    let Some(id) = this.library.read(cx).selected else {
                        return;
                    };
                    this.status_shown = Some((id, key.to_string()));
                    this.library.update(cx, |l, cx| l.set_status(id, key, cx));
                },
            ),
            // show the selected game's status in the status menu
            cx.observe_in(&library, window, |this, library, window, cx| {
                let shown = library
                    .read(cx)
                    .selected_game()
                    .map(|g| (g.id, g.status.clone()));
                if shown != this.status_shown {
                    let index = shown
                        .as_ref()
                        .and_then(|(_, s)| STATUSES.iter().position(|(k, _)| k == s))
                        .map(IndexPath::new);
                    this.status
                        .update(cx, |s, cx| s.set_selected_index(index, window, cx));
                    this.status_shown = shown;
                }
                cx.notify();
            }),
        ];
        Shell {
            library,
            search,
            status,
            status_shown: None,
            page: Page::Library,
            panel: None,
            _subscriptions: subscriptions,
        }
    }

    /// Opens on a given page, with a panel open or not (for tools, tests and startup options).
    pub fn with_view(mut self, page: Page, panel: Option<Panel>) -> Shell {
        self.page = page;
        self.panel = panel;
        self
    }

    fn click(&mut self, item: RailItem) {
        match item.kind() {
            Kind::Page(p) => self.page = p,
            // a second click on the same panel closes it
            Kind::Panel(p) => self.panel = if self.panel == Some(p) { None } else { Some(p) },
            Kind::Unavailable => {}
        }
    }

    fn is_active(&self, item: RailItem) -> bool {
        match item.kind() {
            Kind::Page(p) => self.page == p,
            Kind::Panel(p) => self.panel == Some(p),
            Kind::Unavailable => false,
        }
    }

    fn rail_item(&self, item: RailItem, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = self.is_active(item);
        let available = item.kind() != Kind::Unavailable;
        div()
            .id(item.label())
            .w_full()
            .py_1p5()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .rounded_lg()
            .when(active, |d| d.bg(theme::control()))
            .when(available && !active, |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::hover()))
            })
            .when(!available, |d| d.opacity(0.4))
            .child(item.icon().with_size(px(20.)).text_color(if active {
                theme::accent()
            } else {
                theme::text_dim()
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(if active {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(item.label()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.click(item);
                cx.notify();
            }))
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let top: Vec<_> = RAIL_TOP.iter().map(|&i| self.rail_item(i, cx)).collect();
        let bottom: Vec<_> = RAIL_BOTTOM.iter().map(|&i| self.rail_item(i, cx)).collect();
        div()
            .w(px(theme::RAIL_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_2()
            .rounded_2xl()
            .bg(theme::island())
            .child(
                div()
                    .py_2()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::accent())
                    .child("Ludrift"),
            )
            .children(top)
            .child(div().flex_1())
            .children(bottom)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Library => pages::library(self, window, cx).into_any_element(),
            Page::Store => pages::later(
                "Store",
                "Compare prices across stores. Arrives in step 5 of the plan.",
            )
            .into_any_element(),
            Page::Clips => pages::later(
                "Clips",
                "Your screenshots and recordings, per game. Arrives with milestone 1.",
            )
            .into_any_element(),
        };
        let panel = self.panel.map(|p| {
            panels::floating(
                p,
                cx.listener(move |this, _, _, cx| {
                    this.panel = None;
                    cx.notify();
                }),
            )
        });
        div()
            .size_full()
            .relative()
            .flex()
            .gap_2()
            .p_2()
            .bg(theme::ground())
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .child(self.rail(cx))
            .child(div().flex_1().min_w_0().h_full().flex().gap_2().child(page))
            .children(panel)
    }
}

/// The library's model, for a window: loads the real library, or nothing with `empty`.
pub fn library_model(
    engine: Arc<ludrift_core::Engine>,
    empty: bool,
    cx: &mut gpui_kit::App,
) -> Entity<Library> {
    if empty {
        cx.new(|_| Library::empty(engine))
    } else {
        cx.new(|cx| Library::new(engine, cx))
    }
}
