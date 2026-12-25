//! Right-click menus of what stands on a game's page besides the game itself ([`crate::game_menu`]):
//! a picture, a trailer, a video, a post, a review, a DLC, a fact. In each, the first line is what a
//! click does.

use crate::controls::menu_item;
use crate::data::{self, Library};
use crate::i18n::t;
use crate::menus::{copy_item, folder_item, link_items};
use crate::pages::{self, MediaItem};
use crate::shell::Shell;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{Context, WeakEntity};
use ludrift_core::{Dlc, News, Notification, Review, Video};
use serde_json::{Value, json};

/// A line that opens a page in the browser, by what the page is ("Open on YouTube").
fn page_item(words: &'static str, url: String) -> PopupMenuItem {
    menu_item(Icon::new(Lucide::ExternalLink), words, false)
        .on_click(move |_, _, _| pages::open(&url))
}

/// A picture or a trailer of the game's media, the `at`-th. `large`: it's over the window already.
pub(crate) fn media(
    menu: PopupMenu,
    (game, at, item): (i64, usize, &MediaItem),
    large: bool,
    (library, shell): (WeakEntity<Library>, WeakEntity<Shell>),
) -> PopupMenu {
    match item {
        MediaItem::Video { index, page, .. } => {
            let index = *index;
            let play = menu_item(IconName::Play, t("page-menus-play-here"), false).on_click(
                move |_, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            l.lightbox = None;
                            l.show_media(at, cx);
                        })
                        .ok();
                    shell
                        .update(cx, |s, cx| s.play_trailer(game, at, index, cx))
                        .ok();
                },
            );
            let menu = menu.item(play);
            match page {
                Some(page) => link_items(menu, page.clone()),
                None => menu,
            }
        }
        // (one that's a file here has a folder, not a page)
        MediaItem::Picture(url) => {
            let menu = match large {
                true => menu,
                false => menu.item(
                    menu_item(
                        Icon::new(Lucide::Maximize2),
                        t("page-menus-view-large"),
                        false,
                    )
                    .on_click(move |_, _, cx| {
                        library
                            .update(cx, |l, cx| {
                                l.show_media(at, cx);
                                l.lightbox = Some(at);
                                cx.notify();
                            })
                            .ok();
                    }),
                ),
            };
            if !url.starts_with("https://") {
                return menu.item(folder_item(url.clone()));
            }
            let picture = url.clone();
            link_items(menu, url.clone()).item(
                menu_item(
                    Icon::new(Lucide::FileDown),
                    t("page-menus-save-picture"),
                    false,
                )
                .on_click(move |_, _, cx| {
                    shell
                        .update(cx, |s, cx| s.save_picture(picture.clone(), cx))
                        .ok();
                }),
            )
        }
    }
}

/// The name a saved picture is offered: the one it has on its site.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    match path.rsplit('/').next() {
        Some(name) if name.contains('.') => name.to_string(),
        Some(name) if !name.is_empty() => format!("{name}.jpg"),
        _ => "picture.jpg".into(),
    }
}

impl Shell {
    /// Asks where to save a picture from the web, then puts it there (`art.save`).
    fn save_picture(&mut self, url: String, cx: &mut Context<Self>) {
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let asked = cx.prompt_for_new_path(&home, Some(&file_name(&url)));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(file))) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let engine = this.library.read(cx).engine().clone();
                let file = file.display().to_string();
                let input = json!({ "url": url, "file": file });
                data::call(
                    &engine,
                    "art.save",
                    input,
                    cx,
                    move |this: &mut Shell, saved: Result<Value, String>, cx| {
                        let (title, body) = match saved {
                            Ok(_) => (t("page-menus-saved"), file),
                            Err(e) => (t("page-menus-not-saved"), e),
                        };
                        let note = Notification {
                            title: title.into(),
                            body,
                            ..Default::default()
                        };
                        this.notices.update(cx, |n, cx| n.say(note, cx));
                    },
                );
            })
            .ok();
        })
        .detach();
    }
}

/// A video about the game, on YouTube.
pub(crate) fn video(menu: PopupMenu, v: &Video) -> PopupMenu {
    let here = v.clone();
    let play = menu_item(IconName::Play, t("page-menus-play-here"), false)
        .on_click(move |_, _, cx| crate::watch::open(here.clone(), cx));
    link_items(menu.item(play), v.url.clone())
}

/// A post of the news, the `index`-th: read here when its words are.
pub(crate) fn post(
    menu: PopupMenu,
    (index, n): (usize, &News),
    library: WeakEntity<Library>,
) -> PopupMenu {
    let menu = match n.body.is_empty() {
        true => menu,
        false => menu.item(
            menu_item(Icon::new(Lucide::Newspaper), t("pages-news-read"), false).on_click(
                move |_, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            l.reading = Some(index);
                            cx.notify();
                        })
                        .ok();
                },
            ),
        ),
    };
    link_items(menu, n.url.clone())
}

/// A player's review. `page`: where Steam lists them all.
pub(crate) fn review(menu: PopupMenu, r: &Review, page: Option<&String>) -> PopupMenu {
    let menu = menu.item(copy_item(t("page-menus-copy-review"), r.text.clone()));
    match page {
        Some(page) => menu.item(page_item(t("page-menus-all-reviews"), page.clone())),
        None => menu,
    }
}

/// A DLC.
pub(crate) fn dlc(menu: PopupMenu, d: &Dlc) -> PopupMenu {
    let menu = match &d.url {
        Some(url) => menu
            .item(page_item(t("page-menus-store-page"), url.clone()))
            .item(copy_item(t("menus-copy-link"), url.clone())),
        None => menu,
    };
    menu.item(copy_item(t("page-menus-copy-name"), d.name.clone()))
}

/// A fact about the game: its words, to copy.
pub(crate) fn fact(menu: PopupMenu, value: impl Into<String>) -> PopupMenu {
    menu.item(copy_item(t("page-menus-copy"), value))
}

/// A folder.
pub(crate) fn folder(menu: PopupMenu, dir: &str) -> PopupMenu {
    menu.item(folder_item(dir))
        .item(copy_item(t("page-menus-copy-path"), dir))
}

/// The verdict: what players report (`game`: as the engine names it, and its name), when ProtonDB
/// has reports, and the verdict in words.
pub(crate) fn verdict(
    menu: PopupMenu,
    game: Option<(String, String)>,
    words: impl Into<String>,
) -> PopupMenu {
    let menu = match game {
        Some((game, name)) => menu.item(
            menu_item(Icon::new(Lucide::Atom), t("page-menus-reports"), false).on_click(
                move |_, window, cx| crate::proton::open(game.clone(), name.clone(), window, cx),
            ),
        ),
        None => menu,
    };
    menu.item(copy_item(t("page-menus-copy-verdict"), words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_picture_keeps_its_name() {
        let name = file_name("https://cdn.example.com/apps/268910/ss_1f.1920x1080.jpg?t=17#a");
        assert_eq!(name, "ss_1f.1920x1080.jpg");
        assert_eq!(file_name("https://cdn.example.com/shots/one"), "one.jpg");
        assert_eq!(file_name("https://cdn.example.com/"), "picture.jpg");
    }
}
