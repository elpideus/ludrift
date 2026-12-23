//! Downloads, Stats or Alerts in a window of its own: drawn by Ludrift's main view (its buttons act
//! there), redrawn when what it shows changes. A question its buttons ask ("Stop installing?")
//! shows over it too.

use crate::shell::{Panel, Shell};
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, WeakEntity, Window,
    div,
};

pub struct PanelWindow {
    shell: WeakEntity<Shell>,
    panel: Panel,
    _subscriptions: Vec<Subscription>,
}

impl PanelWindow {
    /// `follow`: what the panel shows (the jobs, the downloads, the notifications) and the library
    /// (its questions), to be redrawn when one changes.
    pub fn new(
        shell: WeakEntity<Shell>,
        panel: Panel,
        follow: (
            Entity<crate::jobs::Jobs>,
            Entity<crate::downloads::Links>,
            Entity<crate::notices::Notices>,
            Entity<crate::data::Library>,
        ),
        cx: &mut Context<Self>,
    ) -> PanelWindow {
        let _subscriptions = vec![
            cx.observe(&follow.0, |_, _, cx| cx.notify()),
            cx.observe(&follow.1, |_, _, cx| cx.notify()),
            cx.observe(&follow.2, |_, _, cx| cx.notify()),
            cx.observe(&follow.3, |_, _, cx| cx.notify()),
        ];
        PanelWindow {
            shell,
            panel,
            _subscriptions,
        }
    }
}

impl Render for PanelWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel;
        match self
            .shell
            .update(cx, |s, cx| {
                // the question that's asked of a download: Stop, on an install
                let asks = s.library.read(cx).confirm_cancel.is_some();
                s.panel_element(panel, true, window, cx)
                    .map(|p| (p, asks.then(|| s.confirm(cx)).flatten()))
            })
            .ok()
            .flatten()
        {
            Some((p, ask)) => div().size_full().relative().child(p).children(ask),
            // Ludrift's window is gone: so is what this one showed
            None => {
                window.remove_window();
                div()
            }
        }
    }
}
