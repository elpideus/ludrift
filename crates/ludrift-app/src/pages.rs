//! What each page shows. Pages read everything through the library model ([`crate::data`]), which
//! talks to the engine's actions like every front end.

use crate::controls;
use crate::data::{self, Game, Group, Layout, Library, Sort};
use crate::drag;
use crate::fade;
use crate::game_menu::{self, Main};
use crate::help;
use crate::i18n::{t, tf};
use crate::jobs::Job;
use crate::menus;
use crate::page_menus;
use crate::play::State;
use crate::shapes;
use crate::shell::Shell;
use crate::theme;
use crate::watch;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::{Icon, IconName, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, IntoElement, ObjectFit, ParentElement, Rgba,
    SharedString, WeakEntity, Window, div, linear_color_stop, linear_gradient, prelude::*, px,
    relative,
};
use ludrift_core::GameDetails;
use ludrift_core::playing::Look;

/// The Library page: the library column on the left, the selected game's details on the right
/// (the layout of the drawing in SPEC.md section 7).
pub fn library(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let viewport = f32::from(window.viewport_size().width);
    let shared = crate::layout::beside_rail(viewport);
    let (layout, folded, width) = {
        let l = shell.library.read(cx);
        (
            l.layout,
            l.folded,
            crate::layout::list_width(l.column_share, shared),
        )
    };
    let grid = layout == Layout::Grid;
    // the room the covers have: the whole page in Grid, else the column (both less their padding,
    // and the ring around the games)
    let room = if grid {
        viewport - theme::RAIL_WIDTH - 24. - 24. - 4.
    } else {
        width - 24. - 4.
    };
    let page = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        // the column's edge follows the pointer while it's dragged
        .on_drag_move::<drag::ResizeColumn>(cx.listener(
            move |this, ev: &gpui_kit::DragMoveEvent<drag::ResizeColumn>, _, cx| {
                let left = theme::RAIL_WIDTH + 16.;
                let share =
                    crate::layout::list_share(f32::from(ev.event.position.x) - left, shared);
                this.library
                    .update(cx, |l, cx| l.set_column_share(share, cx));
            },
        ));
    let per_row = theme::covers_per_row(room);
    shell.per_row.set(per_row);
    shell.cover_width.set(theme::cover_width(room, per_row));
    // the games show that the keyboard is on them
    let keyed = shell.games_focus.is_focused(window) && window.last_input_was_keyboard();
    if grid {
        return page.child(library_column(shell, None, (per_row, keyed), cx));
    }
    let page = if folded {
        page.gap_2().child(folded_column(shell, cx))
    } else {
        page.child(library_column(shell, Some(width), (per_row, keyed), cx))
            .child(drag::column_handle("library-edge", cx))
    };
    // the game page's width
    let column = if folded { FOLDED_WIDTH } else { width };
    let area = shared - column - 8.;
    page.child(details(shell, area, cx))
}

// ---- the library column ----

/// How wide the library column is while it's folded away.
const FOLDED_WIDTH: f32 = 44.;

/// The library column, folded away: a strip with what brings it back.
fn folded_column(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let filtered = {
        let l = shell.library.read(cx);
        l.installed_only || l.favorites_only
    };
    div()
        .id("library-folded")
        .w(px(FOLDED_WIDTH))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .py_3()
        .rounded_2xl()
        .bg(theme::island())
        .child(
            controls::button("unfold")
                .ghost()
                .icon(IconName::PanelLeftOpen)
                .tooltip(t("pages-show-library"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.library.update(cx, |l, cx| {
                        l.folded = false;
                        cx.notify();
                    })
                })),
        )
        .child(
            controls::button("unfold-search")
                .ghost()
                .icon(IconName::Search)
                .tooltip(t("pages-search-library"))
                // a filter that's on hides games: say so here too
                .selected(filtered)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.find_game(&crate::keys::FindGame, window, cx)
                })),
        )
}

/// The library column: `width` in logical pixels, or `None` to fill the page (Grid).
fn library_column(
    shell: &Shell,
    width: Option<f32>,
    (per_row, keyed): (usize, bool),
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let library = shell.library.read(cx);
    let grid = library.layout == Layout::Grid;
    let count = library.visible().len();
    let total = library.games.len();
    let filtered = library.installed_only || library.favorites_only;
    let checking = library.checking > 0;
    let body: AnyElement = if awaited(library) {
        div()
            .flex_1()
            .min_h_0()
            .child(match library.layout {
                Layout::List => shapes::games(),
                Layout::Covers | Layout::Grid => shapes::covers(per_row, shell.cover_width.get()),
            })
            .into_any_element()
    } else if let Some(error) = &library.error {
        message(t("pages-library-unreadable"), error)
    } else if total == 0 {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(message(t("pages-no-games"), t("pages-no-games-hint")).into_any_element())
            .child(
                controls::button("add-first-game")
                    .primary()
                    .label(t("pages-add-game"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_game(None, window, cx))),
            )
            .into_any_element()
    } else if count == 0 {
        message(t("pages-no-matches"), "")
    } else {
        let per_row = match library.layout {
            Layout::List => 1,
            Layout::Covers | Layout::Grid => per_row,
        };
        let rows = library.rows(per_row);
        // the lines are measured again only when their shape changes; the scroll stays near
        let shape = {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            library.layout.hash(&mut h);
            theme::is_dense().hash(&mut h);
            // whole pixels (`cover_width`)
            (shell.cover_width.get() as u32).hash(&mut h);
            for r in &rows {
                match r {
                    data::Row::Heading { key, folded, .. } => (0u8, key, *folded).hash(&mut h),
                    data::Row::Games(ids) => (1u8, ids.len()).hash(&mut h),
                }
            }
            h.finish()
        };
        if shape != shell.rows_shape.get() {
            shell.rows_shape.set(shape);
            let top = shell.games_list.logical_scroll_top();
            shell.games_list.reset(rows.len());
            shell.games_list.scroll_to(gpui_kit::ListOffset {
                item_ix: top.item_ix.min(rows.len().saturating_sub(1)),
                offset_in_item: top.offset_in_item,
            });
        }
        *shell.game_rows.borrow_mut() = rows;
        let list = game_lines(shell.games_list.clone(), cx).into_any_element();
        // one stop of Tab: the arrows choose among them (crate::keys)
        div()
            .id("games")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&shell.games_focus)
            .key_context(crate::keys::GAMES)
            .rounded_lg()
            .border_2()
            .border_color(if keyed {
                theme::accent().into()
            } else {
                gpui_kit::transparent_black()
            })
            .on_action(cx.listener(|this, _: &crate::keys::Up, _, cx| {
                this.move_in_games(crate::keys::Move::Up, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::Down, _, cx| {
                this.move_in_games(crate::keys::Move::Down, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::Left, _, cx| {
                this.move_in_games(crate::keys::Move::Left, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::Right, _, cx| {
                this.move_in_games(crate::keys::Move::Right, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::First, _, cx| {
                this.move_in_games(crate::keys::Move::First, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::Last, _, cx| {
                this.move_in_games(crate::keys::Move::Last, cx)
            }))
            .on_action(cx.listener(Shell::go_to_play))
            .child(list)
            .into_any_element()
    };
    let summary = if count == total {
        tf("pages-games-count", &[("count", total.into())])
    } else {
        tf(
            "pages-games-shown",
            &[("count", count.into()), ("total", total.into())],
        )
    };

    div()
        .map(|d| match width {
            Some(w) => d.w(px(w)).flex_none(),
            None => d.flex_1().min_w_0(),
        })
        .h_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_2xl()
        .bg(theme::island())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&shell.search)
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    ),
                )
                .child(filters_menu(shell.library.downgrade(), filtered))
                .child(view_menu(shell.library.downgrade()))
                .child(
                    controls::button("add-game")
                        .ghost()
                        .icon(IconName::Plus)
                        .tooltip(t("pages-add-game"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.add_game(None, window, cx)),
                        ),
                )
                .when(!grid, |d| {
                    d.child(
                        controls::button("fold")
                            .ghost()
                            .icon(IconName::PanelLeftClose)
                            .tooltip(t("pages-hide-library"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.library.update(cx, |l, cx| {
                                    l.folded = true;
                                    cx.notify();
                                })
                            })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(theme::text_dim())
                .child(controls::line("summary", summary).flex_1())
                .when(checking, |d| d.child(checking_mark())),
        )
        .child(div().flex_1().min_h_0().flex().flex_col().child(body))
}

/// No games to show yet, but some may come: the library is being read, or it is the first start and
/// the stores haven't answered.
pub(crate) fn awaited(l: &Library) -> bool {
    l.loading || (l.error.is_none() && l.games.is_empty() && l.checking > 0)
}

/// The stores are being asked for new games: the games shown stay usable meanwhile.
fn checking_mark() -> impl IntoElement {
    div()
        .id("checking-stores")
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(
            gpui_kit::component::spinner::Spinner::new()
                .xsmall()
                .color(theme::text_dim().into()),
        )
        .child(t("pages-checking-stores"))
        .tooltip(|window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(t("pages-checking-stores-tip"))
                .build(window, cx)
        })
}

/// Filters: what the column lets through.
fn filters_menu(library: WeakEntity<Library>, active: bool) -> impl IntoElement {
    controls::button("filters")
        .ghost()
        .icon(Icon::new(Lucide::Funnel))
        .tooltip(t("pages-filters"))
        .selected(active)
        .dropdown_menu(move |menu, _, cx| {
            let Some(l) = library.upgrade() else {
                return menu;
            };
            let (installed, favorites) = {
                let l = l.read(cx);
                (l.installed_only, l.favorites_only)
            };
            menu.item(toggle(
                &library,
                t("pages-installed-only"),
                installed,
                |l| l.installed_only = !l.installed_only,
            ))
            .item(toggle(
                &library,
                t("pages-favourites-only"),
                favorites,
                |l| l.favorites_only = !l.favorites_only,
            ))
        })
}

/// View: how the column sorts and shows games.
fn view_menu(library: WeakEntity<Library>) -> impl IntoElement {
    controls::button("view")
        .ghost()
        .icon(Icon::new(Lucide::LayoutGrid))
        .tooltip(t("pages-view"))
        .dropdown_menu(move |menu, _, cx| {
            let Some(l) = library.upgrade() else {
                return menu;
            };
            let (sort, names, layout, grouping) = {
                let l = l.read(cx);
                (l.sort, l.show_names, l.layout, l.group)
            };
            let mut menu = menu
                .item(PopupMenuItem::label(t("pages-show-as")))
                .item(toggle(
                    &library,
                    t("pages-covers"),
                    layout == Layout::Covers,
                    |l| l.layout = Layout::Covers,
                ))
                .item(toggle(
                    &library,
                    t("pages-list"),
                    layout == Layout::List,
                    |l| l.layout = Layout::List,
                ))
                .item(toggle(
                    &library,
                    t("pages-grid"),
                    layout == Layout::Grid,
                    |l| l.layout = Layout::Grid,
                ))
                .item(PopupMenuItem::separator())
                .item(PopupMenuItem::label(t("pages-sort-by")));
            for s in Sort::ALL {
                menu = menu.item(toggle(&library, s.label(), sort == s, move |l| l.sort = s));
            }
            menu = menu
                .item(PopupMenuItem::separator())
                .item(PopupMenuItem::label(t("pages-group-by")));
            for g in Group::ALL {
                menu = menu.item(toggle(&library, g.label(), grouping == g, move |l| {
                    l.group = g;
                    l.folded_groups.clear();
                }));
            }
            menu.item(PopupMenuItem::separator()).item(toggle(
                &library,
                t("pages-names-under-covers"),
                names,
                |l| l.show_names = !l.show_names,
            ))
        })
}

/// A menu item with a check mark that changes the library model.
fn toggle(
    library: &WeakEntity<Library>,
    label: &'static str,
    checked: bool,
    change: impl Fn(&mut Library) + 'static,
) -> PopupMenuItem {
    let library = library.clone();
    controls::menu_choice(label, checked).on_click(move |_, _, cx| {
        library
            .update(cx, |l, cx| {
                change(l);
                l.save_view();
                cx.notify();
            })
            .ok();
    })
}

/// The column's lines: group headings, rows of covers, or one line per game. Only the lines on
/// screen are built, so big libraries stay fast.
fn game_lines(state: gpui_kit::ListState, cx: &mut Context<Shell>) -> impl IntoElement {
    gpui_kit::list(
        state,
        cx.processor(move |this: &mut Shell, ix: usize, _, cx| {
            let Some(row) = this.game_rows.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let ids = match row {
                data::Row::Heading {
                    key,
                    label,
                    count,
                    folded,
                } => return heading(key, label, count, folded, cx),
                data::Row::Games(ids) => ids,
            };
            let library = this.library.read(cx);
            let (selected, names, layout) = (library.selected, library.show_names, library.layout);
            let games: Vec<Game> = ids
                .iter()
                .filter_map(|id| library.game(*id).cloned())
                .collect();
            // web pictures on screen are fetched into the cache
            let wanted: Vec<String> = games
                .iter()
                .filter_map(|g| match layout {
                    Layout::List => g.art.icon.clone().or_else(|| g.art.cover.clone()),
                    _ => g.art.cover.clone(),
                })
                .filter(|u| u.starts_with("https://"))
                .collect();
            if !wanted.is_empty() {
                this.library.update(cx, |l, cx| l.want_art(wanted, cx));
            }
            if layout == Layout::List {
                return match games.first() {
                    Some(g) => list_row(g, selected == Some(g.id), cx).into_any_element(),
                    None => div().into_any_element(),
                };
            }
            let covers: Vec<_> = games
                .iter()
                .map(|g| {
                    let on = selected == Some(g.id);
                    cover(g, this.cover_width.get(), on, names || on, cx)
                })
                .collect();
            div()
                .w_full()
                .flex()
                .gap(px(theme::cover_gap()))
                .pb_3()
                .children(covers)
                .into_any_element()
        }),
    )
    .flex_1()
    .min_h_0()
}

/// A group's heading: its name and how many games; a click folds the group away or brings it back.
fn heading(
    key: String,
    label: String,
    count: usize,
    folded: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("group-{key}")))
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .pt_1()
        .pb_2()
        .cursor_pointer()
        .group("heading")
        .child(
            Icon::new(if folded {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .xsmall()
            .text_color(theme::text_dim()),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_dim())
                .group_hover("heading", |s| s.text_color(theme::text()))
                .child(controls::line("label", label)),
        )
        .child(
            div()
                .flex_none()
                .px_1p5()
                .rounded_full()
                .bg(theme::control())
                .text_xs()
                .text_color(theme::text_dim())
                .child(count.to_string()),
        )
        .child(div().flex_1().h(px(1.)).bg(theme::edge()))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.library.update(cx, |l, cx| {
                if !l.folded_groups.remove(&key) {
                    l.folded_groups.insert(key.clone());
                }
                cx.notify();
            })
        }))
        .into_any_element()
}

fn list_row(game: &Game, selected: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let id = game.id;
    // the square icon, else (missing, or it won't load) the cover
    let whole = |path: Option<String>| fade::picture("cover", path).given().rounded_md();
    let art = match (&game.art.icon, &game.art.cover) {
        (Some(icon), cover) => Some(
            fade::picture("icon", Some(icon.clone()))
                .given()
                .rounded_md()
                .when_some(cover.clone(), |p, c| p.or(whole(Some(c)))),
        ),
        (None, Some(c)) => Some(whole(Some(c.clone()))),
        (None, None) => None,
    };
    let row = div()
        .id(ElementId::from(("row", id as u64)))
        .w_full()
        .h(px(if theme::is_dense() { 34. } else { 44. }))
        .px_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded_lg()
        .cursor_pointer()
        .when(selected, |d| d.bg(theme::control()))
        .when(!selected, |d| d.hover(|s| s.bg(theme::hover())))
        .child(
            div()
                .size(px(if theme::is_dense() { 24. } else { 32. }))
                .flex_none()
                .rounded_md()
                .overflow_hidden()
                .when(art.is_none(), |d| d.bg(theme::control()))
                .when(!game.installed, |d| d.opacity(0.55))
                .children(art),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    controls::line("name", game.name.clone())
                        .text_sm()
                        .text_color(if game.installed {
                            theme::text()
                        } else {
                            theme::text_dim()
                        }),
                )
                .child(
                    controls::line("playtime", data::playtime(game.playtime_minutes))
                        .text_xs()
                        .text_color(theme::text_dim()),
                ),
        )
        .when(game.favorite, |d| {
            d.child(
                Icon::new(IconName::StarFill)
                    .small()
                    .text_color(theme::accent()),
            )
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            window.focus(&this.games_focus, cx);
            this.library.update(cx, |l, cx| l.select(id, cx));
        }));
    game_menu::around(row, id, cx.entity().downgrade())
}

fn cover(
    game: &Game,
    width: f32,
    selected: bool,
    show_name: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let id = game.id;
    let name = game.name.clone();
    let art = match &game.art.cover {
        Some(path) => fade::picture("art", Some(path.clone()))
            .given()
            .or(cover_placeholder(&name))
            // inside the frame's own corners
            .rounded(px(6.))
            .into_any_element(),
        None => cover_placeholder(&name),
    };
    let group = SharedString::from(format!("cover-{id}"));
    let cover = div()
        .id(ElementId::from(("cover", id as u64)))
        .group(group.clone())
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .cursor_pointer()
        .child(
            div()
                .w(px(width))
                .h(px(width * 1.5))
                .rounded_lg()
                .overflow_hidden()
                .border_2()
                .border_color(if selected {
                    theme::accent()
                } else {
                    Rgba {
                        a: 0.,
                        ..theme::accent()
                    }
                })
                .bg(theme::control())
                // games that aren't installed are dimmed, like in the stores
                .when(!game.installed, |d| d.opacity(0.55))
                .hover(|s| s.border_color(theme::edge()))
                .child(art),
        )
        // the name line keeps its height when hidden, so every row is the same height; hidden
        // names show on hover
        .child(
            div()
                .h(px(16.))
                .line_height(px(16.))
                .text_xs()
                .text_color(if selected {
                    theme::text()
                } else if show_name {
                    theme::text_dim()
                } else {
                    Rgba {
                        a: 0.,
                        ..theme::text_dim()
                    }
                })
                .group_hover(group, |s| s.text_color(theme::text_dim()))
                .child(controls::line("name", name)),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            window.focus(&this.games_focus, cx);
            this.library.update(cx, |l, cx| {
                // in Grid, a click shows the game's details
                if l.layout == Layout::Grid {
                    l.layout = Layout::Covers;
                }
                l.select(id, cx);
            });
        }));
    game_menu::around(cover, id, cx.entity().downgrade())
}

/// A cover without art: the game's name on a plain tile.
fn cover_placeholder(name: &str) -> AnyElement {
    div()
        .size_full()
        .p_2()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::control())
        .text_xs()
        .text_center()
        .text_color(theme::text_dim())
        // its own width, so a long name wraps
        .child(div().w_full().child(name.to_string()))
        .into_any_element()
}

/// A short message in the middle of an area: a title and a line under it.
fn message(title: impl Into<SharedString>, text: impl Into<SharedString>) -> AnyElement {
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
                .text_center()
                .child(title.into()),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(theme::text_dim())
                .child(text.into()),
        )
        .into_any_element()
}

// ---- the details area ----

fn details(shell: &Shell, wide: f32, cx: &mut Context<Shell>) -> impl IntoElement {
    let columns = crate::layout::columns(wide);
    let area = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .rounded_2xl()
        .overflow_hidden()
        .bg(theme::island());
    let library = shell.library.read(cx);
    let Some(game) = library.selected_game().cloned() else {
        return area.child(if awaited(library) {
            shapes::page(wide)
        } else {
            message(t("pages-no-game-selected"), "")
        });
    };
    let info = library.info.clone().filter(|i| i.game.id == game.id);
    let store = library.details.get(&game.id).cloned();
    let notice = library.notice.clone();
    let jobs = shell.jobs.read(cx);
    let (state, beside) = game_menu::doing(&game, library, jobs);
    let next = library.nexts.get(&game.id).cloned();
    let early = Early::of(beside, next, &game);
    let waits = match state {
        State::Working("wait", _) => Some(t("pages-waits-its-turn").to_string()),
        State::Working("later", _) => jobs.get(&game.name).map(Job::why_words),
        _ => None,
    };
    // what a stopped install left, while nothing is done to the game
    let leftover = library
        .leftovers
        .get(&game.id)
        .cloned()
        .flatten()
        .filter(|_| !game.installed && matches!(state, State::Idle));
    let reviews = ReviewsShown::of(library, game.id);
    let prices = library.prices.get(&game.id).cloned();
    let verdict = library.verdicts.get(&game.id).cloned();
    let news = library.news.get(&game.id).cloned().unwrap_or_default();
    let players = library.buying.players.get(&game.id).cloned();
    let videos = library.buying.videos.get(&game.id).cloned();
    let critics = library.buying.critics.get(&game.id).cloned();
    let recent_players = library.buying.recent_players;
    let video_kind = library.buying.video_kind.clone();
    let shot = library.screenshot;
    let coming = |part: data::Part| library.coming.contains(&(game.id, part));
    let (details_come, news_come) = (coming(data::Part::Details), coming(data::Part::News));
    let dlc_come = library
        .buying
        .dlc
        .get(&game.id)
        .is_some_and(Option::is_none);
    let items = store
        .as_ref()
        .and_then(|d| d.as_ref())
        .map(media_items)
        .unwrap_or_default();
    // the banner's; the page's others are fetched as they come near the view
    let wanted: Vec<String> = [&game.art.hero, &game.art.logo]
        .into_iter()
        .flatten()
        .filter(|u| u.starts_with("https://"))
        .cloned()
        .collect();
    if !wanted.is_empty() {
        shell.library.update(cx, |l, cx| l.want_art(wanted, cx));
    }
    let ratio = shown_size(&shell.library, &items, shot, cx);

    // the page takes the colour at the bottom of its background picture
    let tint = game.art.hero.as_ref().and_then(|p| {
        if !shell.library.read(cx).tints.contains_key(p) {
            let p = p.clone();
            shell.library.update(cx, |l, cx| l.want_tint(p, cx));
        }
        shell.library.read(cx).tints.get(p).copied().flatten()
    });
    let ground = crate::tint::page(theme::island(), tint, theme::is_light());
    // scrolled past the background picture: the Play bar stays at the top
    let stuck = f32::from(shell.details_scroll.offset().y) < -crate::layout::hero_height(wide);
    let bar = |cx: &mut Context<Shell>, main: bool| {
        play_bar(
            &game,
            info.as_ref(),
            &state,
            Said {
                notice: notice.clone().filter(|_| main),
                early: early.clone(),
                waits: waits.clone(),
            },
            (shell.library.downgrade(), main.then_some(&shell.play_focus)),
            cx,
        )
        .into_any_element()
    };
    let news_cards = news_section(
        game.id,
        &news,
        columns.second,
        shell.library.downgrade(),
        cx,
    );
    let about_card = about(
        shell,
        game.id,
        store.as_ref().and_then(|d| d.as_ref()),
        shell.library.downgrade(),
        cx,
    );
    let details = store.as_ref().and_then(|d| d.as_ref());
    let links = links_line(links_of(&game, info.as_ref(), details), cx);
    let prices_card = prices_card(prices.as_ref());
    let top_bar = stuck.then(|| bar(cx, false));
    let main_bar = bar(cx, true);
    let failure = crate::play::failure(game.id).map(|why| {
        let verdict = verdict.as_ref().and_then(|v| v.as_ref());
        let proton = info
            .as_ref()
            .and_then(|i| through_proton(i, verdict.map(|v| v.native)));
        let next = (proton == Some(true) && ended_by_itself(&why)).then(|| {
            let reports = verdict.is_some_and(|v| v.protondb.is_some());
            let named = (format!("#{}", game.id), game.name.clone());
            after_failure(reports.then_some(named), cx)
        });
        didnt_start(game.id, why, next, shell.library.downgrade())
    });
    let lib = shell.library.downgrade();
    let media_card = media(
        &items,
        shot,
        ratio,
        lib.clone(),
        (game.id, shell.trailer.as_ref(), cx.entity().downgrade()),
        columns.lead,
    );
    let videos_come = matches!(videos, Some(None));
    let videos = crate::game_cards::videos_card(
        videos.as_ref(),
        (video_kind.as_deref(), "trailer"),
        columns.second,
        lib.clone(),
    );
    use crate::layout::Place::{First, Second};
    let details = store.as_ref().and_then(|d| d.as_ref());
    let second = columns.second;
    let cards: Vec<(crate::layout::Place, AnyElement)> = [
        shapes::arriving(
            "card-about",
            details_come,
            about_card.map(|c| c.into_any_element()),
            shapes::about,
        )
        .map(|c| (First, c)),
        shapes::arriving(
            "card-requirements",
            details_come,
            requirements(details).map(|c| c.into_any_element()),
            shapes::requirements,
        )
        .map(|c| (First, c)),
        shapes::arriving("card-videos", videos_come, videos, move || {
            shapes::videos(second)
        })
        .map(|c| (Second, c)),
        shapes::arriving(
            "card-news",
            news_come,
            news_cards.map(|c| c.into_any_element()),
            move || shapes::news(second),
        )
        .map(|c| (Second, c)),
        shapes::arriving(
            "card-reviews",
            reviews.first_come(),
            reviews_card(reviews, second, lib.clone()).map(|c| c.into_any_element()),
            shapes::reviews,
        )
        .map(|c| (Second, c)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let side: Vec<AnyElement> = [
        shapes::arriving(
            "card-verdict",
            matches!(verdict, Some(None)),
            verdict_card(
                verdict.as_ref(),
                (format!("#{}", game.id), game.name.clone()),
            ),
            shapes::verdict,
        ),
        Some(info_card(shell, &game, info.as_ref(), details, links).into_any_element()),
        // yours is there at once; the others' come
        Some(
            crate::game_cards::scores_card()
                .child(crate::your_rating::YourRating::new(
                    game.id,
                    game.rating,
                    lib.clone(),
                ))
                .children(shapes::arriving(
                    "card-scores",
                    matches!(critics, Some(None)),
                    crate::game_cards::scores(critics.as_ref(), details, cx),
                    shapes::score_rows,
                ))
                .into_any_element(),
        ),
        shapes::arriving(
            "card-players",
            matches!(players, Some(None)),
            crate::game_cards::players_card(players.as_ref(), recent_players, lib.clone()),
            shapes::players,
        ),
        shapes::arriving(
            "card-prices",
            matches!(prices, Some(None)),
            prices_card.map(|c| c.into_any_element()),
            shapes::prices,
        ),
        shapes::arriving(
            "card-dlc",
            dlc_come,
            crate::game_cards::dlc_card(shell.library.read(cx), game.id, lib.clone()),
            shapes::dlc,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let lead = columns.lead;
    let media_card = shapes::arriving(
        "card-media",
        details_come,
        media_card.map(|c| c.into_any_element()),
        move || shapes::media(lead),
    );
    area.bg(ground)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        // its own for each game: nothing of the last one's stays behind
                        .id(("details-body", game.id as u64))
                        .size_full()
                        .flex()
                        .flex_col()
                        // (`overflow_y_scrollbar` would keep a scroll of its own, and the Play bar never stick)
                        .overflow_y_scroll()
                        .track_scroll(&shell.details_scroll)
                        // whether the Play bar sticks changes as it scrolls
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .child(hero(
                                    &game,
                                    ground,
                                    wide,
                                    store
                                        .as_ref()
                                        .and_then(|d| d.as_ref())
                                        .and_then(|d| d.logo_spot.as_ref()),
                                ))
                                .child(main_bar)
                                .children(failure)
                                .when(matches!(state, State::Working("prepare", _)), |d| {
                                    d.child(first_start())
                                })
                                .children(
                                    leftover
                                        .map(|l| left_over(game.id, l, shell.library.downgrade())),
                                )
                                .child(div().px_4().pb_4().child(crate::layout::arrange(
                                    &columns, media_card, cards, side,
                                ))),
                        ),
                )
                .vertical_scrollbar(&shell.details_scroll),
        )
        .children(top_bar.map(|b| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .pt_3()
                .bg(ground)
                .border_b_1()
                .border_color(theme::edge())
                .child(b)
        }))
}

/// The top of the page: the game's wide art fading into the page, with its logo (or name) on it,
/// where the art leaves room for it (`spot`, as the game's maker placed it), else at the bottom
/// left.
pub(crate) fn hero(
    game: &Game,
    ground: Rgba,
    width: f32,
    spot: Option<&ludrift_core::LogoSpot>,
) -> impl IntoElement {
    hero_of(
        game.art.hero.as_deref(),
        game.art.logo.as_deref(),
        &game.name,
        ground,
        width,
        spot,
    )
}

/// The same from its parts: the art, the logo, the name (without a logo).
pub(crate) fn hero_of(
    art: Option<&str>,
    logo: Option<&str>,
    name: &str,
    ground: Rgba,
    width: f32,
    spot: Option<&ludrift_core::LogoSpot>,
) -> gpui_kit::Div {
    let background = match art {
        Some(path) => fade::picture("hero", Some(path.to_string()))
            .absolute()
            .inset_0()
            .rounded_t_2xl()
            .into_any_element(),
        None => div()
            .absolute()
            .inset_0()
            .rounded_t_2xl()
            .bg(linear_gradient(
                180.,
                linear_color_stop(theme::card(), 0.),
                linear_color_stop(theme::island(), 1.),
            ))
            .into_any_element(),
    };
    // the maker's spot and size: a share of the art's width and height. The art (Steam's
    // 3840×1240) fills the page's width, cut top and bottom to the banner's height
    let spot = spot.filter(|s| s.width_pct > 0. && s.height_pct > 0.);
    let banner = crate::layout::hero_height(width);
    let (high, wide) = match spot {
        Some(s) => {
            let art_height = (width / ART_RATIO).max(banner);
            (
                (s.height_pct / 100. * art_height).clamp(48., banner * 0.62),
                (s.width_pct / 100. * width).clamp(120., (width * 0.7).max(120.)),
            )
        }
        None => (110., 360.),
    };
    let words = div()
        .text_3xl()
        .font_weight(FontWeight::BOLD)
        .child(name.to_string());
    let title = match logo {
        // as wide as its shape asks at this height, a very wide one smaller
        Some(path) => fade::loose("logo", path.to_string(), words, move |i| {
            i.h(px(high)).max_w(px(wide)).object_fit(ObjectFit::Contain)
        })
        .into_any_element(),
        None => words.into_any_element(),
    };
    let place = div().absolute().inset_0().flex().px(px(24.)).child(title);
    let place = match spot.map(|s| s.pinned.as_str()) {
        Some("CenterCenter") => place.items_center().justify_center().pb(px(12.)),
        Some("UpperCenter") => place.items_start().justify_center().pt(px(24.)),
        Some("BottomCenter") => place.items_end().justify_center().pb(px(12.)),
        _ => place.items_end().justify_start().pb(px(12.)),
    };
    div()
        .relative()
        .w_full()
        .h(px(banner))
        .flex_none()
        .overflow_hidden()
        .child(background)
        // into the page, its colour
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_t_2xl()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(Rgba { a: 0., ..ground }, 0.35),
                    linear_color_stop(ground, 1.),
                )),
        )
        .child(place)
}

/// The shape of Steam's wide library art (3840×1240), which logo spots are measured on.
const ART_RATIO: f32 = 3840. / 1240.;

/// What the Play bar says besides its buttons.
struct Said {
    /// What came of the last thing asked for.
    notice: Option<String>,
    early: Option<Early>,
    /// When work on the game goes on, while it waits.
    waits: Option<String>,
}

/// Play, favourite, and how much it's been played.
fn play_bar(
    game: &Game,
    info: Option<&data::GameInfo>,
    state: &State,
    Said {
        notice,
        early,
        waits,
    }: Said,
    (library, play_focus): (WeakEntity<Library>, Option<&gpui_kit::FocusHandle>),
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let id = game.id;
    let ways = library
        .read_with(cx, |l, _| l.ways.get(&id).cloned())
        .ok()
        .flatten()
        .unwrap_or_default();
    let installed = game.installed;
    let own = info.and_then(|i| i.own.clone());
    // one of your own that nothing starts: its program is asked for
    let no_program = info.is_some_and(data::GameInfo::needs_program);
    let name = game.name.clone();
    let favorite = game.favorite;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let played: AnyElement = match state {
        State::Running(since, look) => {
            let words = crate::play::running_for(*since, *look, now);
            let line = controls::line("play-bar-played", words);
            let line = match look {
                Look::Fine => line,
                Look::Minimised => line.tip(t("pages-minimised-tip")),
                Look::Stuck => line.tip(t("pages-stuck-tip")),
                Look::Gone => line.tip(t("pages-gone-tip")),
            };
            line.text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(match look {
                    Look::Stuck | Look::Gone => theme::warning(),
                    _ => theme::accent(),
                })
                .into_any_element()
        }
        _ => played(game).into_any_element(),
    };
    let split_ways = installed && *state == State::Idle && ways.len() > 1;
    let main_bar = play_focus.is_some();
    let main = Main::of(state, installed, no_program);
    let play = controls::button("play")
        // where Enter in the games leads
        .when_some(play_focus, |b, f| b.track_focus(f))
        // Play invites; Stop doesn't
        .map(|b| match state {
            State::Running(..) => b.outline(),
            _ => b.primary(),
        })
        .large()
        .map(|b| match (main, state) {
            // (these two say it all in words)
            (Some(m @ (Main::ChooseProgram | Main::Continue)), _) => b.label(m.words()),
            (Some(m), _) => b.icon(m.icon()).label(m.words()),
            (None, State::Working(what, Some(f))) => b
                .label(format!(
                    "{} {}%",
                    crate::jobs::label(what),
                    (f * 100.).floor()
                ))
                .loading(true),
            (None, State::Working(what, None)) => b
                .label(format!("{}…", crate::jobs::label(what)))
                .loading(true),
            (None, State::Stopping) => b.label(t("pages-stopping")).loading(true),
            (None, State::Closing) => b.label(t("pages-closing")).loading(true),
            (None, _) => b.label(t("pages-starting")).loading(true),
        })
        .when(main == Some(Main::Continue), |b| {
            b.tooltip(t("pages-continue-hint"))
        })
        .when_some(waits, |b, why| b.tooltip(why))
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(main) = main {
                let program = own.as_ref().and_then(|o| o.program.clone());
                main.take((id, name.clone()), program, this, window, cx);
            }
        }));
    // the other ways to start it: the same button's other half
    let split = div()
        .flex()
        .flex_none()
        .child(play.when(split_ways, |b| b.rounded_r_none()))
        .when(split_ways, |d| {
            let (library, shell) = (library.clone(), cx.entity().downgrade());
            d.child(
                div()
                    .w(px(1.))
                    .h_8()
                    .bg(theme::accent())
                    .child(div().size_full().bg(Rgba {
                        a: 0.3,
                        ..theme::on_accent()
                    })),
            )
            .child(
                controls::button("ways")
                    .primary()
                    .large()
                    .w(px(28.))
                    .rounded_l_none()
                    .icon(IconName::ChevronDown)
                    .tooltip(t("pages-other-ways"))
                    .dropdown_menu(move |mut menu, _, _| {
                        for w in &ways {
                            let (library, way) = (library.clone(), w.id.clone());
                            menu = menu.item(
                                controls::menu_choice(w.name.clone(), w.default).on_click(
                                    move |_, _, cx| {
                                        let way = Some(way.clone());
                                        library.update(cx, |l, cx| l.launch_way(id, way, cx)).ok();
                                    },
                                ),
                            );
                        }
                        let shell = shell.clone();
                        menu.item(PopupMenuItem::separator()).item(
                            controls::menu_item(
                                Icon::new(Lucide::ListPlus),
                                t("pages-ways-to-start"),
                                false,
                            )
                            .on_click(move |_, _, cx| {
                                shell
                                    .update(cx, |s, cx| s.game_settings_at("general", cx))
                                    .ok();
                            }),
                        )
                    }),
            )
        });
    let bar = div()
        // (the bar that stays at the top is another one)
        .id(("play-bar", usize::from(main_bar)))
        .mx_4()
        .mb_4()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .p_2()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(split)
        .when_some(
            game.update
                .clone()
                .filter(|_| installed && *state == State::Idle),
            |d, version| {
                d.child(
                    controls::button("update")
                        .outline()
                        .large()
                        .label(t("pages-update"))
                        .tooltip(tf("pages-newer-version", &[("version", version.into())]))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.library.update(cx, |l, cx| l.update(id, cx));
                        })),
                )
            },
        )
        .children(early.map(|e| e.shown(id, cx)))
        .when(
            matches!(state, State::Working(what, _) if crate::jobs::Job::pausable(what)),
            |d| {
                d.child(
                    controls::button("pause")
                        .ghost()
                        .icon(IconName::Pause)
                        .tooltip(t("downloads-pause"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.library
                                .update(cx, |l, cx| l.in_line(id, "downloads.pause", cx));
                        })),
                )
            },
        )
        // a start can take minutes (Steam fetching an update): it can be called off
        // and so can work on its files
        .when(
            matches!(state, State::Starting | State::Working(..))
                && !matches!(state, State::Working("uninstall", _)),
            |d| {
                d.child(
                    controls::button("cancel")
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip(match state {
                            State::Starting => t("pages-dont-start"),
                            State::Working(what, _) => crate::jobs::Job::stop_hint(what),
                            _ => t("pages-stop"),
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.library.update(cx, |l, cx| l.cancel(id, cx));
                        })),
                )
            },
        )
        .child(
            controls::button("favorite")
                .ghost()
                .icon(if favorite {
                    IconName::StarFill
                } else {
                    IconName::Star
                })
                .tooltip(if favorite {
                    t("pages-unfavourite")
                } else {
                    t("pages-favourite")
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library
                        .update(cx, |l, cx| l.set_favorite(id, !favorite, cx));
                })),
        )
        .child(
            controls::button("game-settings")
                .ghost()
                .icon(IconName::Settings)
                .tooltip(t("pages-game-settings"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_game_settings();
                    cx.notify();
                })),
        )
        .child(game_menu::button(id, library, cx.entity().downgrade()))
        .child(div().flex_1().min_w_0().overflow_hidden().child(played))
        .children(notice.map(|n| {
            let fix = crate::goto::fix_button("notice-fix", &n);
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::line("notice", n)
                        .max_w(px(320.))
                        .text_sm()
                        .text_color(theme::text_soft()),
                )
                .children(fix)
        }));
    game_menu::around(bar, id, cx.entity().downgrade())
}

/// How long it was played and when last, for the Play bar: each figure under what it is.
fn played(game: &Game) -> gpui_kit::Div {
    let fact = |name: &'static str, value: String| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .text_xs()
                    .line_height(px(14.))
                    .text_color(theme::text_dim())
                    .child(name),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
    };
    let minutes = game.playtime_minutes;
    // (opened, but not for a minute yet: only when)
    let time = (minutes > 0).then(|| fact(t("pages-time-played"), data::duration(minutes)));
    let last = game
        .last_played
        .map(|at| fact(t("pages-last-played"), data::day(at)));
    let never = (time.is_none() && last.is_none()).then(|| {
        div()
            .text_sm()
            .text_color(theme::text_dim())
            .child(data::playtime(0))
    });
    div()
        .flex()
        .gap_5()
        .children(time)
        .children(last)
        .children(never)
}

/// A version that can be downloaded before its release, in the Play bar.
#[derive(Clone, Debug, PartialEq)]
enum Early {
    /// It can be: its number.
    Offered(String),
    /// It's being downloaded, or waits: what the bar says.
    Coming(String),
}

impl Early {
    fn of(job: Option<&Job>, next: Option<data::Next>, game: &Game) -> Option<Early> {
        if let Some(j) = job {
            let doing = crate::jobs::label(j.doing());
            let far = (j.total > 0).then(|| format!(" {}%", (j.fraction() * 100.).floor()));
            let version = next.map(|n| n.version).unwrap_or_default();
            let words = format!("{version} {doing}{}", far.unwrap_or_default());
            return Some(Early::Coming(words.trim().into()));
        }
        // the one that's out comes first
        let next = next.filter(|n| !n.ready && game.installed && game.update.is_none())?;
        Some(Early::Offered(next.version))
    }

    fn shown(self, id: i64, cx: &mut Context<Shell>) -> gpui_kit::AnyElement {
        match self {
            Early::Offered(version) => controls::button("get-ahead")
                .outline()
                .large()
                .label(tf("pages-ahead", &[("version", version.into())]))
                .tooltip(t("pages-ahead-hint"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library.update(cx, |l, cx| l.get_ahead(id, cx));
                }))
                .into_any_element(),
            Early::Coming(words) => div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .text_sm()
                .text_color(theme::text_soft())
                .child(help::hover(
                    div().id("ahead").child(words),
                    t("pages-ahead-coming-hint"),
                ))
                .child(
                    controls::button("stop-ahead")
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip(t("jobs-stop"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.library.update(cx, |l, cx| l.stop_work(id, false, cx));
                        })),
                )
                .into_any_element(),
        }
    }
}

/// A line about the game under its Play bar.
fn under_bar(edge: Rgba) -> gpui_kit::Div {
    div()
        .mx_4()
        .mb_4()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(edge)
}

/// What a stopped install left, under the Play bar of a game that isn't installed: Install goes on
/// from it, or it's deleted (the window asks first).
fn left_over(id: i64, left: data::Leftover, library: WeakEntity<Library>) -> impl IntoElement {
    let folder = left.folder.clone();
    under_bar(theme::edge())
        .child(div().flex_1().min_w_0().text_sm().child(tf(
            "pages-left-over",
            &[("size", data::size(left.bytes).into())],
        )))
        .child(
            controls::button("open-left-over")
                .ghost()
                .small()
                .label(t("pages-left-over-open"))
                .tooltip(left.folder)
                .on_click(move |_, _, _| open(&folder)),
        )
        .child(
            controls::button("discard")
                .ghost()
                .small()
                .label(t("pages-left-over-delete"))
                .on_click(move |_, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            l.confirm_discard = Some(id);
                            cx.notify();
                        })
                        .ok();
                }),
        )
}

/// Why the game's last start failed, under its Play bar, until it's started again or closed.
/// `next`: what to look at then, where the message doesn't say it.
fn didnt_start(
    id: i64,
    why: String,
    next: Option<gpui_kit::Div>,
    library: WeakEntity<Library>,
) -> impl IntoElement {
    let (report, close) = (library.clone(), library);
    let fix = crate::goto::fix_button("failure-fix", &why);
    let next = next.filter(|_| fix.is_none());
    under_bar(theme::danger())
        .child(
            Icon::new(Lucide::TriangleAlert)
                .small()
                .flex_none()
                .text_color(theme::danger()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .text_sm()
                .child(tf("pages-didnt-start", &[("why", why.into())]))
                .children(next),
        )
        .children(fix)
        .child(
            controls::button("copy-report")
                .ghost()
                .small()
                .label(t("pages-copy-report"))
                .tooltip(t("pages-copy-report-hint"))
                .on_click(move |_, _, cx| {
                    report.update(cx, |l, cx| l.copy_report(id, cx)).ok();
                }),
        )
        .child(
            controls::button("close-failure")
                .ghost()
                .small()
                .icon(IconName::Close)
                .tooltip(t("pages-close"))
                .on_click(move |_, _, cx| {
                    close
                        .update(cx, |_, cx| {
                            crate::play::forget_failure(id);
                            cx.notify();
                        })
                        .ok();
                }),
        )
}

/// Whether a game's copy runs through Proton: a Windows game (one of your own: by its program, as
/// the engine tells them, `umu::is_windows_program`). `None`: not known yet.
fn through_proton(info: &data::GameInfo, native: Option<bool>) -> Option<bool> {
    let copy = info.played_copy()?;
    match copy.store.as_str() {
        "custom" => {
            let program = info.own.as_ref()?.program.as_ref()?;
            let kind = program.extension()?.to_str()?.to_ascii_lowercase();
            Some(["exe", "msi", "bat", "lnk"].contains(&kind.as_str()))
        }
        _ => native.map(|native| !native),
    }
}

/// Whether the game was started and ended by itself, by the engine's words (`runs::failure`). Else
/// something kept it from starting, and `why` says what.
fn ended_by_itself(why: &str) -> bool {
    why.starts_with("It crashed after") || why.starts_with("It closed after")
}

/// What to look at when a Windows game didn't start: its Proton build, and what other players
/// changed (`reports`: ProtonDB has some; the game as the engine names it, and its name).
fn after_failure(reports: Option<(String, String)>, cx: &mut Context<Shell>) -> gpui_kit::Div {
    let link = |id: &'static str, words: &'static str| {
        div()
            .id(id)
            .text_color(theme::accent())
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(words)
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .text_color(theme::text_soft())
        .child(t("pages-didnt-start-next"))
        .child(
            link("failure-build", t("pages-didnt-start-build"))
                .on_click(cx.listener(|this, _, _, cx| this.game_settings_at("compat", cx))),
        )
        .when(reports.is_some(), |d| {
            d.child(div().text_color(theme::text_dim()).child("·"))
        })
        .children(reports.map(|(game, name)| {
            link("failure-reports", t("pages-didnt-start-reports")).on_click(
                move |_, window, cx| {
                    crate::proton::open(game.clone(), name.clone(), window, cx);
                },
            )
        }))
}

/// The game's Windows folder is made: what the button's "Preparing…" is about, under the Play bar.
fn first_start() -> impl IntoElement {
    under_bar(theme::edge())
        .child(
            Icon::new(IconName::Info)
                .small()
                .flex_none()
                .text_color(theme::accent()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(theme::text_soft())
                .child(t("pages-first-start")),
        )
}

/// Opens a folder or a web page with the desktop's default program.
pub fn open(target: &str) {
    std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok();
}

/// One thing in the Media card: a trailer or a screenshot.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaItem {
    /// A trailer (its index in the store's list), shown by its picture until it plays.
    Video {
        index: usize,
        name: String,
        thumbnail: Option<String>,
        /// Where a browser plays it, when it can.
        page: Option<String>,
    },
    Picture(String),
}

impl MediaItem {
    /// The picture that stands for it.
    pub fn picture(&self) -> Option<&String> {
        match self {
            MediaItem::Video { thumbnail, .. } => thumbnail.as_ref(),
            MediaItem::Picture(p) => Some(p),
        }
    }

    /// Which of the game's trailers it is.
    pub fn trailer(&self) -> Option<usize> {
        match self {
            MediaItem::Video { index, .. } => Some(*index),
            MediaItem::Picture(_) => None,
        }
    }
}

/// A game's media, as the store's page has them: trailers first, then screenshots.
pub fn media_items(d: &GameDetails) -> Vec<MediaItem> {
    d.trailers
        .iter()
        .enumerate()
        .map(|(index, t)| MediaItem::Video {
            index,
            name: t.name.clone(),
            thumbnail: t.thumbnail.clone(),
            page: t.youtube.clone().or_else(|| t.mp4.clone()),
        })
        .chain(
            d.screenshots
                .iter()
                .take(data::MAX_SHOTS)
                .cloned()
                .map(MediaItem::Picture),
        )
        .collect()
}

/// The round play mark on a trailer's picture.
fn play_mark(size: f32) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(px(size))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(Rgba {
                    a: 0.65,
                    ..gpui_kit::rgb(0x000000)
                })
                .child(
                    Icon::new(IconName::Play)
                        .size(px(size * 0.45))
                        .text_color(gpui_kit::rgb(0xffffff)),
                ),
        )
}

/// What a trailer waits for, or why it can't play, over its picture; with its page to open.
fn over_picture(text: impl Into<SharedString>, page: Option<String>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .px_6()
        .bg(Rgba {
            a: 0.7,
            ..gpui_kit::rgb(0x000000)
        })
        .text_sm()
        .text_center()
        .text_color(gpui_kit::rgb(0xffffff))
        .child(text.into())
        .children(page.map(|page| {
            controls::button("media-youtube")
                .small()
                .icon(Icon::new(Lucide::ExternalLink))
                .label(t("watch-on-youtube"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    open(&page);
                })
        }))
}

/// How the media lays out in `room` (the card's inner width) with `count` items: the shown one
/// `high` tall (16:9), and beside it `columns` columns of two thumbnails, as many as the width
/// takes at a height that stays modest. `None`: too narrow; the shown one goes over a row of
/// thumbnails.
pub(crate) fn mosaic(room: f32, count: usize) -> Option<(f32, usize)> {
    const GAP: f32 = 8.;
    // never taller than this, whatever the width
    const MOST: f32 = 400.;
    const LEAST: f32 = 200.;
    // with c columns of 16:9 thumbnails, two to a column, filling the width exactly:
    // room = high·16/9 + c·((high − gap)/2·16/9 + gap)
    let fits = |c: usize| {
        let c = c as f32;
        (9. * room - c * GAP) / (16. + 8. * c)
    };
    if count < 2 || fits(1) < LEAST {
        return None;
    }
    // no more columns than there are items for
    let most_columns = count.div_ceil(2);
    let columns = (1..=most_columns)
        .find(|&c| fits(c) <= MOST)
        .unwrap_or(most_columns);
    Some((fits(columns).min(MOST).floor(), columns))
}

/// Which items the thumbnails show in `slots`: the page with the shown one, and when more come
/// after it, a last tile with the next one that counts them (its index). Pages are always full:
/// the last ends with the last item.
fn media_page(shown: usize, count: usize, slots: usize) -> (std::ops::Range<usize>, Option<usize>) {
    if count <= slots {
        return (0..count, None);
    }
    // the last slot is the "more" tile
    let per = (slots - 1).max(1);
    let start = shown / per * per;
    if count - start <= slots {
        return (count - slots..count, None);
    }
    (start..start + per, Some(start + per))
}

/// The size of the media item that's shown, once it's known.
pub(crate) fn shown_size(
    library: &gpui_kit::Entity<Library>,
    items: &[MediaItem],
    shown: usize,
    cx: &mut App,
) -> Option<(u32, u32)> {
    let path = items
        .get(shown.min(items.len().saturating_sub(1)))?
        .picture()?
        .clone();
    if path.starts_with("https://") {
        return crate::remote::picture(&path, cx)?.size;
    }
    if !library.read(cx).sizes.contains_key(&path) {
        library.update(cx, |l, cx| l.want_size(path.clone(), cx));
    }
    library.read(cx).sizes.get(&path).copied().flatten()
}

/// Media: trailers and screenshots. On most widths, the shown one beside a grid of thumbnails, no
/// taller than about 440 pixels however wide the page is; on narrow ones, the shown one (in its
/// own shape) over a row of thumbnails. It moves on by itself (`Library::tick_media`); a picture
/// opens over the window. `width`: the card's.
pub(crate) fn media(
    items: &[MediaItem],
    shown: usize,
    size: Option<(u32, u32)>,
    library: WeakEntity<Library>,
    (game, trailer, shell): (i64, Option<&crate::shell::Trailer>, WeakEntity<Shell>),
    width: f32,
) -> Option<gpui_kit::Div> {
    if items.is_empty() {
        return None;
    }
    let count = items.len();
    let shown = shown.min(count - 1);
    // the card's padding and border
    let room = width - 34.;
    let layout = mosaic(room, count);
    // the trailer playing here, when it's this item's
    let playing = trailer.filter(|t| t.game == game && t.item == shown);
    // the menu of one of them
    let menu = |i: usize, item: &MediaItem| {
        let (item, library, shell) = (item.clone(), library.clone(), shell.clone());
        move |menu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let models = (library.clone(), shell.clone());
            page_menus::media(menu, (game, i, &item), false, models)
        }
    };
    let thumb = |i: usize, item: &MediaItem, (w, h): (f32, f32), more: Option<usize>| {
        let library = library.clone();
        let name = match item {
            MediaItem::Video { name, .. } => Some(name.clone()),
            MediaItem::Picture(_) => None,
        };
        let tile = div()
            .id(ElementId::from(("shot", i as u64)))
            .when_some(name.filter(|_| more.is_none()), help::hover)
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .border_2()
            .border_color(if i == shown {
                theme::accent()
            } else {
                Rgba {
                    a: 0.,
                    ..theme::accent()
                }
            })
            .cursor_pointer()
            .when(i != shown, |d| d.opacity(0.75).hover(|s| s.opacity(1.)))
            .child(match item.picture() {
                Some(p) => fade::picture("thumb", Some(p.clone()))
                    .rounded(px(4.))
                    .into_any_element(),
                None => div().size_full().bg(theme::control()).into_any_element(),
            })
            // (not under how many more there are)
            .when(
                matches!(item, MediaItem::Video { .. }) && more.is_none(),
                |d| d.child(play_mark(if h > 90. { 32. } else { 24. })),
            )
            // more after this page: how many, and a click goes on to them
            .children(more.map(|n| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(Rgba {
                        a: 0.6,
                        ..gpui_kit::rgb(0x000000)
                    })
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui_kit::rgb(0xffffff))
                    .child(format!("+{n}"))
            }))
            .on_click(move |_, _, cx| {
                library.update(cx, |l, cx| l.show_media(i, cx)).ok();
            });
        menus::context(tile, menu(i, item))
    };
    let item = &items[shown];
    let of_shown = menu(shown, item);
    let (hover, open, prev, next) = (
        library.clone(),
        library.clone(),
        library.clone(),
        library.clone(),
    );
    let arrow = |id: &'static str, icon: IconName, left: bool, lib: WeakEntity<Library>| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .when(left, |d| d.left(px(8.)))
            .when(!left, |d| d.right(px(8.)))
            .flex()
            .items_center()
            .invisible()
            .group_hover("media-main", |s| s.visible())
            .child(
                controls::button(id)
                    .icon(icon)
                    .tooltip(match left {
                        true => t("pages-previous"),
                        false => t("pages-next"),
                    })
                    .on_click(move |_, _, cx| {
                        // the arrow's alone: the picture under it would open it or play it
                        cx.stop_propagation();
                        lib.update(cx, |l, cx| {
                            let to = if left {
                                l.screenshot + count - 1
                            } else {
                                l.screenshot + 1
                            };
                            l.show_media(to, cx)
                        })
                        .ok();
                    }),
            )
    };
    // one place for all of them: each fades into the next
    let still = |item: &MediaItem| {
        item.picture().map(|p| {
            fade::picture("media-shown", Some(p.clone()))
                .fit(ObjectFit::Contain)
                .rounded_lg()
        })
    };
    let player = shell.clone();
    let main = div()
        .id("media-main")
        .group("media-main")
        .relative()
        .rounded_lg()
        .overflow_hidden()
        .bg(gpui_kit::rgb(0x000000))
        .on_hover(move |on: &bool, _, cx| {
            let on = *on;
            hover.update(cx, |l, _| l.media_hover = on).ok();
        })
        .map(|d| match (item, playing) {
            (_, Some(playing)) => match &playing.state {
                // the trailer, playing in place: its own clicks and controls
                watch::State::Playing { view, .. } => d.child(view.clone()),
                // YouTube's: what to play for it is asked first
                watch::State::Asking => d
                    .children(still(item))
                    .child(over_picture(t("watch-asking"), None)),
                // (a click tries again)
                watch::State::Failed(why) => d
                    .children(still(item))
                    .child(over_picture(why.clone(), playing.youtube.clone()))
                    .when_some(item.trailer(), |d, index| {
                        d.cursor_pointer().on_click(move |_, _, cx| {
                            player
                                .update(cx, |s, cx| s.play_trailer(game, shown, index, cx))
                                .ok();
                        })
                    }),
            },
            // a trailer's picture: a click plays it here
            (MediaItem::Video { index, .. }, None) => {
                let index = *index;
                d.children(still(item))
                    .child(play_mark(64.))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        player
                            .update(cx, |s, cx| s.play_trailer(game, shown, index, cx))
                            .ok();
                    })
            }
            // a picture: a click shows it over the window
            (MediaItem::Picture(_), None) => {
                d.children(still(item))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        open.update(cx, |l, cx| {
                            l.lightbox = Some(shown);
                            cx.notify();
                        })
                        .ok();
                    })
            }
        })
        .when(count > 1, |d| {
            d.child(arrow("media-prev", IconName::ChevronLeft, true, prev))
                .child(arrow("media-next", IconName::ChevronRight, false, next))
        })
        .when(count > 1 && playing.is_none(), |d| {
            d.child(
                div()
                    .absolute()
                    .right(px(10.))
                    .bottom(px(10.))
                    .px_2()
                    .rounded_full()
                    .bg(Rgba {
                        a: 0.6,
                        ..gpui_kit::rgb(0x000000)
                    })
                    .text_xs()
                    .text_color(gpui_kit::rgb(0xffffff))
                    .child(format!("{} / {count}", shown + 1)),
            )
        });
    let main = menus::context(main, of_shown);
    let body = match layout {
        // the shown one beside its page of thumbnails, two to a column
        Some((high, columns)) => {
            const GAP: f32 = 8.;
            let wide = high * 16. / 9.;
            let slots = columns * 2;
            let (page, next) = media_page(shown, count, slots);
            let rest = (room - wide - GAP).max(0.);
            let tile_w = ((rest - GAP * (columns as f32 - 1.)) / columns as f32)
                .min((high - GAP) / 2. * 16. / 9.)
                .floor();
            let tile_h = ((high - GAP) / 2.).floor();
            let tiles: Vec<_> = page
                .map(|i| thumb(i, &items[i], (tile_w, tile_h), None))
                .chain(next.map(|i| thumb(i, &items[i], (tile_w, tile_h), Some(count - i))))
                .collect();
            div()
                .flex()
                .justify_center()
                .gap(px(GAP))
                .child(main.w(px(wide)).h(px(high)).flex_none())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_wrap()
                        .h(px(high))
                        .gap(px(GAP))
                        .children(tiles),
                )
        }
        // one alone, no larger than it would be beside thumbnails
        None if count == 1 => {
            let high = (room * 9. / 16.).min(400.);
            div()
                .flex()
                .justify_center()
                .child(main.w(px(high * 16. / 9.)).h(px(high)))
        }
        // narrow: the shown one in its own shape (a sensible frame for very tall or wide ones; a
        // trailer takes its own), over a row of thumbnails
        None => {
            let ratio = playing
                .and_then(|t| t.ratio)
                .or_else(|| {
                    size.filter(|(w, h)| *w > 0 && *h > 0)
                        .map(|(w, h)| w as f32 / h as f32)
                })
                .map_or(16. / 9., |r| r.clamp(1.0, 2.4));
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(main.w_full().aspect_ratio(ratio))
                .child(
                    div()
                        .id("shots")
                        .flex()
                        .gap_2()
                        .overflow_x_scroll()
                        .children(
                            items
                                .iter()
                                .enumerate()
                                .map(|(i, item)| thumb(i, item, (112., 63.), None)),
                        ),
                )
        }
    };
    Some(card(t("pages-media")).child(body))
}

/// The selected game's media item over the whole window: ← → move, Esc or a click outside closes.
pub fn lightbox(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let library = shell.library.read(cx);
    let shown = library.lightbox?;
    let id = library.current()?;
    let items = library
        .details
        .get(&id)
        .and_then(|d| d.as_ref())
        .map(media_items)
        .unwrap_or_default();
    let item = items.get(shown)?.clone();
    let count = items.len();
    let trailer = item.trailer();
    let of_picture = {
        let (item, models) = (
            item.clone(),
            (shell.library.downgrade(), cx.entity().downgrade()),
        );
        move |menu, _: &mut Window, _: &mut Context<PopupMenu>| {
            page_menus::media(menu, (id, shown, &item), true, models.clone())
        }
    };
    let name = library.current_name().unwrap_or_default();
    let step = |forward: bool| {
        move |this: &mut Shell,
              _: &gpui_kit::ClickEvent,
              _: &mut Window,
              cx: &mut Context<Shell>| {
            // the arrow's alone: the dark around the picture would close it
            cx.stop_propagation();
            this.library.update(cx, |l, cx| {
                let to = if forward {
                    shown + 1
                } else {
                    shown + count - 1
                };
                l.show_media(to, cx);
            })
        }
    };
    let close = |this: &mut Shell, cx: &mut Context<Shell>| {
        this.library.update(cx, |l, cx| {
            l.lightbox = None;
            cx.notify();
        })
    };
    Some(
        div()
            .id("lightbox")
            .track_focus(&shell.lightbox_focus)
            .on_key_down(cx.listener(move |this, e: &gpui_kit::KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => close(this, cx),
                    "left" => this
                        .library
                        .update(cx, |l, cx| l.show_media(l.screenshot + count - 1, cx)),
                    "right" => this
                        .library
                        .update(cx, |l, cx| l.show_media(l.screenshot + 1, cx)),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(Rgba {
                a: 0.92,
                ..gpui_kit::rgb(0x000000)
            })
            .text_color(gpui_kit::rgb(0xffffff))
            .occlude()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| close(this, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(
                        controls::line("name", name)
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(gpui_kit::rgb(0xb0b0b0))
                            .child(format!("{} / {count}", shown + 1)),
                    )
                    .child(div().flex_1())
                    .child(
                        controls::button("lightbox-close")
                            .ghost()
                            // (white in the light theme too: it's over black)
                            .icon(Icon::new(Lucide::X).text_color(gpui_kit::rgb(0xffffff)))
                            .tooltip(t("pages-close-key"))
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .pb_6()
                    .child(
                        div()
                            .w(px(72.))
                            .flex()
                            .justify_center()
                            .when(count > 1, |d| {
                                d.child(
                                    controls::button("lightbox-prev")
                                        .ghost()
                                        .large()
                                        .icon(
                                            Icon::new(IconName::ChevronLeft)
                                                .text_color(gpui_kit::rgb(0xffffff)),
                                        )
                                        .tooltip(t("pages-previous-key"))
                                        .on_click(cx.listener(step(false))),
                                )
                            }),
                    )
                    .child(menus::context(
                        div()
                            .id("lightbox-picture")
                            .relative()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            // a click on the picture keeps it open; on a trailer's, plays it
                            // in the page
                            .map(|d| match trailer {
                                Some(_) => d.cursor_pointer(),
                                None => d.cursor_default(),
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(index) = trailer {
                                    close(this, cx);
                                    this.play_trailer(id, shown, index, cx);
                                }
                            }))
                            .children(item.picture().map(|p| {
                                fade::picture("lightbox-shown", Some(p.clone()))
                                    .fit(ObjectFit::Contain)
                                    .plain()
                            }))
                            .when(matches!(item, MediaItem::Video { .. }), |d| {
                                d.child(play_mark(80.))
                            }),
                        of_picture,
                    ))
                    .child(
                        div()
                            .w(px(72.))
                            .flex()
                            .justify_center()
                            .when(count > 1, |d| {
                                d.child(
                                    controls::button("lightbox-next")
                                        .ghost()
                                        .large()
                                        .icon(
                                            Icon::new(IconName::ChevronRight)
                                                .text_color(gpui_kit::rgb(0xffffff)),
                                        )
                                        .tooltip(t("pages-next-key"))
                                        .on_click(cx.listener(step(true))),
                                )
                            }),
                    ),
            )
            .into_any_element(),
    )
}

/// Which posts a news filter keeps: "steam" (the game's own announcements on Steam), "all", or
/// one site's name.
fn news_kept(n: &ludrift_core::News, filter: &str) -> bool {
    match filter {
        "all" => true,
        "steam" => n.official,
        site => !n.official && n.source == site,
    }
}

/// The filter a game's news start with: Steam's own posts when there are some, else all.
pub fn news_first(news: &[ludrift_core::News]) -> &'static str {
    if news.iter().any(|n| n.official) {
        "steam"
    } else {
        "all"
    }
}

/// How many news cards show before "More".
const NEWS_FIRST: usize = 6;
/// The shape of a news card's picture. The same for all: the cards don't move once theirs is here.
const NEWS_PICTURE: f32 = 16. / 9.;
/// A news card's narrowest width; the cards stand in as many columns as fit.
const NEWS_CARD_MIN: f32 = 220.;

/// News: cards with the post's picture, its title and the start of it, in columns (each card goes
/// under the shortest). Filters: Steam's own posts (first, when there are some), each site, all. A
/// card opens the whole post over the window.
pub(crate) fn news_section(
    game: i64,
    news: &[ludrift_core::News],
    width: f32,
    library: WeakEntity<Library>,
    cx: &mut Context<Shell>,
) -> Option<gpui_kit::Div> {
    if news.is_empty() {
        return None;
    }
    let (filter, all) = library
        .upgrade()
        .map(|l| {
            let l = l.read(cx);
            (
                l.news_filter.get(&game).cloned(),
                l.news_all.contains(&game),
            )
        })
        .unwrap_or_default();
    let filter = filter.unwrap_or_else(|| news_first(news).to_string());

    // the filters: Steam, each site (most posts first), all
    let official = news.iter().filter(|n| n.official).count();
    let mut sites: Vec<(String, usize)> = Vec::new();
    for n in news.iter().filter(|n| !n.official) {
        match sites.iter_mut().find(|(s, _)| *s == n.source) {
            Some((_, c)) => *c += 1,
            None => sites.push((n.source.clone(), 1)),
        }
    }
    sites.sort_by_key(|s| std::cmp::Reverse(s.1));
    let mut choices: Vec<(String, String)> = Vec::new();
    if official > 0 {
        choices.push((
            "steam".into(),
            tf("pages-news-steam", &[("count", official.into())]),
        ));
    }
    for (site, count) in sites.iter().take(5) {
        choices.push((site.clone(), format!("{site} {count}")));
    }
    if choices.len() > 1 {
        choices.push((
            "all".into(),
            tf("pages-news-all", &[("count", news.len().into())]),
        ));
    }
    let chips = choices.into_iter().enumerate().map(|(i, (key, label))| {
        let on = key == filter;
        let library = library.clone();
        div()
            .id(("news-filter", i))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(2.))
            .rounded_full()
            .border_1()
            .text_xs()
            .cursor_pointer()
            .border_color(if on { theme::accent() } else { theme::edge() })
            .text_color(if on {
                theme::accent()
            } else {
                theme::text_dim()
            })
            .hover(|s| s.bg(theme::hover()))
            .when(key == "steam", |d| {
                d.child(Icon::new(Lucide::BadgeCheck).size(px(12.)))
            })
            .child(label)
            .on_click(move |_, _, cx| {
                library
                    .update(cx, |l, cx| {
                        l.news_filter.insert(game, key.clone());
                        l.news_all.remove(&game);
                        cx.notify();
                    })
                    .ok();
            })
    });

    let kept: Vec<(usize, &ludrift_core::News)> = news
        .iter()
        .enumerate()
        .filter(|(_, n)| news_kept(n, &filter))
        .collect();
    let count = kept.len();
    let shown = if all { count } else { NEWS_FIRST.min(count) };

    // columns: each card under the shortest one (by its likely height)
    let gap = 12.;
    let columns = (((width + gap) / (NEWS_CARD_MIN + gap)).floor() as usize).clamp(1, 3);
    let column_width = (width - gap * (columns as f32 - 1.)) / columns as f32;
    let mut stacks: Vec<(f32, Vec<AnyElement>)> = (0..columns).map(|_| (0., Vec::new())).collect();
    for (index, n) in kept.into_iter().take(shown) {
        let height = news_height(n, column_width);
        let card = news_tile(index, n, library.clone());
        let shortest = stacks
            .iter_mut()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("one column at least");
        shortest.0 += height + gap;
        shortest.1.push(card);
    }
    let more = (count > shown || (all && count > NEWS_FIRST)).then(|| {
        let library = library.clone();
        controls::button("news-more")
            .ghost()
            .small()
            .label(if all {
                t("pages-news-fewer").to_string()
            } else {
                tf("pages-news-more", &[("count", (count - shown).into())])
            })
            .on_click(move |_, _, cx| {
                library
                    .update(cx, |l, cx| {
                        if !l.news_all.remove(&game) {
                            l.news_all.insert(game);
                        }
                        cx.notify();
                    })
                    .ok();
            })
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(Lucide::Newspaper)
                                    .size(px(16.))
                                    .text_color(theme::accent()),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("pages-news")),
                            ),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().children(chips)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(gap))
                    .children(stacks.into_iter().map(|(_, cards)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(gap))
                            .children(cards)
                    })),
            )
            .children(more.map(|b| div().flex().justify_center().child(b))),
    )
}

/// About how tall a news card stands in a column (to put the next card under the shortest).
fn news_height(n: &ludrift_core::News, width: f32) -> f32 {
    let lines = |chars: usize, px_per_char: f32, most: f32| {
        ((chars as f32 * px_per_char) / (width - 28.).max(40.))
            .ceil()
            .min(most)
    };
    let picture = if n.image.is_some() {
        width / NEWS_PICTURE
    } else {
        0.
    };
    let title = lines(n.title.chars().count(), 8.5, 3.) * 22.;
    let summary = if n.summary.is_empty() {
        0.
    } else {
        lines(n.summary.chars().count(), 6.5, 3.) * 17.
    };
    picture + title + summary + 76.
}

/// One news card: its picture, who posted it and when, its title, the start of it, Read more.
fn news_tile(index: usize, n: &ludrift_core::News, library: WeakEntity<Library>) -> AnyElement {
    let date = n.date.map(data::date);
    let has_body = !n.body.is_empty();
    let url = n.url.clone();
    let reader = library.clone();
    let read = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        if has_body {
            reader
                .update(cx, |l, cx| {
                    l.reading = Some(index);
                    cx.notify();
                })
                .ok();
        } else {
            open(&url);
        }
    };
    let who = news_who(n);
    let post = n.clone();
    let card = div()
        .id(("news-card", index))
        .flex()
        .flex_col()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .cursor_pointer()
        .hover(|s| s.border_color(theme::accent()))
        .on_click(read)
        .when_some(n.image.clone(), |d, image| {
            d.child(
                div()
                    .w_full()
                    .aspect_ratio(NEWS_PICTURE)
                    .child(fade::picture("picture", Some(image)).rounded_t_xl()),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .px_3p5()
                .pt_3()
                .pb_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(who)
                        .children(date.map(|d| div().flex_none().child(format!("· {d}")))),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(relative(1.3))
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(n.title.clone()),
                )
                .when(!n.summary.is_empty(), |d| {
                    d.child(
                        div()
                            .text_xs()
                            .line_height(relative(1.45))
                            .text_color(theme::text_soft())
                            .line_clamp(3)
                            .text_ellipsis()
                            .child(n.summary.clone()),
                    )
                })
                .child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::accent())
                        .child(if has_body {
                            t("pages-news-read")
                        } else {
                            t("pages-news-open")
                        })
                        .child(
                            Icon::new(if has_body {
                                IconName::ArrowRight
                            } else {
                                IconName::ExternalLink
                            })
                            .size(px(12.)),
                        ),
                ),
        );
    menus::context(card, move |menu, _, _| {
        page_menus::post(menu, (index, &post), library.clone())
    })
    .into_any_element()
}

/// Who posted: Steam's mark for the game's own posts, else the site's name.
fn news_who(n: &ludrift_core::News) -> gpui_kit::Div {
    let d = div().flex().items_center().gap_1().min_w_0();
    if n.official {
        d.text_color(theme::accent())
            .child(Icon::new(Lucide::BadgeCheck).size(px(12.)))
            .child(t("pages-news-from-steam"))
    } else {
        d.child(controls::line("source", n.source.clone()))
    }
}

/// A news post, whole, over the window: its picture, title and words; the site's page a click
/// away.
pub fn news_reader(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let library = shell.library.read(cx);
    let index = library.reading?;
    let id = library.current()?;
    let n = library.news.get(&id)?.get(index)?.clone();
    let close = |this: &mut Shell, cx: &mut Context<Shell>| {
        this.library.update(cx, |l, cx| {
            l.reading = None;
            cx.notify();
        })
    };
    // the post's picture on top, unless its words show it anyway
    let shown_below = n
        .image
        .as_ref()
        .is_some_and(|i| crate::rich::pictures(&n.body).any(|p| p == i));
    let top = n.image.clone().filter(|_| !shown_below);
    let ratio = top
        .as_deref()
        .and_then(|u| crate::remote::known(u, cx))
        .and_then(|p| p.ratio())
        .unwrap_or(16. / 9.);
    let body = crate::rich::render(
        "news-body",
        &n.body,
        &mut |i, block, cx| clip_of(shell, "news-clip", i, block, cx),
        cx,
    );
    let url = n.url.clone();
    let date = n.date.map(data::date);
    Some(
        div()
            .id("news-reader")
            .track_focus(&shell.lightbox_focus)
            .on_key_down(cx.listener(move |this, e: &gpui_kit::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    close(this, cx);
                    cx.stop_propagation();
                }
            }))
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .py_6()
            .bg(Rgba {
                a: 0.72,
                ..gpui_kit::rgb(0x000000)
            })
            .occlude()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| close(this, cx)))
            .child(
                div()
                    .id("news-reader-panel")
                    .w(px(760.))
                    .max_w(relative(0.92))
                    .h_full()
                    .flex()
                    .flex_col()
                    .rounded_xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg()
                    .cursor_default()
                    // a click inside keeps it open
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(theme::edge())
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(news_who(&n))
                            .children(date.map(|d| div().flex_none().child(format!("· {d}"))))
                            .child(div().flex_1())
                            .child(
                                controls::button("news-reader-site")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .label(t("pages-news-site"))
                                    .on_click(move |_, _, _| open(&url)),
                            )
                            .child(
                                controls::button("news-reader-close")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(Lucide::X))
                                    .tooltip(t("pages-close-key"))
                                    .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                            ),
                    )
                    .child(
                        div()
                            .id(("news-reader-body", index))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .px_6()
                                    .pt_5()
                                    .pb_8()
                                    .children(top.map(|url| {
                                        div()
                                            .w_full()
                                            .aspect_ratio(ratio)
                                            .child(fade::picture("picture", Some(url)).rounded_lg())
                                    }))
                                    .child(
                                        div()
                                            .pt_1()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .line_height(relative(1.2))
                                            .child(n.title.clone()),
                                    )
                                    .children(body),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

/// A filter that's on or off ("Played 10+ h"): on, it's ticked.
fn pill(
    id: &'static str,
    label: String,
    on: bool,
    library: WeakEntity<Library>,
    change: impl Fn(&mut ludrift_core::ReviewQuery) + 'static,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .border_color(if on { theme::accent() } else { theme::edge() })
        .text_color(if on {
            theme::accent()
        } else {
            theme::text_dim()
        })
        .hover(|s| s.bg(theme::hover()))
        .when(on, |d| d.child(Icon::new(IconName::Check).xsmall()))
        .child(label)
        .on_click(move |_, _, cx| {
            library
                .update(cx, |l, cx| {
                    let mut q = l.review_query.clone();
                    change(&mut q);
                    l.set_review_query(q, cx);
                })
                .ok();
        })
}

/// A choice of a review filter: its id, its words, whether it's in use, and what picking it does.
type Choice = (
    &'static str,
    &'static str,
    bool,
    fn(&mut ludrift_core::ReviewQuery),
);

/// One choice among a few, side by side ("All · Positive · Negative"): the one in use is raised.
fn segments(choices: &[Choice], library: &WeakEntity<Library>) -> gpui_kit::Div {
    div()
        .flex()
        .p_0p5()
        .gap_0p5()
        .rounded_lg()
        .bg(theme::control())
        .children(choices.iter().map(|&(id, words, on, change)| {
            let library = library.clone();
            div()
                .id(id)
                .px_2p5()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(theme::card())
                        .text_color(theme::text())
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |d| {
                    d.text_color(theme::text_dim())
                        .hover(|d| d.text_color(theme::text()))
                })
                .child(words)
                .on_click(move |_, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            let mut q = l.review_query.clone();
                            change(&mut q);
                            l.set_review_query(q, cx);
                        })
                        .ok();
                })
        }))
}

/// What the reviews card shows of a game.
pub(crate) struct ReviewsShown {
    pub game: i64,
    pub reviews: Vec<ludrift_core::Review>,
    pub query: ludrift_core::ReviewQuery,
    /// Some were found once (so the filters stay when none match).
    pub has_reviews: bool,
    /// Where the next page starts, when there is one to ask for.
    pub more: Option<String>,
    pub error: Option<String>,
    /// They're being asked for.
    pub coming: bool,
    /// What players say overall: Steam's players, all time and the last 30 days (else the store's
    /// own rating).
    pub scores: Vec<ludrift_core::Score>,
    /// The reviews read whole.
    pub open: std::collections::HashSet<usize>,
}

impl ReviewsShown {
    pub fn of(l: &Library, game: i64) -> ReviewsShown {
        let mut scores: Vec<ludrift_core::Score> = match l.buying.critics.get(&game) {
            Some(Some(Ok(c))) => c
                .scores
                .iter()
                .filter(|s| s.kind == "players" && s.source == "Steam")
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if scores.is_empty()
            && let Some(Some(r)) = l
                .details
                .get(&game)
                .map(|d| d.as_ref().and_then(|d| d.player_rating.as_ref()))
        {
            scores.push(ludrift_core::Score {
                kind: "players".into(),
                label: r.summary.clone(),
                score: r.stars as f64,
                out_of: 5.,
                count: Some(r.reviews),
                ..Default::default()
            });
        }
        ReviewsShown {
            game,
            reviews: l.reviews.get(&game).cloned().unwrap_or_default(),
            query: l.review_query.clone(),
            has_reviews: l.has_reviews.contains(&game),
            more: l.review_cursor.get(&game).cloned(),
            error: l.review_error.get(&game).cloned(),
            coming: l.coming.contains(&(game, data::Part::Reviews)),
            scores,
            open: l.review_open.clone(),
        }
    }

    /// The first of them are on their way: the whole card is.
    pub fn first_come(&self) -> bool {
        self.coming && self.reviews.is_empty() && !self.has_reviews
    }
}

/// Reviews: what players say overall, then what they wrote (most helpful or newest, with
/// filters), more on request. Two columns of them when the card is `width` wide enough.
pub(crate) fn reviews_card(
    r: ReviewsShown,
    width: f32,
    library: WeakEntity<Library>,
) -> Option<gpui_kit::Div> {
    if r.reviews.is_empty() && !r.has_reviews {
        return None;
    }
    let q = &r.query;
    let game = r.game;
    let lib = || library.clone();
    // where Steam lists them all
    let page = r.scores.iter().find_map(|s| s.url.clone());
    let summary = (!r.scores.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap_x_6()
            .gap_y_3()
            .children(r.scores.iter().filter_map(|s| {
                let score = crate::game_cards::hundred(s.score, s.out_of)?;
                let words: Vec<String> = [
                    s.label.clone(),
                    s.count.map(|n| {
                        tf(
                            "store-game-score-count",
                            &[("count", data::count(n).into())],
                        )
                        .to_string()
                    }),
                ]
                .into_iter()
                .flatten()
                .collect();
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(crate::game_cards::score_mark(score, 60.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(
                                    if s.recent {
                                        t("pages-reviews-recent")
                                    } else {
                                        t("pages-reviews-all-time")
                                    },
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .child(words.join(" · ")),
                                ),
                        ),
                )
            }))
    });
    let mut filters = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(segments(
            &[
                (
                    "rv-all",
                    t("pages-reviews-all"),
                    q.positive.is_none(),
                    |q| q.positive = None,
                ),
                (
                    "rv-positive",
                    t("pages-reviews-positive"),
                    q.positive == Some(true),
                    |q| q.positive = Some(true),
                ),
                (
                    "rv-negative",
                    t("pages-reviews-negative"),
                    q.positive == Some(false),
                    |q| q.positive = Some(false),
                ),
            ],
            &library,
        ))
        .child(segments(
            &[
                ("rv-helpful", t("pages-reviews-helpful"), !q.newest, |q| {
                    q.newest = false
                }),
                ("rv-newest", t("pages-reviews-newest"), q.newest, |q| {
                    q.newest = true
                }),
            ],
            &library,
        ))
        .child(help::hover(
            pill(
                "rv-hours",
                t("pages-reviews-hours").into(),
                q.min_hours.is_some(),
                lib(),
                |q| {
                    q.min_hours = if q.min_hours.is_some() {
                        None
                    } else {
                        Some(10)
                    }
                },
            ),
            t("pages-reviews-hours-tip"),
        ))
        .child(help::hover(
            pill(
                "rv-bombs",
                t("pages-reviews-bombs").into(),
                q.with_bombs,
                lib(),
                |q| q.with_bombs = !q.with_bombs,
            ),
            t("pages-reviews-bombs-tip"),
        ));
    if let Some((code, name)) = data::steam_language() {
        filters = filters.child(pill(
            "rv-language",
            tf(
                "pages-reviews-only-language",
                &[("language", code.into()), ("name", name.into())],
            ),
            q.language.as_deref() == Some(code),
            lib(),
            move |q| {
                q.language = if q.language.as_deref() == Some(code) {
                    None
                } else {
                    Some(code.to_string())
                }
            },
        ));
    }
    let items: Vec<_> = r
        .reviews
        .iter()
        .enumerate()
        .map(|(i, review)| {
            let page = page.clone();
            review_block(i, review, r.open.contains(&i), (page, lib()))
        })
        .collect();
    // side by side when there's room for two readable columns (the card's padding aside)
    let two = width - 34. >= 860.;
    let list = if two {
        let (left, right): (Vec<_>, Vec<_>) =
            items.into_iter().enumerate().partition(|(i, _)| i % 2 == 0);
        let column = |items: Vec<(usize, AnyElement)>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .children(items.into_iter().map(|(_, d)| d))
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(column(left))
            .child(column(right))
    } else {
        div().flex().flex_col().gap_3().children(items)
    };
    // other filters: the list alone loads again
    let list = fade::swap(
        "rv-list",
        (!(r.coming && r.reviews.is_empty())).then(|| list.into_any_element()),
        || {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .children((0..3).map(|_| review_shape()))
                .into_any_element()
        },
    );
    let narrowed = q.positive.is_some() || q.min_hours.is_some() || q.language.is_some();
    let empty = (r.reviews.is_empty() && !r.coming).then(|| {
        let library = library.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(theme::text_soft())
            .child(match &r.error {
                Some(e) => e.clone(),
                None => t("pages-no-reviews-match").into(),
            })
            .children((r.error.is_none() && narrowed).then(|| {
                div()
                    .id("rv-clear")
                    .text_color(theme::accent())
                    .cursor_pointer()
                    .hover(|d| d.underline())
                    .child(t("pages-reviews-clear"))
                    .on_click(move |_, _, cx| {
                        library
                            .update(cx, |l, cx| {
                                let q = ludrift_core::ReviewQuery {
                                    positive: None,
                                    min_hours: None,
                                    language: None,
                                    ..l.review_query.clone()
                                };
                                l.set_review_query(q, cx);
                            })
                            .ok();
                    })
            }))
    });
    Some(
        card(t("pages-reviews"))
            .gap_4()
            .children(summary)
            .child(filters)
            .child(list)
            .children(empty)
            .children(r.more.map(|cursor| MoreReviews {
                game,
                cursor,
                two,
                library: library.clone(),
            })),
    )
}

/// The shape of one review on its way.
fn review_shape() -> gpui_kit::Div {
    div()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme::edge())
        .child(fade::lines(&[0.25, 1., 0.95, 0.7]))
}

/// "More reviews", and where the page it asked for will be until that page comes.
#[derive(IntoElement)]
struct MoreReviews {
    game: i64,
    /// Where the next page starts.
    cursor: String,
    /// Two columns of reviews.
    two: bool,
    library: WeakEntity<Library>,
}

impl RenderOnce for MoreReviews {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let MoreReviews {
            game,
            cursor,
            two,
            library,
        } = self;
        // the cursor last asked for: still the next one while that page is on its way (a new page
        // brings a new cursor, or none)
        let asked = window.use_keyed_state(("rv-asked", game as u64), cx, |_, _| None::<String>);
        // other reviews since (other filters): nothing is on its way, even if this cursor comes back
        if asked.read(cx).as_ref().is_some_and(|c| *c != cursor) {
            asked.update(cx, |asked, _| *asked = None);
        }
        let coming = asked.read(cx).is_some();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(coming, |d| {
                d.child(
                    div().flex().when(!two, |d| d.flex_col()).gap_3().children(
                        (0..2).map(|_| review_shape().when(two, |d| d.flex_1().min_w_0())),
                    ),
                )
            })
            .child(
                div().flex().justify_center().child(
                    controls::button(("rv-more", game as usize))
                        .small()
                        .icon(IconName::ChevronDown)
                        .label(t("pages-more-reviews"))
                        .loading(coming)
                        .when(coming, |b| b.cursor_default())
                        .on_click(move |_, _, cx| {
                            asked.update(cx, |asked, cx| {
                                *asked = Some(cursor.clone());
                                cx.notify();
                            });
                            library
                                .update(cx, |l, cx| l.load_reviews(game, true, cx))
                                .ok();
                        }),
                ),
            )
    }
}

/// How much of a long review shows before "Read more".
const REVIEW_START: usize = 420;

/// One review: recommended or not, how long they had played, what they wrote (a long one opens
/// in place), when, and how many found it helpful.
fn review_block(
    i: usize,
    r: &ludrift_core::Review,
    open: bool,
    (page, library): (Option<String>, WeakEntity<Library>),
) -> AnyElement {
    let (tint, icon, verdict) = if r.positive {
        (
            theme::accent(),
            IconName::ThumbsUp,
            t("pages-review-recommended"),
        )
    } else {
        (
            theme::danger(),
            IconName::ThumbsDown,
            t("pages-review-not-recommended"),
        )
    };
    let long = r.text.chars().count() > REVIEW_START + 80;
    let text = if long && !open {
        r.text
            .chars()
            .take(REVIEW_START)
            .collect::<String>()
            .trim_end()
            .to_string()
            + "…"
    } else {
        r.text.clone()
    };
    let foot: Vec<String> = [
        (r.helpful > 0).then(|| {
            tf(
                "pages-review-helpful",
                &[("helpful", data::count(r.helpful).into())],
            )
            .to_string()
        }),
        r.date.map(data::date),
    ]
    .into_iter()
    .flatten()
    .collect();
    let review = r.clone();
    let block = div()
        .id(("review", i))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme::edge())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(22.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .bg(Rgba { a: 0.15, ..tint })
                        .child(Icon::new(icon).xsmall().text_color(tint)),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tint)
                        .child(verdict),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(tf(
                            "pages-review-played",
                            &[("playtime", data::duration(r.playtime_minutes).into())],
                        )),
                ),
        )
        .child(div().text_sm().line_height(relative(1.5)).child(text))
        .when(long, |d| {
            d.child(
                div()
                    .id(("rv-open", i))
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .text_xs()
                    .text_color(theme::accent())
                    .cursor_pointer()
                    .hover(|d| d.underline())
                    .child(if open {
                        t("pages-review-less")
                    } else {
                        t("pages-read-more")
                    })
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .xsmall(),
                    )
                    .on_click(move |_, _, cx| {
                        library
                            .update(cx, |l, cx| {
                                if !l.review_open.remove(&i) {
                                    l.review_open.insert(i);
                                }
                                cx.notify();
                            })
                            .ok();
                    }),
            )
        })
        .when(!foot.is_empty(), |d| {
            d.child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(foot.join(" · ")),
            )
        });
    menus::context(block, move |menu, _, _| {
        page_menus::review(menu, &review, page.as_ref())
    })
    .into_any_element()
}

/// About: the store's description, a paragraph per block.
pub(crate) fn about(
    shell: &Shell,
    game: i64,
    store: Option<&GameDetails>,
    library: WeakEntity<Library>,
    cx: &mut App,
) -> Option<gpui_kit::Div> {
    let d = store?;
    // looked up: whose words these are
    let from = d.pages.first().map(|p| {
        div()
            .text_xs()
            .text_color(theme::text_dim())
            .child(tf("pages-about-from", &[("site", p.name.as_str().into())]))
    });
    if !d.about.is_empty() {
        let open = library
            .upgrade()
            .is_some_and(|l| l.read(cx).about_open.contains(&game));
        let shown = if open {
            d.about.len()
        } else {
            crate::rich::fold(&d.about)
        };
        let blocks = crate::rich::render(
            "about",
            &d.about[..shown],
            &mut |i, block, cx| clip_of(shell, "about-clip", i, block, cx),
            cx,
        );
        let more = (shown < d.about.len()).then(|| {
            read_more("about-more", move |cx| {
                library
                    .update(cx, |l, cx| {
                        l.about_open.insert(game);
                        cx.notify();
                    })
                    .ok();
            })
        });
        return Some(
            card(t("pages-about"))
                .gap_3()
                .children(blocks)
                .children(more)
                .children(from),
        );
    }
    let text = d.description.clone()?;
    let paragraphs: Vec<_> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            div()
                .text_sm()
                .line_height(relative(1.55))
                .text_color(theme::text_soft())
                .child(p.to_string())
        })
        .collect();
    Some(
        card(t("pages-about"))
            .gap_2()
            .children(paragraphs)
            .children(from),
    )
}

/// A text's clip, playing (when videos can play here).
fn clip_of(
    shell: &Shell,
    key: &str,
    i: usize,
    block: &ludrift_core::Block,
    cx: &mut App,
) -> Option<AnyElement> {
    shell.clip_players.borrow_mut().element(key, i, block, cx)
}

/// "Read more" under a folded text, over a fade.
pub fn read_more(id: &'static str, open: impl Fn(&mut App) + 'static) -> AnyElement {
    div()
        .relative()
        .mt(px(-56.))
        .pt(px(40.))
        .flex()
        .justify_center()
        .bg(linear_gradient(
            180.,
            linear_color_stop(
                Rgba {
                    a: 0.,
                    ..theme::card()
                },
                0.,
            ),
            linear_color_stop(theme::card(), 0.55),
        ))
        .child(
            controls::button(id)
                .small()
                .icon(IconName::ChevronDown)
                .label(t("pages-read-more"))
                .on_click(move |_, _, cx| open(cx)),
        )
        .into_any_element()
}

/// System requirements, as the store lists them.
pub(crate) fn requirements(store: Option<&GameDetails>) -> Option<gpui_kit::Div> {
    let store = store?;
    let parts: Vec<_> = [
        (t("pages-minimum"), &store.requirements_minimum),
        (t("pages-recommended"), &store.requirements_recommended),
    ]
    .into_iter()
    .filter_map(|(label, text)| {
        let text = text.as_ref()?.trim().to_string();
        (!text.is_empty()).then(|| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                .child(
                    div()
                        .text_sm()
                        .line_height(relative(1.5))
                        .text_color(theme::text_soft())
                        .child(text),
                )
        })
    })
    .collect();
    if parts.is_empty() {
        return None;
    }
    Some(card(t("pages-requirements")).child(div().flex().gap_4().children(parts)))
}

/// The facts: status, store, size, folder, collections, and what the store says.
fn info_card(
    shell: &Shell,
    game: &Game,
    info: Option<&data::GameInfo>,
    store: Option<&GameDetails>,
    links: Option<gpui_kit::Div>,
) -> impl IntoElement {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    rows.push((
        t("pages-store"),
        game.stores
            .iter()
            .map(|s| store_name(s))
            .collect::<Vec<_>>()
            .join(", "),
    ));
    let mut folder = None;
    if let Some(info) = info {
        if let Some(size) = info.copies.iter().find_map(|c| c.size_bytes) {
            rows.push((t("pages-size"), data::size(size)));
        }
        folder = info.folder().map(str::to_string);
        if !info.collections.is_empty() {
            rows.push((t("pages-collections"), info.collections.join(", ")));
        }
    }
    if let Some(d) = store {
        if let Some(date) = &d.release_date {
            rows.push((t("pages-released"), date.clone()));
        }
        if !d.developers.is_empty() {
            rows.push((t("pages-developer"), d.developers.join(", ")));
        }
        if !d.publishers.is_empty() {
            rows.push((t("pages-publisher"), d.publishers.join(", ")));
        }
        if !d.genres.is_empty() {
            rows.push((t("pages-genres"), d.genres.join(", ")));
        }
        if let Some(t) = &d.protondb_tier {
            rows.push(("ProtonDB", capitalised(t)));
        }
    }
    rows.retain(|(_, v)| !v.is_empty());

    card(t("pages-info"))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(fact_name(t("pages-status")))
                .child(
                    div().flex_1().min_w_0().child(
                        Select::new(&shell.status)
                            .small()
                            .cursor_pointer()
                            .placeholder(t("pages-not-played")),
                    ),
                ),
        )
        .children(rows.into_iter().map(|(label, value)| {
            let row = div()
                .id(label)
                .flex()
                .items_start()
                .gap_2()
                .child(fact_name(label).line_height(relative(1.35)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .line_height(relative(1.35))
                        .child(value.clone()),
                );
            menus::context(row, move |menu, _, _| page_menus::fact(menu, value.clone()))
        }))
        .children(folder.map(|dir| {
            let row = div()
                .id("info-folder-row")
                .flex()
                .items_center()
                .gap_2()
                .child(fact_name(t("pages-folder")))
                .child(folder_link("info-folder", &dir).flex_1().text_sm());
            menus::context(row, move |menu, _, _| page_menus::folder(menu, &dir))
        }))
        .children(links)
}

/// What a fact is, before what it says.
pub(crate) fn fact_name(label: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .w(px(96.))
        .flex_none()
        .text_sm()
        .text_color(theme::text_dim())
        .child(label.into())
}

/// A folder, cut in its middle where it's long, that opens on a click.
pub(crate) fn folder_link(id: &'static str, folder: &str) -> gpui_kit::Stateful<gpui_kit::Div> {
    let dir = folder.to_string();
    div()
        .id(id)
        .group("folder-link")
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .cursor_pointer()
        .hover(|s| s.text_color(theme::accent()))
        .on_click(move |_, _, _| open(&dir))
        .child(
            controls::line("path", crate::libraries::shown(folder))
                .path()
                .tip(tf("pages-open-this", &[("folder", folder.into())])),
        )
        .child(
            Icon::new(IconName::FolderOpen)
                .size(px(12.))
                .flex_none()
                .text_color(theme::text_dim()),
        )
}

/// The game elsewhere: its store page, PCGamingWiki, ProtonDB, its website. Each: its key (for an
/// element's id), its words, its address.
pub(crate) fn links_of(
    game: &Game,
    info: Option<&data::GameInfo>,
    store: Option<&GameDetails>,
) -> Vec<(SharedString, SharedString, String)> {
    let steam = info
        .and_then(|i| i.id_on("steam"))
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
    let mut links: Vec<(SharedString, SharedString, String)> = Vec::new();
    // where it was looked up, when its stores have no page of it
    let pages = store.map(|d| d.pages.as_slice()).unwrap_or_default();
    match steam {
        Some(id) => {
            links.push((
                "Steam".into(),
                "Steam".into(),
                format!("https://store.steampowered.com/app/{id}/"),
            ));
            links.push((
                "PCGamingWiki".into(),
                "PCGamingWiki".into(),
                format!("https://www.pcgamingwiki.com/api/appid.php?appid={id}"),
            ));
            links.push((
                "ProtonDB".into(),
                "ProtonDB".into(),
                format!("https://www.protondb.com/app/{id}"),
            ));
        }
        None if !pages.is_empty() => links.extend(pages.iter().map(|p| {
            let name = SharedString::from(p.name.clone());
            (name.clone(), name, p.url.clone())
        })),
        None if game.stores.iter().any(|s| s != "custom") => links.push((
            "PCGamingWiki".into(),
            "PCGamingWiki".into(),
            format!(
                "https://www.pcgamingwiki.com/w/index.php?search={}",
                query(&game.name)
            ),
        )),
        None => {}
    }
    if let Some(site) = store.and_then(|d| d.website.clone()) {
        links.push(("Website".into(), t("pages-website").into(), site));
    }
    links
}

/// Links to a game elsewhere as a row of chips, each with its site's icon: (key, words, address).
pub(crate) fn links_line(
    links: Vec<(SharedString, SharedString, String)>,
    cx: &mut App,
) -> Option<gpui_kit::Div> {
    if links.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .gap_2()
            .child(fact_name(t("pages-links")).pt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(links.into_iter().map(|(key, label, url)| {
                        // the site's own icon (from the site itself), once here
                        let icon = crate::remote::favicon(&url, cx);
                        let there = url.clone();
                        let chip = div()
                            .id(SharedString::from(format!("link-{key}")))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .pl_1()
                            .pr_2()
                            .py(px(3.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme::edge())
                            .text_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::hover()).border_color(theme::accent()))
                            .on_click(move |_, _, _| open(&url))
                            .child(match icon {
                                Some(p) => fade::picture("favicon", Some(p))
                                    .plain()
                                    .fit(ObjectFit::Contain)
                                    .size(px(14.))
                                    .rounded_sm()
                                    .or(globe())
                                    .into_any_element(),
                                None => globe().into_any_element(),
                            })
                            .child(label);
                        menus::context(chip, move |menu, _, _| {
                            menus::link_items(menu, there.clone())
                        })
                    })),
            ),
    )
}

/// A site without an icon of its own.
fn globe() -> Icon {
    Icon::new(IconName::Globe)
        .size(px(14.))
        .text_color(theme::text_dim())
}

/// Percent-encoding for a query value.
pub(crate) fn query(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// "Will it run here?": the verdict as a badge, this PC part by part as ticks, and what else it
/// rests on as chips (ProtonDB's medal, anti-cheat, Steam Deck). Always open.
pub(crate) fn verdict_card(
    verdict: Option<&Option<data::Verdict>>,
    game: (String, String),
) -> Option<AnyElement> {
    let v = match verdict? {
        None => return None,
        Some(v) if v.level.is_none() => return None,
        Some(v) => v,
    };
    let (colour, icon) = match v.level.as_deref() {
        Some("great") => (theme::accent(), Lucide::BadgeCheck),
        Some("struggle") => (theme::warning(), Lucide::TriangleAlert),
        Some("wont") => (theme::danger(), Lucide::CircleX),
        _ => (theme::accent(), Lucide::CircleCheck),
    };
    // the engine's level, in the user's words
    let label = match v.level.as_deref() {
        Some("great") => t("pages-verdict-great"),
        Some("should") => t("pages-verdict-should"),
        Some("struggle") => t("pages-verdict-struggle"),
        Some("wont") => t("pages-verdict-wont"),
        _ => v.label.as_str(),
    };
    let words = verdict_words(&game.1, label, v);
    let reports = (!v.native && v.protondb.is_some()).then(|| game.clone());
    // what the level means, then what it rests on
    let means = match v.level.as_deref() {
        Some("great") => t("pages-verdict-great-means"),
        Some("struggle") => t("pages-verdict-struggle-means"),
        Some("wont") => t("pages-verdict-wont-means"),
        _ => t("pages-verdict-should-means"),
    };
    let bad = matches!(v.level.as_deref(), Some("struggle" | "wont"));
    let rests_on = v.reasons.iter().filter(|_| !bad).map(String::as_str);
    let why: Vec<_> = [means].into_iter().chain(rests_on).collect();
    let why = why.join("\n");
    let blocked = v
        .anticheat
        .as_ref()
        .is_some_and(|a| matches!(a.status.as_str(), "Broken" | "Denied"));
    // bad news says why at once
    let reasons = (bad && !v.reasons.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_sm()
            .line_height(relative(1.4))
            .text_color(theme::text_soft())
            .children(v.reasons.iter().cloned().map(|r| div().child(r)))
            .when(blocked, |d| d.child(t("pages-anticheat-advice")))
    });
    let badge = help::hover(
        div()
            .id("verdict-badge")
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(Rgba { a: 0.12, ..colour })
            .border_1()
            .border_color(Rgba { a: 0.45, ..colour })
            .child(Icon::new(icon).text_color(colour))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colour)
                    .child(label.to_string()),
            ),
        why,
    );
    let checks: Vec<_> = v.checks.iter().map(|c| check_row(c, v)).collect();
    let mut chips: Vec<AnyElement> = Vec::new();
    // ProtonDB's reports: a row of its own, a button to them
    let mut proton = None;
    if v.native {
        chips.push(chip(
            "chip-native",
            Lucide::Monitor,
            theme::accent(),
            t("pages-native-linux").into(),
            None,
            t("pages-native-tip").into(),
        ));
    } else if let Some(tier) = v.protondb.as_deref() {
        proton = Some(protondb_chip(tier, game));
    }
    match &v.anticheat {
        Some(a) => {
            let (icon, tint, how) = match a.status.as_str() {
                "Supported" | "Running" => (
                    Lucide::ShieldCheck,
                    theme::accent(),
                    t("pages-anticheat-works"),
                ),
                "Broken" | "Denied" => (
                    Lucide::ShieldX,
                    theme::danger(),
                    t("pages-anticheat-blocks"),
                ),
                _ => (
                    Lucide::ShieldAlert,
                    theme::warning(),
                    t("pages-anticheat-unsettled"),
                ),
            };
            let names = if a.names.is_empty() {
                t("pages-anticheat").to_string()
            } else {
                a.names
                    .iter()
                    .map(|n| anticheat_short(n))
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            chips.push(chip(
                "chip-anticheat",
                icon,
                tint,
                names,
                None,
                tf(
                    "pages-anticheat-tip",
                    &[("names", a.names.join(", ").into()), ("how", how.into())],
                ),
            ));
        }
        None => chips.push(chip(
            "chip-anticheat",
            Lucide::Shield,
            theme::text_dim(),
            t("pages-no-anticheat").into(),
            None,
            t("pages-no-anticheat-tip").into(),
        )),
    }
    if let Some(deck) = &v.deck {
        let tint = match deck.as_str() {
            "Verified" => theme::accent(),
            "Playable" => theme::warning(),
            "Unsupported" => theme::danger(),
            _ => theme::text_dim(),
        };
        chips.push(chip(
            "chip-deck",
            Lucide::Gamepad2,
            tint,
            tf("pages-deck", &[("rating", deck.as_str().into())]),
            None,
            tf("pages-deck-tip", &[("rating", deck.as_str().into())]),
        ));
    }
    let card = card(t("pages-will-it-run"))
        .id("verdict")
        .gap_3()
        .child(badge)
        .children(reasons)
        .when(!checks.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    // what the figures are: yours, then the game's
                    .child(
                        check_line(
                            div().size(px(14.)),
                            "",
                            t("pages-this-pc"),
                            t("pages-it-needs"),
                        )
                        .text_xs()
                        .text_color(theme::text_dim()),
                    )
                    .children(checks),
            )
        })
        .children(proton)
        .child(div().flex().flex_wrap().gap_1p5().children(chips))
        .when(!v.checks.is_empty(), |d| {
            d.child(
                div().text_color(theme::text_dim()).child(
                    help::Label::new("hardware-estimate", t("pages-hardware-estimate"))
                        .help(t("pages-hardware-estimate-how")),
                ),
            )
        });
    let menu = move |menu, _: &mut Window, _: &mut Context<PopupMenu>| {
        page_menus::verdict(menu, reports.clone(), words.clone())
    };
    Some(menus::context(card, menu).into_any_element())
}

/// A line of the verdict's table: a mark, the part, this PC's and what the game asks for.
fn check_line(
    mark: impl IntoElement,
    part: &'static str,
    have: impl IntoElement,
    need: impl IntoElement,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_none().child(mark))
        .child(div().w(px(92.)).flex_none().child(part))
        .child(div().flex_1().min_w_0().child(have))
        .child(div().flex_1().min_w_0().child(need))
}

/// What a game asks for, from the engine's words ("8 GB, 16 GB recommended"): a line's id and its
/// figure for each level there is.
fn asked(need: &str) -> Vec<(&'static str, &str)> {
    const MINIMUM: &str = "pages-check-minimum";
    const RECOMMENDED: &str = "pages-check-recommended";
    match need.strip_suffix(" recommended") {
        Some(levels) => match levels.rsplit_once(", ") {
            Some((least, best)) => vec![(MINIMUM, least), (RECOMMENDED, best)],
            None => vec![(RECOMMENDED, levels)],
        },
        None if need.is_empty() => Vec::new(),
        None => vec![(MINIMUM, need)],
    }
}

/// One part of this PC against what the game asks for: a tick or a cross, in words where it isn't
/// simply enough. Its tip says what was compared, and how sure that is.
fn check_row(c: &data::VerdictCheck, v: &data::Verdict) -> impl IntoElement + use<> {
    let (icon, tint, how, short_of) = match c.meets.as_str() {
        "recommended" => (
            Lucide::CircleCheck,
            theme::accent(),
            t("pages-meets-recommended"),
            None,
        ),
        "minimum" => (
            Lucide::CircleCheck,
            theme::warning(),
            t("pages-meets-minimum"),
            Some(t("pages-minimum-only")),
        ),
        "short" => (
            Lucide::CircleX,
            theme::danger(),
            t("pages-below-minimum"),
            Some(t("pages-too-little")),
        ),
        _ => (
            Lucide::CircleQuestionMark,
            theme::text_dim(),
            t("pages-cant-tell"),
            Some(t("pages-not-compared")),
        ),
    };
    let (part, from) = match c.part.as_str() {
        "memory" => (t("pages-memory"), t("pages-memory-from")),
        "graphics" if c.meets == "unknown" => (t("pages-graphics"), t("pages-graphics-unknown")),
        "graphics" => (t("pages-graphics"), t("pages-graphics-from")),
        "video_memory" => (t("pages-video-memory"), t("pages-video-memory-from")),
        _ => (t("pages-storage"), t("pages-storage-from")),
    };
    let shown = |value: &str| match c.part.as_str() {
        "graphics" => short_card(value),
        _ => value.trim_end_matches(" free").to_string(),
    };
    let mut tip = how.to_string();
    for (level, value) in asked(&c.need) {
        tip.push('\n');
        tip.push_str(&tf(level, &[("need", shown(value).into())]));
    }
    tip.push('\n');
    tip.push_str(from);
    // a game goes to any library: each, with its room
    if c.part == "storage" && v.hardware.libraries.len() > 1 {
        for r in &v.hardware.libraries {
            tip.push('\n');
            tip.push_str(&tf(
                "pages-library-free",
                &[
                    ("folder", crate::libraries::shown(&r.folder).into()),
                    (
                        "free",
                        data::size((r.free_gib * 1_073_741_824.) as u64).into(),
                    ),
                ],
            ));
        }
    }
    let figure = |id: &'static str, value: &str| controls::line(id, shown(value));
    let row = check_line(
        Icon::new(icon).small().text_color(tint),
        part,
        figure("have", &c.have)
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::text()),
        figure("target", &c.target),
    );
    help::hover(
        div()
            .id(SharedString::from(format!("check-{}", c.part)))
            .py(px(3.))
            .text_xs()
            .text_color(theme::text_soft())
            .child(row)
            .children(short_of.map(|words| div().pl(px(24.)).text_color(tint).child(words))),
        tip,
    )
}

/// The verdict in words, to share: its level, what it rests on, and this PC part by part.
fn verdict_words(name: &str, label: &str, v: &data::Verdict) -> String {
    let parts = v.checks.iter().map(|c| {
        let part = match c.part.as_str() {
            "memory" => t("pages-memory"),
            "graphics" => t("pages-graphics"),
            "video_memory" => t("pages-video-memory"),
            _ => t("pages-storage"),
        };
        tf(
            "pages-check-copied",
            &[
                ("part", part.into()),
                ("have", c.have.as_str().into()),
                ("need", c.need.as_str().into()),
            ],
        )
    });
    [format!("{name}: {label}")]
        .into_iter()
        .chain(v.reasons.iter().cloned())
        .chain(parts)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A small pill: an icon in its colour, a word, and a tooltip saying more.
fn chip(
    id: &'static str,
    icon: Lucide,
    tint: Rgba,
    text: String,
    fill: Option<Rgba>,
    tip: String,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py(px(3.))
        .rounded_full()
        .border_1()
        .border_color(Rgba { a: 0.4, ..tint })
        .bg(fill.unwrap_or(Rgba { a: 0.08, ..tint }))
        .child(Icon::new(icon).xsmall().text_color(tint))
        .child(div().text_xs().child(text))
        .map(|d| help::hover(d, tip))
        .into_any_element()
}

/// ProtonDB's tier as its medal: the tier's own colour, as ProtonDB shows it.
/// A click opens what players report (`game`: the game as the engine names it, and its name).
pub(crate) fn protondb_chip(tier: &str, game: (String, String)) -> AnyElement {
    let medal = crate::proton::medal(tier);
    let tip = tf("pages-protondb-tip", &[("tier", capitalised(tier).into())]);
    div()
        .id("chip-protondb")
        .group("protondb")
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            crate::proton::open(game.0.clone(), game.1.clone(), window, cx)
        })
        .flex()
        .items_center()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded_lg()
        .border_1()
        .border_color(Rgba { a: 0.45, ..medal })
        .bg(Rgba { a: 0.08, ..medal })
        .hover(|d| d.bg(Rgba { a: 0.16, ..medal }).border_color(medal))
        .child(Icon::new(Lucide::Atom).small().text_color(medal))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child("ProtonDB"),
        )
        .child(
            div()
                .px_1p5()
                .rounded_sm()
                .bg(medal)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(gpui_kit::rgb(0x161616))
                .child(tier.to_uppercase()),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .text_xs()
                .text_color(theme::text_dim())
                .group_hover("protondb", |d| d.text_color(theme::text()))
                .child(t("pages-protondb-reports"))
                .child(Icon::new(IconName::ChevronRight).xsmall().flex_none()),
        )
        .map(|d| help::hover(d, tip))
        .into_any_element()
}

/// An anti-cheat's name as players say it: "Easy Anti-Cheat" → "EAC".
fn anticheat_short(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "easy anti-cheat" | "easyanticheat" | "easy anticheat" => "EAC".into(),
        "battleye" => "BattlEye".into(),
        _ => name.to_string(),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// A card's name, short: "GeForce RTX 3060" → "RTX 3060", "gtx 970" → "GTX 970".
fn short_card(name: &str) -> String {
    let name = name
        .trim_start_matches("NVIDIA ")
        .trim_start_matches("GeForce ")
        .trim_start_matches("AMD ")
        .trim_start_matches("Radeon ");
    if name.chars().all(|c| !c.is_ascii_uppercase()) {
        name.split(' ')
            .map(|w| {
                if w.len() <= 4 || w.chars().any(|c| c.is_ascii_digit()) {
                    w.to_uppercase()
                } else {
                    w.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        name.to_string()
    }
}

/// How many offers the Prices card lists; the source's page has the rest.
const MAX_OFFERS: usize = 8;

/// Prices: what the game costs in every store, cheapest first. A row opens that offer.
pub(crate) fn prices_card(
    prices: Option<&Option<Result<ludrift_core::Prices, String>>>,
) -> Option<gpui_kit::Div> {
    let note = |text: String| div().text_xs().text_color(theme::text_dim()).child(text);
    let p = match prices? {
        None => return None,
        Some(Err(e)) => return Some(card(t("pages-prices")).child(note(e.clone()))),
        Some(Ok(p)) => p,
    };
    if p.offers.is_empty() {
        return Some(card(t("pages-prices")).child(note(t("pages-no-offers").into())));
    }
    Some(card(t("pages-prices")).child(crate::offers::Offers::new("game-offers", p, MAX_OFFERS)))
}

/// A store's id as people say it.
fn store_name(id: &str) -> String {
    match id {
        "steam" => "Steam".into(),
        "epic" => "Epic Games".into(),
        "gog" => "GOG".into(),
        "twintail" => t("data-store-direct").into(),
        "custom" => t("pages-store-custom").into(),
        other => other.to_string(),
    }
}

pub(crate) fn card(title: &'static str) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

/// A page that comes later: its name and when.
pub fn later(title: &'static str, text: &'static str) -> impl IntoElement {
    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded_2xl()
        .bg(theme::island())
        .child(div().text_2xl().font_weight(FontWeight::BOLD).child(title))
        .child(div().text_sm().text_color(theme::text_dim()).child(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_game_asks_for_reads_by_level() {
        let (min, rec) = ("pages-check-minimum", "pages-check-recommended");
        assert_eq!(
            asked("8 GB, 16 GB recommended"),
            [(min, "8 GB"), (rec, "16 GB")]
        );
        assert_eq!(asked("16 GB recommended"), [(rec, "16 GB")]);
        assert_eq!(asked("8 GB"), [(min, "8 GB")]);
        assert_eq!(asked(""), []);
    }

    #[test]
    fn another_proton_is_only_advised_when_the_game_itself_ended() {
        assert!(ended_by_itself("It closed after 3 s (exit code 1)."));
        assert!(ended_by_itself("It crashed after 1 s (signal 11)."));
        assert!(!ended_by_itself("Steam is busy: try again when it's done."));
    }

    #[test]
    fn a_version_is_offered_early_once_the_game_is_up_to_date() {
        let game = |installed: bool, update: Option<&str>| -> Game {
            serde_json::from_value(serde_json::json!({ "id": 1, "name": "Genshin Impact",
                "added": 0, "last_played": null, "rating": null, "stores": ["twintail"],
                "playtime_minutes": 0, "installed": installed, "update": update }))
            .unwrap()
        };
        let next = |ready| {
            let version = "6.5.0".into();
            Some(data::Next { version, ready })
        };
        let offered = Some(Early::Offered("6.5.0".into()));
        assert_eq!(Early::of(None, next(false), &game(true, None)), offered);
        assert_eq!(Early::of(None, next(true), &game(true, None)), None);
        assert_eq!(Early::of(None, next(false), &game(false, None)), None);
        assert_eq!(
            Early::of(None, next(false), &game(true, Some("6.4.0"))),
            None
        );
        assert_eq!(Early::of(None, None, &game(true, None)), None);
        let job = Job {
            what: "ahead".into(),
            done: 1,
            total: 3,
            ..Job::default()
        };
        let coming = Early::Coming("6.5.0 Downloading 33%".into());
        assert_eq!(
            Early::of(Some(&job), next(false), &game(true, None)),
            Some(coming)
        );
    }

    #[test]
    fn the_media_stays_low_however_wide_the_page() {
        // narrow: the shown one over a row of thumbnails
        assert_eq!(mosaic(400., 20), None);
        // a single item has no thumbnails beside it
        assert_eq!(mosaic(1200., 1), None);
        // wider pages take more columns of thumbnails, never more height
        let (normal, few) = mosaic(1130., 20).unwrap();
        let (wide, many) = mosaic(2700., 20).unwrap();
        assert!(normal <= 400. && wide <= 400.);
        assert!(many > few);
        // no more columns than there are items for
        assert_eq!(mosaic(2700., 3).unwrap().1, 2);
    }

    #[test]
    fn the_thumbnails_page_with_the_shown_one() {
        // all of them fit
        assert_eq!(media_page(2, 4, 4), (0..4, None));
        // the shown one's page, and a tile counting the rest
        assert_eq!(media_page(1, 21, 2), (1..2, Some(2)));
        assert_eq!(media_page(2, 21, 12), (0..11, Some(11)));
        // the last page is full and ends with the last item
        assert_eq!(media_page(20, 21, 2), (19..21, None));
        assert_eq!(media_page(11, 21, 12), (9..21, None));
    }
}
