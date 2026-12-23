//! Resizing the library column by its edge. (The windows over the page move and resize in
//! [`crate::float`].)

use gpui_kit::{
    AppContext as _, Context, InteractiveElement, IntoElement, Render, StatefulInteractiveElement,
    Styled as _, Window, div, px,
};

/// What follows the pointer during a drag: nothing (the edge itself moves).
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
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
