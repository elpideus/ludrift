//! Moving floating panels by their header. A panel keeps a [`Position`]; its header starts the drag
//! ([`handle`]) and its root follows the pointer ([`follow`]).

use gpui_kit::{
    AppContext as _, Context, DragMoveEvent, EntityId, InteractiveElement, IntoElement, Pixels,
    Point, Render, StatefulInteractiveElement, Styled as _, Window, div, point, px,
};

/// Where a panel sits: `None` until it's first moved (then it sits at its default place).
#[derive(Clone, Copy, Debug, Default)]
pub struct Position {
    pub at: Option<Point<Pixels>>,
    /// Where the pointer took hold of the header, from the panel's top left corner.
    grab: Point<Pixels>,
}

/// A view that can be moved by dragging its header.
pub trait Movable: Render + Sized {
    fn position(&mut self) -> &mut Position;
}

/// The value a panel drag carries: whose panel it is.
#[derive(Clone, Copy, Debug)]
pub struct Dragging(EntityId);

/// What follows the pointer during a drag: nothing (the panel itself moves).
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Makes `header` drag the panel. `inset` is the header's offset inside the panel (its padding).
pub fn handle<V: Movable + 'static, E: InteractiveElement + StatefulInteractiveElement>(
    header: E,
    inset: Point<Pixels>,
    cx: &mut Context<V>,
) -> E {
    let panel = cx.entity().downgrade();
    let id = cx.entity_id();
    header.on_drag(Dragging(id), move |_, offset, _, cx| {
        panel
            .update(cx, |v, _| v.position().grab = offset + inset)
            .ok();
        cx.new(|_| NoPreview)
    })
}

/// Moves the panel while its header is dragged; put it on the panel's root element. `horizontal_only`
/// keeps a full-height panel at its height.
pub fn follow<V: Movable + 'static, E: InteractiveElement>(
    root: E,
    horizontal_only: bool,
    cx: &mut Context<V>,
) -> E {
    let id = cx.entity_id();
    root.on_drag_move::<Dragging>(cx.listener(
        move |v: &mut V, ev: &DragMoveEvent<Dragging>, window, cx| {
            if ev.drag(cx).0 != id {
                return;
            }
            let p = v.position();
            let mut at = ev.event.position - p.grab;
            // keep the panel's header inside the window
            let size = window.viewport_size();
            at.x = at.x.clamp(px(0.), (size.width - px(120.)).max(px(0.)));
            at.y = if horizontal_only {
                px(16.)
            } else {
                at.y.clamp(px(0.), (size.height - px(48.)).max(px(0.)))
            };
            p.at = Some(at);
            cx.notify();
        },
    ))
}

/// The panel's top left corner: where it was moved to, else its default place at the top right.
pub fn place(position: &Position, width: f32, window: &Window) -> Point<Pixels> {
    position.at.unwrap_or_else(|| {
        let size = window.viewport_size();
        point(size.width - px(width) - px(16.), px(16.))
    })
}

/// The value a library column resize carries.
#[derive(Clone, Copy, Debug)]
pub struct ResizeColumn;

/// The strip at the library column's edge: drag it to make the column wider or narrower. The page
/// that holds the column listens for `ResizeColumn` moves.
pub fn column_handle<V: 'static>(id: &'static str, _cx: &mut Context<V>) -> impl IntoElement {
    div()
        .id(id)
        .w(px(8.))
        .h_full()
        .flex_none()
        .cursor_col_resize()
        .on_drag(ResizeColumn, |_, _, _, cx| cx.new(|_| NoPreview))
}
