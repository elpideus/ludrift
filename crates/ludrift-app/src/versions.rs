//! A game's versions, in its settings: which build it's on, the others there are, and whether it's
//! kept there.

use gpui_kit::{Context, IntoElement, Render, Window, div};
use ludrift_core::Engine;
use std::sync::Arc;

/// The Versions tab of a game's settings: drawn as the tab's body, with no frame of its own.
pub struct Versions {
    #[allow(dead_code)]
    engine: Arc<Engine>,
    #[allow(dead_code)]
    game: i64,
}

impl Versions {
    pub fn new(engine: Arc<Engine>, game: i64, _cx: &mut Context<Self>) -> Versions {
        Versions { engine, game }
    }
}

impl Render for Versions {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
