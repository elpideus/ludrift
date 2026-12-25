//! The windows that open over a page (Settings, a game's settings, Downloads, Alerts, Stats): in the
//! middle of Ludrift's own, moved by their title bar, resized by any edge. Each keeps its place and
//! size between starts (`window.toml`). None ever covers all of Ludrift, dragged or maximized: the
//! rail and a strip of the page always show around it.
//!
//! A place is kept as a size and how far from the middle it is, so a window put at an edge stays at
//! that edge, and one in the middle stays there, whatever size Ludrift's own window gets.

use crate::controls;
use crate::i18n::t;
use crate::looks::Looks;
use crate::menus;
use crate::shell::{Panel, Shell};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, CursorStyle, DragMoveEvent, FontWeight,
    Global, IntoElement, Pixels, Point, Render, SharedString, Task, Window, div, prelude::*, px,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Around the rail and the page, and between them.
const GAP: f32 = 8.;
/// What of the page shows left and right of the largest a window gets, and above and under it.
const STRIP: (f32, f32) = (20., 36.);
/// How thick the edges that resize are, and how long their corners.
const GRIP: f32 = 6.;
const CORNER: f32 = 16.;

/// Where a window is and how big, as `window.toml` keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub width: f64,
    pub height: f64,
    /// From the middle of Ludrift's window: -1 is as far left (or up) as it goes, 1 as far right.
    pub x: f64,
    pub y: f64,
    pub maximized: bool,
}

impl Default for Place {
    fn default() -> Place {
        Place {
            width: 0.,
            height: 0.,
            x: 0.,
            y: 0.,
            maximized: false,
        }
    }
}

/// A window's rectangle in Ludrift's, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The name a window's place is kept under.
fn key(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => "stats",
        Panel::Notifications => "alerts",
        Panel::Downloads => "downloads",
        Panel::Settings => "settings",
        Panel::Game => "game",
    }
}

/// The size a window first opens with.
pub fn first_size(panel: Panel) -> (f32, f32) {
    match panel {
        Panel::Settings | Panel::Game => (980., 700.),
        Panel::Downloads => (860., 660.),
        Panel::Notifications => (520., 600.),
        Panel::Stats => (520., 340.),
    }
}

/// The smallest it gets: what it holds still reads well.
pub fn least_size(panel: Panel) -> (f32, f32) {
    match panel {
        Panel::Settings | Panel::Game => (480., 380.),
        Panel::Downloads => (420., 360.),
        Panel::Notifications => (340., 280.),
        Panel::Stats => (340., 200.),
    }
}

/// The largest a window gets in Ludrift's window `view`: the rail and as much on the other side, and
/// a strip above and under, stay free.
pub fn largest(view: (f32, f32)) -> (f32, f32) {
    let side = GAP + theme::RAIL_WIDTH + GAP + STRIP.0;
    (view.0 - 2. * side, view.1 - 2. * STRIP.1)
}

/// How far left (or up) and how far right (or down) the start of a window `size` long can be: beside
/// the rail, inside Ludrift's window.
fn range(view: f32, size: f32, before: f32) -> (f32, f32) {
    let low = before;
    (low, (view - GAP - size).max(low))
}

/// Where something `size` long starts, `share` of the way from the middle to an edge.
fn from_share(view: f32, size: f32, before: f32, share: f32) -> f32 {
    let (low, high) = range(view, size, before);
    let middle = ((view - size) / 2.).clamp(low, high);
    match share.clamp(-1., 1.) {
        s if s < 0. => middle + s * (middle - low),
        s => middle + s * (high - middle),
    }
}

/// The share that gives `at` back (see [`from_share`]).
fn to_share(view: f32, size: f32, before: f32, at: f32) -> f32 {
    let (low, high) = range(view, size, before);
    let middle = ((view - size) / 2.).clamp(low, high);
    let at = at.clamp(low, high);
    let room = if at < middle {
        middle - low
    } else {
        high - middle
    };
    match room {
        r if r < 1. => 0.,
        r => (at - middle) / r,
    }
}

/// Left of a window: Ludrift's edge and the rail.
const LEFT: f32 = GAP + theme::RAIL_WIDTH + GAP;
/// Above it.
const TOP: f32 = GAP;

impl Place {
    /// The place's rectangle in Ludrift's window `view`.
    pub fn rect(&self, panel: Panel, view: (f32, f32)) -> Rect {
        let (least, most) = (least_size(panel), largest(view));
        let first = first_size(panel);
        let of = |kept: f64, first: f32, least: f32, most: f32| {
            let wanted = match kept {
                k if k.is_finite() && k > 0. => k as f32,
                _ => first,
            };
            let wanted = if self.maximized { most } else { wanted };
            // a window of Ludrift's too small for the least: what fits
            wanted.min(most).max(least.min(most)).round()
        };
        let width = of(self.width, first.0, least.0, most.0);
        let height = of(self.height, first.1, least.1, most.1);
        let share = |s: f64| match s {
            _ if self.maximized => 0.,
            s if s.is_finite() => s as f32,
            _ => 0.,
        };
        Rect {
            x: from_share(view.0, width, LEFT, share(self.x)).round(),
            y: from_share(view.1, height, TOP, share(self.y)).round(),
            width,
            height,
        }
    }

    /// The place that gives a rectangle back.
    fn of(r: Rect, view: (f32, f32)) -> Place {
        let digits = |v: f32| (f64::from(v) * 10_000.).round() / 10_000.;
        Place {
            width: f64::from(r.width.round()),
            height: f64::from(r.height.round()),
            x: digits(to_share(view.0, r.width, LEFT, r.x)),
            y: digits(to_share(view.1, r.height, TOP, r.y)),
            maximized: false,
        }
    }
}

/// An edge or a corner taken hold of: -1 the left (or top) one, 1 the right (or bottom), 0 neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge(i8, i8);

impl Edge {
    const ALL: [Edge; 8] = [
        Edge(0, -1),
        Edge(0, 1),
        Edge(-1, 0),
        Edge(1, 0),
        Edge(-1, -1),
        Edge(1, -1),
        Edge(-1, 1),
        Edge(1, 1),
    ];

    fn cursor(self) -> CursorStyle {
        match self {
            Edge(0, _) => CursorStyle::ResizeUpDown,
            Edge(_, 0) => CursorStyle::ResizeLeftRight,
            Edge(a, b) if a == b => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }
}

/// One side of a rectangle after its edge moved by `by`: where it starts and how long it is. The
/// other edge stays where it is.
fn stretch(
    (at, size): (f32, f32),
    edge: i8,
    by: f32,
    (least, most): (f32, f32),
    (low, high): (f32, f32),
) -> (f32, f32) {
    let least = least.min(most);
    match edge {
        1 => (at, (size + by).clamp(least, most.min(high - at).max(least))),
        -1 => {
            let end = at + size;
            let size = (size - by).clamp(least, most.min(end - low).max(least));
            (end - size, size)
        }
        _ => (at, size),
    }
}

/// A rectangle after `edge` moved by `by`, within the limits.
fn resized(r: Rect, edge: Edge, by: (f32, f32), panel: Panel, view: (f32, f32)) -> Rect {
    let (least, most) = (least_size(panel), largest(view));
    let (x, width) = stretch(
        (r.x, r.width),
        edge.0,
        by.0,
        (least.0, most.0),
        (LEFT, view.0 - GAP),
    );
    let (y, height) = stretch(
        (r.y, r.height),
        edge.1,
        by.1,
        (least.1, most.1),
        (TOP, view.1 - GAP),
    );
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// The windows' places, and the one being moved or resized.
#[derive(Default)]
struct Floats {
    places: BTreeMap<String, Place>,
    held: Option<Held>,
    /// Saves the places once the window rests.
    saving: Option<Task<()>>,
    /// Where windows are put isn't kept (see [`rehearse`]).
    unsaved: bool,
}

impl Global for Floats {}

/// A window taken hold of: where it and the pointer were.
#[derive(Clone, Copy)]
struct Held {
    panel: Panel,
    /// None: moved, not resized.
    edge: Option<Edge>,
    from: Point<Pixels>,
    rect: Rect,
}

/// The value a drag of a window carries.
#[derive(Clone, Copy, Debug)]
pub struct Dragging;

/// What follows the pointer meanwhile: nothing (the window itself moves).
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Reads the places kept (once, as Ludrift's window opens).
pub fn init(cx: &mut App) {
    if !cx.has_global::<Floats>() {
        cx.set_global(Floats {
            places: Looks::load().windows,
            ..Default::default()
        });
    }
}

/// For pictures and tests: windows open where they first do unless they're to open where they were
/// `kept`, and where they're put is saved only if it `saves`.
pub fn rehearse(kept: bool, saves: bool, cx: &mut App) {
    init(cx);
    let floats = cx.global_mut::<Floats>();
    floats.unsaved = !saves;
    if !kept {
        floats.places.clear();
    }
}

fn view_of(window: &Window) -> (f32, f32) {
    let v = window.viewport_size();
    (f32::from(v.width), f32::from(v.height))
}

fn place(panel: Panel, cx: &App) -> Place {
    cx.try_global::<Floats>()
        .and_then(|f| f.places.get(key(panel)).copied())
        .unwrap_or_default()
}

/// Where a window is now.
pub fn rect(panel: Panel, window: &Window, cx: &App) -> Rect {
    place(panel, cx).rect(panel, view_of(window))
}

/// How wide and tall what a window holds can be: the window's size, or (`popped`) that of the window
/// of its own it's in.
pub fn room(panel: Panel, popped: bool, window: &Window, cx: &App) -> (f32, f32) {
    match popped {
        true => view_of(window),
        false => {
            let r = rect(panel, window, cx);
            (r.width, r.height)
        }
    }
}

/// Puts a window somewhere, and keeps it there from now on.
fn put(panel: Panel, place: Place, cx: &mut App) {
    if !cx.has_global::<Floats>() {
        cx.set_global(Floats::default());
    }
    let floats = cx.global_mut::<Floats>();
    floats.places.insert(key(panel).to_string(), place);
    if floats.unsaved {
        return;
    }
    let saving = cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(400))
            .await;
        cx.update(|cx| {
            let mut looks = Looks::load();
            looks.windows = cx.global::<Floats>().places.clone();
            if let Err(e) = looks.save() {
                log::warn!("the windows' places weren't saved: {e}");
            }
        });
    });
    cx.global_mut::<Floats>().saving = Some(saving);
}

/// As large as it gets, or back to the size it had.
fn toggle_maximized(panel: Panel, cx: &mut App) {
    let mut p = place(panel, cx);
    p.maximized = !p.maximized;
    put(panel, p, cx);
    cx.refresh_windows();
}

/// Takes hold of a window: by its title bar, or (`edge`) to resize it.
fn hold(panel: Panel, edge: Option<Edge>, window: &Window, cx: &mut App) {
    if !cx.has_global::<Floats>() {
        cx.set_global(Floats::default());
    }
    let rect = rect(panel, window, cx);
    cx.global_mut::<Floats>().held = Some(Held {
        panel,
        edge,
        from: window.mouse_position(),
        rect,
    });
}

/// The held window follows the pointer.
fn moved(pointer: Point<Pixels>, view: (f32, f32), cx: &mut App) {
    let Some(mut held) = cx.try_global::<Floats>().and_then(|f| f.held) else {
        return;
    };
    let panel = held.panel;
    let by = pointer - held.from;
    let by = (f32::from(by.x), f32::from(by.y));
    let now = place(panel, cx);
    let to = match held.edge {
        Some(edge) => resized(held.rect, edge, by, panel, view),
        None => {
            if now.maximized {
                // pulled off by its title bar: it takes its own size again, still under the pointer
                let own = Place {
                    maximized: false,
                    ..now
                }
                .rect(panel, view);
                let from = f32::from(held.from.x);
                let along = (from - held.rect.x) / held.rect.width.max(1.);
                held.rect = Rect {
                    x: from - along * own.width,
                    y: held.rect.y,
                    ..own
                };
                cx.global_mut::<Floats>().held = Some(held);
            }
            let (left, right) = range(view.0, held.rect.width, LEFT);
            let (top, bottom) = range(view.1, held.rect.height, TOP);
            Rect {
                x: (held.rect.x + by.0).clamp(left, right),
                y: (held.rect.y + by.1).clamp(top, bottom),
                ..held.rect
            }
        }
    };
    let to = Place::of(to, view);
    if to != now {
        put(panel, to, cx);
    }
}

/// Moves and resizes the windows while they're dragged: on Ludrift's window itself.
pub fn follow<E: InteractiveElement>(root: E, cx: &mut Context<Shell>) -> E {
    root.on_drag_move::<Dragging>(cx.listener(
        |_, ev: &DragMoveEvent<Dragging>, window, cx: &mut Context<Shell>| {
            moved(ev.event.position, view_of(window), cx);
            cx.notify();
        },
    ))
}

/// A window over the page, holding `content` (which fills it): its frame, and the edges that resize
/// it.
pub fn window(
    panel: Panel,
    content: impl IntoElement,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let r = rect(panel, window, cx);
    div()
        .id(SharedString::from(format!("window-{}", key(panel))))
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.width))
        .h(px(r.height))
        .occlude()
        .child(
            div()
                .size_full()
                .rounded_2xl()
                .border_1()
                .border_color(theme::edge())
                .bg(theme::flyout())
                .shadow_2xl()
                .overflow_hidden()
                .child(content),
        )
        .children(Edge::ALL.into_iter().map(|e| grip(panel, e)))
}

/// An edge or a corner: drag it to resize the window. Corners lie over the edges.
fn grip(panel: Panel, edge: Edge) -> impl IntoElement {
    let corner = edge.0 != 0 && edge.1 != 0;
    let out = px(-GRIP / 2.);
    let reach = px(CORNER);
    div()
        .id(SharedString::from(format!(
            "resize-{}-{}-{}",
            key(panel),
            edge.0,
            edge.1
        )))
        .absolute()
        .map(|d| match edge.0 {
            -1 => d.left(out),
            1 => d.right(out),
            _ => d.left(reach).right(reach),
        })
        .map(|d| match edge.1 {
            -1 => d.top(out),
            1 => d.bottom(out),
            _ => d.top(reach).bottom(reach),
        })
        .when(edge.0 != 0, |d| {
            d.w(px(if corner { CORNER } else { GRIP + 2. }))
        })
        .when(edge.1 != 0, |d| {
            d.h(px(if corner { CORNER } else { GRIP + 2. }))
        })
        .cursor(edge.cursor())
        .occlude()
        .on_drag(Dragging, move |_, _, window, cx| {
            hold(panel, Some(edge), window, cx);
            cx.new(|_| NoPreview)
        })
}

/// A window's title bar: its icon and name (and a line under it), what it adds itself, then into a
/// window of its own, maximize and close. Dragging it moves the window, a double click maximizes it.
pub struct Bar {
    pub panel: Panel,
    pub icon: Lucide,
    pub title: SharedString,
    pub under: Option<SharedString>,
    /// In a window of its own, which has a title bar of the desktop's.
    pub popped: bool,
    pub extra: Vec<AnyElement>,
}

impl Bar {
    pub fn new(panel: Panel, icon: Lucide, title: impl Into<SharedString>, popped: bool) -> Bar {
        Bar {
            panel,
            icon,
            title: title.into(),
            under: None,
            popped,
            extra: Vec::new(),
        }
    }

    /// A line under the name.
    pub fn under(mut self, line: impl Into<SharedString>) -> Bar {
        self.under = Some(line.into());
        self
    }

    /// Buttons of its own, before the window's.
    pub fn extra(mut self, buttons: impl IntoIterator<Item = AnyElement>) -> Bar {
        self.extra.extend(buttons);
        self
    }

    /// The bar. `pop` puts what the window holds in one of its own; `close` closes it (a window of its
    /// own closes by itself).
    pub fn draw(
        self,
        pop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let (panel, popped) = (self.panel, self.popped);
        let big = place(panel, cx).maximized;
        let pop: Press = Rc::new(pop);
        let close: Press = Rc::new(close);
        let name = div()
            .id(SharedString::from(format!("title-{}", key(panel))))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap_2p5()
            .pl_4()
            .child(
                Icon::new(self.icon)
                    .size(px(17.))
                    .flex_none()
                    .text_color(theme::accent()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        controls::line("title", self.title)
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .children(self.under.map(|u| {
                        controls::line("under", u)
                            .text_xs()
                            .text_color(theme::text_dim())
                    })),
            )
            .when(!popped, |d| {
                d.cursor_grab()
                    .on_click(move |e, _, cx| {
                        if e.click_count() == 2 {
                            toggle_maximized(panel, cx);
                        }
                    })
                    .on_drag(Dragging, move |_, _, window, cx| {
                        hold(panel, None, window, cx);
                        cx.new(|_| NoPreview)
                    })
            });
        let name = match popped {
            // a window of its own has the desktop's title bar to work it with
            true => name.into_any_element(),
            false => {
                let (pop, close) = (pop.clone(), close.clone());
                menus::context(name, move |menu, _, cx| {
                    bar_menu(menu, panel, &pop, &close, cx)
                })
                .into_any_element()
            }
        };
        let button = |id: &str, icon: Icon, tip: &'static str| {
            controls::button(SharedString::from(format!("{id}-{}", key(panel))))
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
        };
        div()
            .flex_none()
            .h(px(52.))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .pr_3()
            .border_b_1()
            .border_color(theme::edge())
            .child(name)
            .children(self.extra)
            .when(!popped, |d| {
                d.child(
                    button(
                        "pop-out",
                        Icon::new(Lucide::ExternalLink),
                        t("prefs-panel-pop-out"),
                    )
                    .on_click(move |e, window, cx| pop(e, window, cx)),
                )
                .child(
                    match big {
                        true => {
                            button("maximize", Icon::new(Lucide::Minimize2), t("float-restore"))
                        }
                        false => button(
                            "maximize",
                            Icon::new(Lucide::Maximize2),
                            t("float-maximize"),
                        ),
                    }
                    .on_click(move |_, _, cx| toggle_maximized(panel, cx)),
                )
            })
            .child(
                button(
                    "close",
                    Icon::new(IconName::Close),
                    // Esc closes what floats over the page
                    t(match popped {
                        true => "panels-close",
                        false => "float-close",
                    }),
                )
                .on_click(move |e, window, cx| match popped {
                    true => window.remove_window(),
                    false => close(e, window, cx),
                }),
            )
            .into_any_element()
    }
}

/// What a button of the bar does.
type Press = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The title's right-click menu: the bar's buttons, and back to where the window first was.
fn bar_menu(menu: PopupMenu, panel: Panel, pop: &Press, close: &Press, cx: &App) -> PopupMenu {
    let now = place(panel, cx);
    let (pop, close) = (pop.clone(), close.clone());
    let (size_icon, size_words) = match now.maximized {
        true => (Lucide::Minimize2, "float-restore"),
        false => (Lucide::Maximize2, "float-maximize"),
    };
    let menu = menu
        .item(
            controls::menu_item(
                Icon::new(Lucide::ExternalLink),
                t("prefs-panel-pop-out"),
                false,
            )
            .on_click(move |e, window, cx| pop(e, window, cx)),
        )
        .item(
            controls::menu_item(Icon::new(size_icon), t(size_words), false)
                .on_click(move |_, _, cx| toggle_maximized(panel, cx)),
        );
    let menu = match now == Place::default() {
        true => menu,
        false => menu.item(
            controls::menu_item(Icon::new(Lucide::RotateCcw), t("float-reset"), false).on_click(
                move |_, _, cx| {
                    put(panel, Place::default(), cx);
                    cx.refresh_windows();
                },
            ),
        ),
    };
    menu.item(PopupMenuItem::separator()).item(
        controls::menu_item(Icon::new(IconName::Close), t("panels-close"), false)
            .on_click(move |e, window, cx| close(e, window, cx)),
    )
}

/// What a window holds: its bar, then `body` under it, in the panel's colours and font. Over the page
/// the ground is the frame's: painted here too it would stand out square behind the round corners.
pub fn filled(popped: bool, bar: AnyElement, body: impl IntoElement) -> gpui_kit::Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .when(popped, |d| d.bg(theme::flyout()))
        .font_family(theme::ui_font())
        .text_color(theme::text())
        .child(bar)
        .child(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: (f32, f32) = (1320., 840.);
    const PANELS: [Panel; 5] = [
        Panel::Stats,
        Panel::Notifications,
        Panel::Downloads,
        Panel::Settings,
        Panel::Game,
    ];

    #[test]
    fn a_window_opens_in_the_middle() {
        for view in [VIEW, (1920., 1080.), (3440., 1440.)] {
            let r = Place::default().rect(Panel::Settings, view);
            assert_eq!((r.width, r.height), first_size(Panel::Settings));
            assert!((r.x + r.width / 2. - view.0 / 2.).abs() <= 1., "{view:?}");
            assert!((r.y + r.height / 2. - view.1 / 2.).abs() <= 1., "{view:?}");
        }
    }

    #[test]
    fn maximized_it_leaves_the_rail_and_a_strip_of_the_page() {
        // the smallest window Ludrift has, up to an ultrawide screen
        for view in [(960., 620.), VIEW, (3440., 1440.)] {
            for panel in PANELS {
                let r = Place {
                    maximized: true,
                    ..Default::default()
                }
                .rect(panel, view);
                assert!(r.x >= LEFT + STRIP.0 - 1., "{panel:?} {view:?}");
                assert!(r.x + r.width <= view.0 - LEFT - STRIP.0 + 1.);
                assert!(r.y >= STRIP.1 - 1. && r.y + r.height <= view.1 - STRIP.1 + 1.);
                // and the least fits
                assert!(r.width >= least_size(panel).0 && r.height >= least_size(panel).1);
            }
        }
    }

    #[test]
    fn dragging_an_edge_stops_at_the_least_and_the_most() {
        let start = Place::default().rect(Panel::Settings, VIEW);
        let far = resized(start, Edge(1, 1), (5000., 5000.), Panel::Settings, VIEW);
        assert!(far.width <= largest(VIEW).0 && far.height <= largest(VIEW).1);
        assert!(far.x + far.width <= VIEW.0 - GAP && far.y + far.height <= VIEW.1 - GAP);
        assert_eq!((far.x, far.y), (start.x, start.y));
        let small = resized(start, Edge(-1, -1), (5000., 5000.), Panel::Settings, VIEW);
        assert_eq!((small.width, small.height), least_size(Panel::Settings));
        // the edges not dragged stay where they are
        assert_eq!(small.x + small.width, start.x + start.width);
        assert_eq!(small.y + small.height, start.y + start.height);
        // one edge alone changes only its side
        let wide = resized(start, Edge(-1, 0), (-40., 300.), Panel::Settings, VIEW);
        assert_eq!(wide.width, start.width + 40.);
        assert_eq!((wide.y, wide.height), (start.y, start.height));
        // it never goes under the rail
        let left = resized(start, Edge(-1, 0), (-5000., 0.), Panel::Settings, VIEW);
        assert!(left.x >= LEFT);
    }

    #[test]
    fn a_window_keeps_its_edge_when_ludrifts_gets_bigger() {
        let r = Rect {
            x: VIEW.0 - GAP - 600.,
            y: TOP,
            width: 600.,
            height: 500.,
        };
        let place = Place::of(r, VIEW);
        assert_eq!((place.x, place.y), (1., -1.));
        assert_eq!(place.rect(Panel::Settings, VIEW), r);
        let bigger = place.rect(Panel::Settings, (1920., 1080.));
        assert_eq!(bigger.x + bigger.width, 1920. - GAP);
        assert_eq!(bigger.y, TOP);
        // anywhere else comes back too
        let r = Rect {
            x: 230.,
            y: 140.,
            ..r
        };
        assert_eq!(Place::of(r, VIEW).rect(Panel::Settings, VIEW), r);
    }

    #[test]
    fn a_broken_place_opens_as_the_first_time() {
        let place = Place {
            width: f64::NAN,
            height: -4.,
            x: f64::INFINITY,
            y: 40.,
            maximized: false,
        };
        let r = place.rect(Panel::Downloads, VIEW);
        assert_eq!((r.width, r.height), first_size(Panel::Downloads));
        assert!(r.y + r.height <= VIEW.1 - GAP);
    }
}
