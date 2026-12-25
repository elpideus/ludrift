//! Right-click menus. Whatever stands for one thing (a game, a download, a clip, a link) has one:
//! what can be done with it, the first item what a click does. The same words and icons as the
//! buttons that do the same; what a "⋯" button lists and what a right click lists are one function.
//!
//! Shift+F10 opens the focused element's. Of menus inside each other, the innermost with something to
//! say opens.

use crate::controls::menu_item;
use crate::i18n::t;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, ClipboardItem, Context, DismissEvent, Div, InteractiveElement, MouseButton, ParentElement,
    SharedString, Styled, Window, div,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// The right-click menu that is open, by its entity's number (0: none). A tip that comes up late
/// would cover it.
static OPEN: AtomicU64 = AtomicU64::new(0);

/// Whether a right-click menu is open.
pub fn open() -> bool {
    OPEN.load(Ordering::Relaxed) != 0
}

/// Gives `el` a right-click menu. The click that closes it does nothing else. An empty menu doesn't
/// open (the one around it does, if any).
///
/// `el` needs an id of its own (`.id(…)`): the open menu is kept under it.
pub fn context<E>(
    el: E,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    el.context_menu(move |menu, window, cx| {
        let this = cx.entity_id().as_u64();
        OPEN.store(this, Ordering::Relaxed);
        // only its own: another one may have opened in its place
        let closed = move || {
            let _ = OPEN.compare_exchange(this, 0, Ordering::Relaxed, Ordering::Relaxed);
        };
        cx.subscribe_self(move |_, _: &DismissEvent, _| closed())
            .detach();
        // an empty menu never opens, one whose element went is never closed: both are let go
        cx.on_release(move |_, _| closed()).detach();
        build(menu, window, cx)
    })
    .occlude(true)
}

/// A text box inside something with a menu: a right click in it keeps the box's own (cut, copy,
/// paste), instead of opening the one around it.
pub fn text_box(input: Input) -> Div {
    div()
        .w_full()
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(input)
}

/// Opens a folder, or the folder a file is in, with the desktop's file manager.
pub fn open_folder(path: &str) {
    let at = std::path::Path::new(path);
    let folder = match at.parent() {
        Some(up) if at.is_file() => up,
        _ => at,
    };
    crate::pages::open(&folder.display().to_string());
}

/// Puts text on the clipboard.
pub fn copy(text: impl Into<String>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

/// "Copy …": puts `text` on the clipboard.
pub fn copy_item(label: impl Into<SharedString>, text: impl Into<String>) -> PopupMenuItem {
    let text = text.into();
    menu_item(Icon::new(Lucide::Copy), label, false).on_click(move |_, _, cx| copy(&*text, cx))
}

/// "Open folder": a folder, or the folder a file is in.
pub fn folder_item(path: impl Into<String>) -> PopupMenuItem {
    let path = path.into();
    menu_item(Icon::new(Lucide::FolderOpen), t("menus-open-folder"), false)
        .on_click(move |_, _, _| open_folder(&path))
}

/// What any link offers: open it in the browser, copy it.
pub fn link_items(menu: PopupMenu, url: impl Into<String>) -> PopupMenu {
    let url = url.into();
    let there = url.clone();
    menu.item(
        menu_item(
            Icon::new(Lucide::ExternalLink),
            t("menus-open-in-browser"),
            false,
        )
        .on_click(move |_, _, _| crate::pages::open(&there)),
    )
    .item(copy_item(t("menus-copy-link"), url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::component::input::InputState;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        Entity, HeadlessAppContext, MouseDownEvent, MouseUpEvent, PlatformInput, Render, point, px,
        size,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    /// A text box at the top of something with a menu.
    struct Around {
        input: Entity<InputState>,
        opened: Rc<Cell<usize>>,
    }

    impl Render for Around {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opened = self.opened.clone();
            let around = div()
                .id("around")
                .size_full()
                .child(text_box(Input::new(&self.input)));
            context(around, move |menu, _, _| {
                opened.set(opened.get() + 1);
                menu.item(copy_item("Copy", "it"))
            })
        }
    }

    #[test]
    fn a_text_box_keeps_its_own_menu() {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::new(text);
        cx.update(gpui_kit::init);
        let opened = Rc::new(Cell::new(0));
        let heard = opened.clone();
        let window = cx
            .open_window(size(px(400.), px(300.)), |window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx));
                let view = cx.new(|_| Around {
                    input,
                    opened: heard,
                });
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        let mut right_click = |y: f32| {
            let position = point(px(200.), px(y));
            let button = MouseButton::Right;
            for event in [
                PlatformInput::MouseDown(MouseDownEvent {
                    button,
                    position,
                    click_count: 1,
                    ..Default::default()
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button,
                    position,
                    click_count: 1,
                    ..Default::default()
                }),
            ] {
                cx.update_window(window.into(), |_, w, cx| w.dispatch_event(event, cx))
                    .unwrap();
                cx.run_until_parked();
            }
            opened.get()
        };
        assert_eq!(right_click(12.), 0, "the menu around it opened");
        assert_eq!(right_click(200.), 1);
    }
}

#[cfg(test)]
mod gone {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext, HeadlessAppContext, IntoElement, MouseButton, MouseDownEvent, PlatformInput,
        Render, div, point, prelude::FluentBuilder, px, size,
    };

    /// A row with a menu, while it's there.
    struct Row(bool);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().when(self.0, |el| {
                el.child(context(div().id("row").size_full(), |menu, _, _| {
                    menu.item(copy_item("Copy", "it"))
                }))
            })
        }
    }

    #[test]
    fn a_menu_whose_row_went_isnt_open() {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::new(text);
        cx.update(gpui_kit::init);
        let mut row = None;
        let window = cx
            .open_window(size(px(400.), px(300.)), |window, cx| {
                let view = cx.new(|_| Row(true));
                row = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        let event = PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(200.), px(100.)),
            click_count: 1,
            ..Default::default()
        });
        cx.update_window(window.into(), |_, w, cx| w.dispatch_event(event, cx))
            .unwrap();
        cx.run_until_parked();
        assert!(open());
        let row = row.unwrap();
        cx.update(|cx| {
            row.update(cx, |row, cx| {
                row.0 = false;
                cx.notify();
            })
        });
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
        }
        assert!(!open());
    }
}
