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
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, ClipboardItem, Context, DismissEvent, InteractiveElement, ParentElement, SharedString,
    Styled, Window,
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
