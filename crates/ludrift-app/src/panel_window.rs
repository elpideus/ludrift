//! Downloads, Stats or Alerts in a window of its own: drawn by Ludrift's main view (its buttons act
//! there), redrawn when what it shows changes.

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
    /// `follow`: what the panel shows (the jobs, the downloads, the notifications), to be redrawn
    /// when one changes.
    pub fn new(
        shell: WeakEntity<Shell>,
        panel: Panel,
        follow: (
            Entity<crate::jobs::Jobs>,
            Entity<crate::downloads::Links>,
            Entity<crate::notices::Notices>,
        ),
        cx: &mut Context<Self>,
    ) -> PanelWindow {
        let _subscriptions = vec![
            cx.observe(&follow.0, |_, _, cx| cx.notify()),
            cx.observe(&follow.1, |_, _, cx| cx.notify()),
            cx.observe(&follow.2, |_, _, cx| cx.notify()),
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
            .update(cx, |s, cx| s.panel_element(panel, true, cx))
            .ok()
            .flatten()
        {
            Some(p) => div().size_full().child(p),
            // Ludrift's window is gone: so is what this one showed
            None => {
                window.remove_window();
                div()
            }
        }
    }
}
