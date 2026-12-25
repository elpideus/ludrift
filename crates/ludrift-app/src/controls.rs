//! Controls as the whole window has them: the hand pointer over whatever can be clicked, and one line
//! of text that says all of itself when it had to be cut.

use crate::help;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::{
    App, ElementId, IntoElement, RenderOnce, SharedString, StyleRefinement, Styled, TextRun,
    Window, canvas, div, prelude::*, px, rems,
};

/// A button, with the hand pointer. One that may be off says so with [`Off::off`], which gives it
/// the arrow back.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

/// A button that takes something away. Its words are in the window's own red: the kit's is too pale
/// to read on the light ground.
pub fn danger(button: Button) -> Button {
    button.danger().text_color(crate::theme::danger())
}

/// A switch, with the hand pointer.
pub fn switch(id: impl Into<ElementId>) -> Switch {
    Switch::new(id).cursor_pointer()
}

/// A check box, with the hand pointer.
pub fn checkbox(id: impl Into<ElementId>) -> Checkbox {
    Checkbox::new(id).cursor_pointer()
}

/// A control that can't be used now.
pub trait Off: Sized {
    /// Greyed out while `off`, with the arrow instead of the hand.
    fn off(self, off: bool) -> Self;
}

impl Off for Button {
    fn off(self, off: bool) -> Self {
        self.disabled(off).when(off, |b| b.cursor_default())
    }
}

impl Off for Switch {
    fn off(self, off: bool) -> Self {
        self.disabled(off).when(off, |b| b.cursor_default())
    }
}

impl Off for Checkbox {
    fn off(self, off: bool) -> Self {
        self.disabled(off).when(off, |b| b.cursor_default())
    }
}

/// A line of a menu: an icon and what it does, with the hand pointer. `danger`: it takes something
/// away, and is drawn so.
pub fn menu_item(
    icon: impl Into<Icon>,
    label: impl Into<SharedString>,
    danger: bool,
) -> PopupMenuItem {
    let (icon, label) = (icon.into(), label.into());
    let said = label.clone();
    PopupMenuItem::element(move |_, _| {
        // over the row's own margins too, so the pointer is the hand on all of it
        div()
            .flex_1()
            .h(rems(1.625))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .when(danger, |d| d.text_color(crate::theme::danger()))
            .child(icon.clone().small())
            .child(div().flex_1().whitespace_nowrap().child(label.clone()))
    })
    .accessibility_label(said)
}

/// A choice in a menu, ticked when it's the one.
pub fn menu_choice(label: impl Into<SharedString>, on: bool) -> PopupMenuItem {
    let label = label.into();
    let said = label.clone();
    PopupMenuItem::element(move |_, _| {
        div()
            .flex_1()
            .h(rems(1.625))
            .mr(px(-8.))
            .pr(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(div().whitespace_nowrap().child(label.clone()))
    })
    .accessibility_label(said)
    .checked(on)
}

/// Where a line is cut when there's no room for all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Cut {
    #[default]
    End,
    /// The middle: a path keeps its drive and its last folder.
    Middle,
}

/// One line of text, cut with an ellipsis where it's too long for its place. Resting on it then
/// shows all of it.
#[derive(IntoElement)]
pub struct Line {
    id: ElementId,
    text: SharedString,
    style: StyleRefinement,
    cut: Cut,
    /// What the tip says, whether it's cut or not.
    tip: Option<SharedString>,
}

pub fn line(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Line {
    Line {
        id: id.into(),
        text: text.into(),
        style: StyleRefinement::default(),
        cut: Cut::End,
        tip: None,
    }
}

impl Line {
    /// Cut in the middle: for a path.
    pub fn path(mut self) -> Self {
        self.cut = Cut::Middle;
        self
    }

    /// Says this on resting on it, always.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

impl Styled for Line {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Line {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::StyledExt as _;
        let is_cut = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let tip = self
            .tip
            .or_else(|| is_cut.read(cx).then(|| self.text.clone()));
        let text = self.text.clone();
        let measure = canvas(
            move |room, window, cx| {
                let style = window.text_style();
                let run: TextRun = style.to_run(text.len());
                let size = style.font_size.to_pixels(window.rem_size());
                let whole = window
                    .text_system()
                    .shape_line(text, size, &[run], None)
                    .width;
                let now = whole > room.size.width + px(0.5);
                if now != *is_cut.read(cx) {
                    // (a change made while drawing doesn't draw again by itself)
                    window.defer(cx, move |_, cx| {
                        is_cut.update(cx, |c, cx| {
                            *c = now;
                            cx.notify();
                        })
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let line = div()
            .id(self.id)
            .relative()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .map(|d| match self.cut {
                Cut::End => d.text_ellipsis(),
                Cut::Middle => d.text_ellipsis_middle(),
            })
            .refine_style(&self.style)
            .child(self.text)
            .child(measure);
        match tip {
            Some(tip) => help::hover(line, tip),
            None => line,
        }
    }
}
