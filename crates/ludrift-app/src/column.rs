//! The library column's parts around its games: the filters and the view menus, the line that says
//! how many games there are and in what order, what a right click offers, and the marks a game has.
//! The column itself is drawn in [`crate::pages`].

use crate::controls::{self, menu_choice, menu_item};
use crate::data::{Game, Group, Layout, Library, STORE_ORDER, Sort};
use crate::finding::{self, Filter, Filters};
use crate::goto::Goto;
use crate::help;
use crate::i18n::{t, tf};
use crate::reloading;
use crate::shell::{STATUSES, Shell};
use crate::sift::{self, InUse, Way};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, IntoElement, ParentElement, Rgba, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};
use std::collections::BTreeSet;

/// How much room the column has for its buttons and words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// As narrow as it goes: the search keeps the first line, most buttons go under it.
    Tight,
    Usual,
    /// What the reload does is said in words beside its button.
    Wide,
}

impl Room {
    /// For a column this wide; `None`: the whole page.
    pub fn of(width: Option<f32>) -> Room {
        match width {
            Some(w) if w < 300. => Room::Tight,
            Some(w) if w < 370. => Room::Usual,
            _ => Room::Wide,
        }
    }
}

// ---- menus ----

/// Changes the library from a menu, and draws it again.
fn change(
    library: &WeakEntity<Library>,
    act: impl Fn(&mut Library) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let library = library.clone();
    move |_, _, cx| {
        library
            .update(cx, |l, cx| {
                act(l);
                cx.notify();
            })
            .ok();
    }
}

/// The filters that let some game through (and those in use), those of the menu itself first, then
/// by submenu.
struct Offered {
    plain: Vec<Filter>,
    stores: Vec<Filter>,
    statuses: Vec<Filter>,
    collections: Vec<Filter>,
    ratings: Vec<Filter>,
    in_use: Filters,
}

impl Offered {
    fn of(l: &Library) -> Offered {
        let games = || l.games.iter().chain(&l.hidden);
        let some = |f: Filter, any: bool| (any || l.filters.has(&f)).then_some(f);
        let mut stores: Vec<&str> = Vec::new();
        for s in games().flat_map(|g| &g.stores) {
            if !stores.contains(&s.as_str()) {
                stores.push(s);
            }
        }
        stores.sort_by_key(|s| STORE_ORDER.iter().position(|o| o == s).unwrap_or(99));
        // one store: nothing to choose
        if stores.len() < 2 {
            stores.clear();
        }
        let collections: BTreeSet<&String> = games().flat_map(|g| &g.in_collections).collect();
        let rated = games().any(|g| g.rating.is_some());
        Offered {
            plain: [
                Some(Filter::Installed),
                Some(Filter::NotInstalled),
                Some(Filter::Favourite),
                Some(Filter::NeverPlayed),
                some(Filter::Update, games().any(|g| g.update.is_some())),
                some(Filter::New, games().any(|g| l.is_new(g))),
                some(Filter::Hidden, !l.hidden.is_empty()),
            ]
            .into_iter()
            .flatten()
            .collect(),
            stores: stores
                .into_iter()
                .map(|s| Filter::Store(s.into()))
                .collect(),
            statuses: STATUSES
                .iter()
                .filter(|(key, _)| games().any(|g| g.status() == *key))
                .map(|(key, _)| Filter::Status((*key).into()))
                .collect(),
            collections: collections
                .into_iter()
                .map(|c| Filter::Collection(c.clone()))
                .collect(),
            ratings: match rated {
                true => vec![Filter::Rated(80), Filter::Rated(60), Filter::NotRated],
                false => Vec::new(),
            },
            in_use: l.filters.clone(),
        }
    }
}

/// The filters: what the column shows only.
fn filter_items(
    mut menu: PopupMenu,
    library: &WeakEntity<Library>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(l) = library.upgrade() else {
        return menu;
    };
    let offered = Offered::of(l.read(cx));
    let item = {
        let (library, in_use) = (library.clone(), offered.in_use.clone());
        move |f: &Filter| {
            let chosen = f.clone();
            menu_choice(f.label(), in_use.has(f))
                .on_click(change(&library, move |l| l.filter(chosen.clone())))
        }
    };
    for (n, f) in offered.plain.iter().enumerate() {
        if n == 2 {
            menu = menu.item(PopupMenuItem::separator());
        }
        menu = menu.item(item(f));
    }
    let kinds = [
        (t("data-group-store"), offered.stores),
        (t("data-group-status"), offered.statuses),
        (t("pages-collection"), offered.collections),
        (t("data-sort-rating"), offered.ratings),
    ];
    let mut first = true;
    for (label, filters) in kinds.into_iter().filter(|(_, f)| !f.is_empty()) {
        if std::mem::take(&mut first) {
            menu = menu.item(PopupMenuItem::separator());
        }
        let item = item.clone();
        menu = menu.submenu(label, window, cx, move |menu, _, _| {
            filters.iter().fold(menu, |menu, f| menu.item(item(f)))
        });
    }
    if !offered.in_use.is_empty() {
        menu = menu.item(PopupMenuItem::separator()).item(
            menu_item(Icon::new(Lucide::FunnelX), t("pages-clear-filters"), false)
                .on_click(change(library, Library::clear_filters)),
        );
    }
    menu
}

/// The orders, then the two ways round.
fn sort_items(menu: PopupMenu, library: &WeakEntity<Library>, cx: &App) -> PopupMenu {
    let Some(l) = library.upgrade() else {
        return menu;
    };
    let (sort, way) = (l.read(cx).sort, l.read(cx).way);
    let menu = Sort::ALL.into_iter().fold(menu, |menu, s| {
        menu.item(
            menu_choice(s.label(), s == sort)
                .on_click(change(library, move |l| l.sort_by(s, s.natural()))),
        )
    });
    let there = library.clone();
    let ways = sift::ways(way, move |way: Way, _, cx| {
        there
            .update(cx, |l, cx| {
                l.sort_by(l.sort, way);
                cx.notify();
            })
            .ok();
    });
    ways.into_iter()
        .fold(menu.item(PopupMenuItem::separator()), PopupMenu::item)
}

fn layout_items(menu: PopupMenu, library: &WeakEntity<Library>, cx: &App) -> PopupMenu {
    let Some(l) = library.upgrade() else {
        return menu;
    };
    let now = l.read(cx).layout;
    let layouts = [
        (t("pages-covers"), Layout::Covers),
        (t("pages-list"), Layout::List),
        (t("pages-grid"), Layout::Grid),
    ];
    layouts.into_iter().fold(menu, |menu, (label, layout)| {
        menu.item(
            menu_choice(label, layout == now).on_click(change(library, move |l| {
                l.layout = layout;
                l.save_view();
            })),
        )
    })
}

fn group_items(menu: PopupMenu, library: &WeakEntity<Library>, cx: &App) -> PopupMenu {
    let Some(l) = library.upgrade() else {
        return menu;
    };
    let now = l.read(cx).group;
    Group::ALL.into_iter().fold(menu, |menu, g| {
        menu.item(
            menu_choice(g.label(), g == now).on_click(change(library, move |l| {
                l.group = g;
                l.folded_groups.clear();
                l.to_top.set(true);
                l.save_view();
            })),
        )
    })
}

fn names_item(library: &WeakEntity<Library>, cx: &App) -> Option<PopupMenuItem> {
    let l = library.upgrade()?;
    let names = l.read(cx).show_names;
    let item = menu_choice(t("pages-names-under-covers"), names);
    Some(item.on_click(change(library, |l| {
        l.show_names = !l.show_names;
        l.save_view();
    })))
}

/// What a right click on the column offers, where no game or heading is.
pub fn area_menu(
    shell: WeakEntity<Shell>,
    library: WeakEntity<Library>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |mut menu, window, cx| {
        let Some(l) = library.upgrade() else {
            return menu;
        };
        let (asking, grid) = {
            let l = l.read(cx);
            (l.reloading.running, l.layout == Layout::Grid)
        };
        if !asking {
            let there = library.clone();
            menu = menu.item(
                menu_item(IconName::RefreshCw, t("pages-reload"), false).on_click(
                    move |_, _, cx| {
                        there.update(cx, |l, cx| l.ask_again(cx)).ok();
                    },
                ),
            );
        }
        let there = shell.clone();
        menu = menu
            .item(
                menu_item(IconName::Plus, t("pages-add-game"), false).on_click(
                    move |_, window, cx| {
                        there.update(cx, |s, cx| s.add_game(None, window, cx)).ok();
                    },
                ),
            )
            .item(PopupMenuItem::separator());
        let (filters, sort) = (library.clone(), library.clone());
        let (groups, layouts) = (library.clone(), library.clone());
        menu = menu
            .submenu(t("pages-filters"), window, cx, move |menu, window, cx| {
                filter_items(menu, &filters, window, cx)
            })
            .submenu(t("pages-sort-by"), window, cx, move |menu, _, cx| {
                sort_items(menu, &sort, cx)
            })
            .submenu(t("pages-group-by"), window, cx, move |menu, _, cx| {
                group_items(menu, &groups, cx)
            })
            .submenu(t("pages-show-as"), window, cx, move |menu, _, cx| {
                layout_items(menu, &layouts, cx)
            });
        if !grid {
            menu = menu.item(PopupMenuItem::separator()).item(
                menu_item(IconName::PanelLeftClose, t("pages-hide-library"), false)
                    .on_click(change(&library, |l| l.folded = true)),
            );
        }
        menu
    }
}

/// What a right click on a group's heading offers.
pub fn heading_menu(
    library: WeakEntity<Library>,
    key: String,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |mut menu, _, cx| {
        let Some(l) = library.upgrade() else {
            return menu;
        };
        let (folded, any) = {
            let folded = &l.read(cx).folded_groups;
            (folded.contains(&key), !folded.is_empty())
        };
        let one = key.clone();
        menu =
            menu.item(match folded {
                true => menu_item(IconName::ChevronDown, t("pages-unfold"), false).on_click(
                    change(&library, move |l| {
                        l.folded_groups.remove(&one);
                    }),
                ),
                false => menu_item(IconName::ChevronRight, t("pages-fold"), false).on_click(
                    change(&library, move |l| {
                        l.folded_groups.insert(one.clone());
                    }),
                ),
            });
        menu = menu.item(
            menu_item(
                Icon::new(Lucide::ChevronsDownUp),
                t("pages-fold-all"),
                false,
            )
            .on_click(change(&library, |l| l.fold_all(true))),
        );
        if any {
            menu = menu.item(
                menu_item(
                    Icon::new(Lucide::ChevronsUpDown),
                    t("pages-unfold-all"),
                    false,
                )
                .on_click(change(&library, |l| l.fold_all(false))),
            );
        }
        menu
    }
}

// ---- the lines over the games ----

/// The filters' button.
pub fn filters_button(library: WeakEntity<Library>, in_use: bool) -> impl IntoElement {
    controls::button("filters")
        .ghost()
        .icon(Icon::new(Lucide::Funnel))
        .tooltip(t("pages-filters"))
        .selected(in_use)
        .dropdown_menu(move |menu, window, cx| filter_items(menu, &library, window, cx))
}

/// The view's button: how the column shows games.
pub fn view_button(library: WeakEntity<Library>, small: bool) -> impl IntoElement {
    controls::button("view")
        .ghost()
        .when(small, |b| b.xsmall())
        .icon(Icon::new(Lucide::LayoutGrid))
        .tooltip(t("pages-view"))
        .dropdown_menu(move |menu, _, cx| {
            let menu = menu.item(PopupMenuItem::label(t("pages-show-as")));
            let menu = layout_items(menu, &library, cx)
                .item(PopupMenuItem::separator())
                .item(PopupMenuItem::label(t("pages-group-by")));
            let menu = group_items(menu, &library, cx).item(PopupMenuItem::separator());
            match names_item(&library, cx) {
                Some(names) => menu.item(names),
                None => menu,
            }
        })
}

/// Adds a game that comes from no store.
pub fn add_button(small: bool, cx: &Context<Shell>) -> impl IntoElement + use<> {
    controls::button("add-game")
        .ghost()
        .when(small, |b| b.xsmall())
        .icon(IconName::Plus)
        .tooltip(t("pages-add-game"))
        .on_click(cx.listener(|this, _, window, cx| this.add_game(None, window, cx)))
}

/// How many games there are and in what order (a click changes it), then what the stores say, and
/// the button that asks them again.
pub fn summary(shell: &Shell, count: usize, room: Room, cx: &Context<Shell>) -> impl IntoElement {
    let library = shell.library.read(cx);
    let hidden = match library.filters.has(&Filter::Hidden) {
        true => library.hidden.len(),
        false => 0,
    };
    // (a search finds hidden ones too)
    let total = (library.games.len() + hidden).max(count);
    let narrowed = !library.filters.is_empty() || library.searching();
    let values = [("count", count.into()), ("total", total.into())];
    let words = match (narrowed, room) {
        (false, _) => tf("pages-games-count", &[("count", total.into())]),
        (true, Room::Tight) => tf("pages-games-shown-short", &values),
        (true, _) => tf("pages-games-shown", &values),
    };
    let brought = reloading::brought(library, cx);
    let (instead, beside) = match room {
        Room::Wide => (None, brought),
        _ => (brought, None),
    };
    let small = room == Room::Tight;
    let there = shell.library.downgrade();
    let (sort, way) = (library.sort, library.way);
    div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(24.))
        .text_xs()
        .text_color(theme::text_dim())
        .child(div().flex_1().min_w_0().flex().items_center().map(|d| {
            match instead {
                Some(said) => d.child(said),
                None => d
                    .child(controls::line("summary", words).min_w_0())
                    .when(total > 0, |d| {
                        d.child(div().flex_none().pl_1().child("·")).child(
                            controls::button("sort")
                                .ghost()
                                .xsmall()
                                .flex_none()
                                .tooltip(tf(
                                    "pages-sorted-by",
                                    &[("order", sort.label().into()), ("way", way.label().into())],
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_color(theme::text_soft())
                                        .child(sort.label())
                                        .child(way.icon().xsmall()),
                                )
                                .dropdown_menu(move |menu, _, cx| sort_items(menu, &there, cx)),
                        )
                    }),
            }
        }))
        .children(beside)
        .when(small, |d| {
            d.child(view_button(shell.library.downgrade(), true))
                .child(add_button(true, cx))
        })
        .child(reloading::button(library, room == Room::Wide, cx))
}

/// The filters in use, as chips.
pub fn chips(library: &Library, there: &WeakEntity<Library>) -> Option<AnyElement> {
    let act = |act: Box<dyn Fn(&mut Library)>| {
        let there = there.clone();
        move |_: &mut Window, cx: &mut App| {
            there
                .update(cx, |l, cx| {
                    act(l);
                    cx.notify();
                })
                .ok();
        }
    };
    let in_use = library
        .filters
        .iter()
        .map(|f| {
            let gone = f.clone();
            InUse::new(f.label(), act(Box::new(move |l| l.filter(gone.clone()))))
        })
        .collect();
    sift::bar(
        "library-filters",
        in_use,
        act(Box::new(Library::clear_filters)),
    )
}

/// No game answers: what hides them, and what brings them back.
pub fn nothing(library: &Library, cx: &Context<Shell>) -> AnyElement {
    let typed = library.search.trim();
    let filtered = !library.filters.is_empty();
    let search = finding::Search::new(typed);
    let why = match &search {
        None => t("pages-no-matches-filters").to_string(),
        Some(s) => {
            // the filters may be what hides them
            let games = library.games.iter().chain(&library.hidden);
            let order = (library.sort, library.way);
            let without =
                finding::find(games, &library.index, Some(s), &Filters::default(), order).len();
            match without {
                0 => tf("pages-no-matches-search", &[("typed", typed.into())]),
                n => tf("pages-no-matches-both", &[("count", n.into())]),
            }
        }
    };
    let mut ways = Vec::new();
    if filtered {
        ways.push(
            controls::button("clear-filters")
                .label(t("pages-clear-filters"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.library.update(cx, |l, cx| {
                        l.clear_filters();
                        cx.notify();
                    })
                })),
        );
    }
    if search.is_some() {
        ways.push(
            controls::button("clear-search")
                .label(t("pages-clear-search"))
                .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx))),
        );
    }
    in_the_middle(t("pages-no-matches"), why, ways)
}

/// The library has no games: where they come from.
pub fn no_games(cx: &Context<Shell>) -> AnyElement {
    let ways = vec![
        controls::button("stores-sign-in")
            .label(Goto::Stores.label())
            .on_click(
                cx.listener(|this, _, window, cx| this.open_setting(Goto::Stores, window, cx)),
            ),
        controls::button("add-first-game")
            .primary()
            .label(t("pages-add-game"))
            .on_click(cx.listener(|this, _, window, cx| this.add_game(None, window, cx))),
    ];
    in_the_middle(t("pages-no-games"), t("pages-no-games-hint"), ways)
}

/// In place of the games: why there are none, and what can be done.
fn in_the_middle(
    title: &'static str,
    why: impl Into<SharedString>,
    ways: Vec<Button>,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .p_4()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .w_full()
                .text_xs()
                .text_center()
                .text_color(theme::text_soft())
                .child(why.into()),
        )
        .child(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_2()
                .children(ways.into_iter().map(|b| b.small())),
        )
        .into_any_element()
}

// ---- a game's marks ----

/// What a game's row or cover says beside its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// It came in the last days.
    pub new: bool,
    /// The newer version there is of it.
    pub update: Option<String>,
    /// It's installed, and nothing else in the column says so.
    pub installed: bool,
}

impl Marks {
    pub fn of(l: &Library, g: &Game) -> Marks {
        let grouped = l.group == Group::Installed && !l.searching();
        Marks {
            new: l.is_new(g),
            update: g.update.clone(),
            installed: g.installed && !grouped && !l.filters.has(&Filter::Installed),
        }
    }

    /// "New", in words.
    pub fn word(&self, game: i64) -> Option<impl IntoElement + use<>> {
        self.new.then(|| {
            help::hover(
                div()
                    .id(("new", game as u64))
                    .flex_none()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent()),
                t("pages-new-tip"),
            )
            .child(t("data-new"))
        })
    }

    /// The others, one icon each.
    pub fn icons(&self, game: i64) -> Vec<AnyElement> {
        let mark = |what: &'static str, tip: String, icon: Lucide, colour: Rgba| {
            help::hover(div().id((what, game as u64)).flex_none(), tip)
                .child(Icon::new(icon).size(px(14.)).text_color(colour))
                .into_any_element()
        };
        let mut marks = Vec::new();
        if let Some(version) = &self.update {
            let tip = tf("pages-update-tip", &[("version", version.as_str().into())]);
            marks.push(mark("update", tip, Lucide::CircleArrowUp, theme::accent()));
        }
        if self.installed {
            let tip = t("data-heading-installed").to_string();
            marks.push(mark(
                "installed",
                tip,
                Lucide::HardDrive,
                theme::text_soft(),
            ));
        }
        marks
    }

    /// All of them on a cover, each on ground of its own.
    pub fn over_cover(&self, game: i64) -> impl IntoElement + use<> {
        let word = self
            .word(game)
            .map(|w| div().px_1p5().child(w).into_any_element());
        let marks = word.into_iter().chain(self.icons(game));
        div()
            .absolute()
            .top_1()
            .right_1()
            .flex()
            .gap_1()
            .children(marks.map(|m| {
                div()
                    .h(px(20.))
                    .min_w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .bg(theme::island())
                    .child(m)
            }))
    }
}
