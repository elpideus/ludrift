//! The Store page: a shop window to browse. Steam's front page (featured games, then rows: top
//! sellers, specials, most played, new releases, coming soon), its categories, a search, and each
//! game's own page with what every store asks for it, cheapest first. Buying happens at the seller:
//! a price opens it in the browser, and Steam's own page opens in Ludrift's Steam. The games Ludrift
//! gets straight from their makers have a row of their own, and Get installs them.

use crate::controls::{self, Off as _};
use crate::data::{self, Library};
use crate::fade;
use crate::i18n::{t, tf};
use crate::shapes;
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, EventEmitter, FontWeight, IntoElement, ParentElement,
    Render, Rgba, SharedString, Subscription, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px, relative,
};
use ludrift_core::{Direct, Engine, Prices, StoreCategory, StoreHome, StoreItem, StoreSection};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many sellers a game's page lists; the source's page has the rest.
const MAX_OFFERS: usize = 12;
/// How long a featured game stays before the next.
const FEATURE_EVERY: Duration = Duration::from_secs(7);
/// A card's narrowest width; a row holds as many as fit.
const CARD_MIN: f32 = 220.;
/// The gap between cards.
const GAP: f32 = 14.;
/// A capsule's shape (616×353).
const CAPSULE: f32 = 616. / 353.;

/// The row of the games that come straight from their makers.
const DIRECT: &str = "direct";

/// Asks the window to show a game of the library (its page there).
pub struct ShowInLibrary(pub i64);

/// Where the page is.
#[derive(Clone, Debug, PartialEq)]
enum View {
    Home,
    /// A row of the front page, whole.
    Section(String),
    Category {
        id: String,
        name: String,
    },
    Search(String),
    Game(Box<StoreItem>),
    /// Prices for a name the shop window doesn't know (a game from elsewhere).
    Prices(String),
}

/// Something asked for: `None` while it comes.
type Asked<T> = Option<Result<T, String>>;

pub struct StorePage {
    engine: Arc<Engine>,
    library: Entity<Library>,
    search: Entity<InputState>,
    view: View,
    /// Where Back goes.
    back: Vec<View>,
    home: Asked<StoreHome>,
    /// The games Ludrift gets straight from their makers; `None` while they come.
    direct: Option<Vec<StoreItem>>,
    /// `None` while they come.
    categories: Option<Vec<StoreCategory>>,
    /// A category's games, by its id.
    lists: HashMap<String, Asked<StoreSection>>,
    /// What a search found, by what was searched.
    results: HashMap<String, Asked<Vec<StoreItem>>>,
    /// Every store's prices, by name.
    prices: HashMap<String, Asked<Prices>>,
    /// The page of each row of the front page.
    pages: HashMap<String, usize>,
    /// The featured game shown, since when, and whether the pointer rests on it.
    feature: usize,
    feature_since: Instant,
    feature_hover: bool,
    /// Each move to another view, to start it scrolled to the top.
    moves: usize,
    /// A Steam action running (its button waits), and what went wrong.
    opening: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ShowInLibrary> for StorePage {}

impl StorePage {
    pub fn new(
        engine: Arc<Engine>,
        library: Entity<Library>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> StorePage {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("store-search-hint")));
        let subscription = cx.subscribe_in(&search, window, |this, state, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let term = state.read(cx).value().trim().to_string();
                if !term.is_empty() {
                    this.go(View::Search(term), cx);
                }
            }
        });
        // site icons and pictures of the price lists and descriptions
        crate::remote::follow(cx);
        // the featured games move on by themselves
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |s, cx| s.tick(cx)) else {
                    break;
                };
            }
        })
        .detach();
        let page = StorePage {
            engine,
            library,
            search,
            view: View::Home,
            back: Vec::new(),
            home: None,
            direct: None,
            categories: None,
            lists: HashMap::new(),
            results: HashMap::new(),
            prices: HashMap::new(),
            pages: HashMap::new(),
            feature: 0,
            feature_since: Instant::now(),
            feature_hover: false,
            moves: 0,
            opening: false,
            error: None,
            _subscriptions: vec![subscription],
        };
        page.load_home(cx);
        data::call(
            &page.engine,
            "direct.games",
            json!(null),
            cx,
            |this: &mut StorePage, r: Result<Vec<StoreItem>, String>, cx| {
                this.direct = Some(r.unwrap_or_default());
                cx.notify();
            },
        );
        page
    }

    fn load_home(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "storefront.home",
            json!(null),
            cx,
            |this: &mut StorePage, r: Result<StoreHome, String>, cx| {
                this.home = Some(r);
                cx.notify();
            },
        );
        data::call(
            &self.engine,
            "storefront.categories",
            json!(null),
            cx,
            |this: &mut StorePage, r: Result<Vec<StoreCategory>, String>, cx| {
                this.categories = Some(r.unwrap_or_default());
                cx.notify();
            },
        );
    }

    /// The next featured game, when its time is up (not while the pointer rests on it, nor when
    /// the desktop asks for less motion).
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Home
            || self.feature_hover
            || cx.reduce_motion()
            || self.feature_since.elapsed() < FEATURE_EVERY
        {
            return;
        }
        let count = match &self.home {
            Some(Ok(h)) => h.featured.len(),
            _ => 0,
        };
        if count > 1 {
            self.show_feature((self.feature + 1) % count, cx);
        }
    }

    fn show_feature(&mut self, index: usize, cx: &mut Context<Self>) {
        self.feature = index;
        self.feature_since = Instant::now();
        cx.notify();
    }

    /// Goes to a view, remembering this one for Back; asks for what it shows.
    fn go(&mut self, view: View, cx: &mut Context<Self>) {
        if view == self.view {
            return;
        }
        self.back.push(std::mem::replace(&mut self.view, view));
        self.arrive(cx);
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.back.pop() {
            self.view = v;
            self.arrive(cx);
        }
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.back.clear();
        self.view = View::Home;
        self.arrive(cx);
    }

    /// Asks for what the view shows, once.
    fn arrive(&mut self, cx: &mut Context<Self>) {
        self.moves += 1;
        self.error = None;
        match self.view.clone() {
            View::Home => {
                if matches!(self.home, Some(Err(_))) {
                    self.home = None;
                    self.load_home(cx);
                }
            }
            View::Section(_) => {}
            View::Category { id, .. } => {
                if !self.lists.contains_key(&id) {
                    self.lists.insert(id.clone(), None);
                    data::call(
                        &self.engine,
                        "storefront.category",
                        json!({ "id": id }),
                        cx,
                        move |this: &mut StorePage, r: Result<StoreSection, String>, cx| {
                            this.lists.insert(id.clone(), Some(r));
                            cx.notify();
                        },
                    );
                }
            }
            View::Search(term) => {
                if !self.results.contains_key(&term) {
                    self.results.insert(term.clone(), None);
                    data::call(
                        &self.engine,
                        "storefront.search",
                        json!({ "term": term }),
                        cx,
                        move |this: &mut StorePage, r: Result<Vec<StoreItem>, String>, cx| {
                            this.results.insert(term.clone(), Some(r));
                            cx.notify();
                        },
                    );
                }
            }
            // the library asks for what a game's page shows
            View::Game(_) => {}
            View::Prices(name) => self.want_prices(name, cx),
        }
        cx.notify();
    }

    fn want_prices(&mut self, name: String, cx: &mut Context<Self>) {
        if self.prices.contains_key(&name) {
            return;
        }
        self.prices.insert(name.clone(), None);
        data::call(
            &self.engine,
            "prices.compare",
            json!({ "game": name }),
            cx,
            move |this: &mut StorePage, r: Result<Prices, String>, cx| {
                this.prices.insert(name.clone(), Some(r));
                cx.notify();
            },
        );
    }

    /// Opens the page of a game by name (from a game's page in the library): its shop window page
    /// when the store knows it by that name, else every store's prices for the name.
    pub fn show(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(name.clone(), window, cx));
        data::call(
            &self.engine,
            "storefront.search",
            json!({ "term": name }),
            cx,
            move |this: &mut StorePage, r: Result<Vec<StoreItem>, String>, cx| {
                let steam = r.unwrap_or_default();
                let mut all = steam.iter().chain(this.direct.iter().flatten());
                let same = all.find(|i| !i.dlc && plain(&i.name) == plain(&name));
                let same = same.cloned();
                match same {
                    Some(item) => this.go(View::Game(Box::new(item)), cx),
                    None => this.go(View::Prices(name.clone()), cx),
                }
            },
        );
    }

    /// Opens the whole row of games that come straight from their makers.
    pub fn show_makers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.go(View::Section(DIRECT.into()), cx);
    }

    /// The library game it is: its id and whether it's installed.
    pub(crate) fn owned(&self, item: &StoreItem, cx: &gpui_kit::App) -> Option<(i64, bool)> {
        let game =
            (self.library.read(cx).games.iter()).find(|g| is_it(item, &g.name, &g.stores))?;
        Some((game.id, game.installed))
    }

    /// Puts a game that comes straight from its maker in the library, shows it there, and asks where
    /// to install it.
    pub(crate) fn get(&mut self, direct: &Direct, cx: &mut Context<Self>) {
        #[derive(serde::Deserialize)]
        struct There {
            id: i64,
        }
        self.opening = true;
        self.error = None;
        data::call(
            &self.engine,
            "direct.add",
            json!({ "game": direct.game }),
            cx,
            |this: &mut StorePage, r: Result<There, String>, cx| {
                this.opening = false;
                match r {
                    Ok(There { id }) => {
                        cx.emit(ShowInLibrary(id));
                        this.library.update(cx, |l, cx| {
                            l.reload(false, cx);
                            l.ask_install(id, cx);
                        });
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// A row of the front page by its id.
    fn section(&self, id: &str) -> Option<StoreSection> {
        if id == DIRECT {
            let items = self.direct.clone().filter(|games| !games.is_empty())?;
            return Some(StoreSection {
                id: DIRECT.into(),
                title: t("store-direct").into(),
                items,
            });
        }
        match &self.home {
            Some(Ok(h)) => h.sections.iter().find(|s| s.id == id).cloned(),
            _ => None,
        }
    }

    /// Opens a game's page in Ludrift's Steam.
    pub(crate) fn open_in_steam(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Ok(app_id) = app_id.parse::<u64>() else {
            return;
        };
        self.opening = true;
        self.error = None;
        data::call(
            &self.engine,
            "steam.open-page",
            json!({ "app_id": app_id }),
            cx,
            |this: &mut StorePage, r: Result<serde_json::Value, String>, cx| {
                this.opening = false;
                this.error = r.err();
                cx.notify();
            },
        );
        cx.notify();
    }

    // What the views draw.

    /// A game's card: its picture, its name, its price.
    fn card(&mut self, item: &StoreItem, id: ElementId, cx: &mut Context<Self>) -> AnyElement {
        let pic = item.capsule.clone().or_else(|| item.header.clone());
        let owned = self.owned(item, cx);
        let open = item.clone();
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_1p5()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover()))
            .on_click(
                cx.listener(move |this, _, _, cx| this.go(View::Game(Box::new(open.clone())), cx)),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .aspect_ratio(CAPSULE)
                    .rounded_md()
                    .overflow_hidden()
                    // (keyed by its game: a row's next page puts others in its place)
                    .child(
                        fade::picture(SharedString::from(format!("capsule-{}", key(item))), pic)
                            .or(no_picture(&item.name))
                            .rounded_md(),
                    )
                    .children(owned.map(|(_, installed)| {
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(px(6.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1p5()
                            .py(px(2.))
                            .rounded_md()
                            .bg(Rgba {
                                a: 0.85,
                                ..theme::flyout()
                            })
                            .text_xs()
                            .child(
                                Icon::new(gpui_kit::assets::IconName::Library)
                                    .size(px(12.))
                                    .text_color(theme::accent()),
                            )
                            .child(if installed {
                                t("store-installed")
                            } else {
                                t("store-in-library")
                            })
                    })),
            )
            .child(controls::line("name", item.name.clone()).px_0p5().text_sm())
            .child(div().px_0p5().child(price_line(item)))
            .into_any_element()
    }

    /// Cards in rows of `per_row` (the last row keeps its places empty).
    fn grid(
        &mut self,
        prefix: &str,
        items: &[StoreItem],
        per_row: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = Vec::new();
        for (r, chunk) in items.chunks(per_row).enumerate() {
            let mut cards: Vec<AnyElement> = chunk
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let id = ElementId::from(SharedString::from(format!(
                        "{prefix}-{}",
                        r * per_row + i
                    )));
                    self.card(item, id, cx)
                })
                .collect();
            while cards.len() < per_row {
                cards.push(div().flex_1().min_w_0().into_any_element());
            }
            rows.push(div().flex().gap(px(GAP)).children(cards));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(rows)
            .into_any_element()
    }

    /// The featured games: one large at a time, moving on by itself.
    fn featured(&mut self, items: &[StoreItem], cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = items.len();
        let item = items.get(self.feature.min(count.checked_sub(1)?))?.clone();
        let pic = item.hero.clone().or_else(|| item.capsule.clone());
        let side = item.capsule.clone().filter(|_| item.hero.is_some());
        let owned = self.owned(&item, cx);
        let ground = theme::ground();
        let open = item.clone();
        let dots = (0..count).map(|i| {
            div()
                .id(("feature-dot", i))
                .h(px(6.))
                .w(px(if i == self.feature { 22. } else { 6. }))
                .rounded_full()
                .cursor_pointer()
                .bg(if i == self.feature {
                    theme::accent()
                } else {
                    theme::edge()
                })
                .on_click(cx.listener(move |this, _, _, cx| this.show_feature(i, cx)))
        });
        let arrow = |id: &'static str, icon: IconName, to: usize| {
            controls::button(id)
                .ghost()
                .icon(icon)
                .on_click(cx.listener(move |this, _, _, cx| this.show_feature(to, cx)))
        };
        let prev = arrow(
            "feature-prev",
            IconName::ChevronLeft,
            (self.feature + count - 1) % count,
        );
        let next = arrow(
            "feature-next",
            IconName::ChevronRight,
            (self.feature + 1) % count,
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .id("feature")
                        .group("feature")
                        .relative()
                        .w_full()
                        .h(px(340.))
                        .rounded_xl()
                        .overflow_hidden()
                        .bg(theme::card())
                        .cursor_pointer()
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            this.feature_hover = *hovered;
                            if !*hovered {
                                this.feature_since = Instant::now();
                            }
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.go(View::Game(Box::new(open.clone())), cx)
                        }))
                        // one fades into the next
                        .child(
                            fade::picture("feature-picture", pic)
                                .absolute()
                                .inset_0()
                                .rounded_xl(),
                        )
                        // the words stay readable on any picture
                        .child(div().absolute().inset_0().rounded_xl().bg(linear_gradient(
                            90.,
                            linear_color_stop(Rgba { a: 0.92, ..ground }, 0.),
                            linear_color_stop(Rgba { a: 0., ..ground }, 0.65),
                        )))
                        .child(
                            div()
                                .absolute()
                                .left(px(28.))
                                .top_0()
                                .bottom_0()
                                .w(relative(0.42))
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::accent())
                                        .child(t("store-featured")),
                                )
                                .child(
                                    div()
                                        .text_3xl()
                                        .font_weight(FontWeight::BOLD)
                                        .line_height(relative(1.1))
                                        .child(item.name.clone()),
                                )
                                .children(item.release.clone().map(|r| {
                                    div().text_sm().text_color(theme::text_dim()).child(r)
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(price_tag(&item))
                                        .children(owned.map(|_| {
                                            div()
                                                .text_xs()
                                                .text_color(theme::accent())
                                                .child(t("store-in-library"))
                                        })),
                                ),
                        )
                        // the game's own capsule, at the right
                        .children(side.map(|p| {
                            div()
                                .absolute()
                                .right(px(28.))
                                .bottom(px(28.))
                                .w(px(280.))
                                .aspect_ratio(CAPSULE)
                                .rounded_lg()
                                .overflow_hidden()
                                .shadow_lg()
                                .child(fade::picture("feature-capsule", Some(p)).rounded_lg())
                        }))
                        .when(count > 1, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(4.))
                                    .top_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .invisible()
                                    .group_hover("feature", |s| s.visible())
                                    .child(prev),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .right(px(4.))
                                    .top_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .invisible()
                                    .group_hover("feature", |s| s.visible())
                                    .child(next),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .items_center()
                        .gap_1p5()
                        .children(dots),
                )
                .into_any_element(),
        )
    }

    /// The categories, as chips.
    fn category_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let chips = self.categories.iter().flatten().map(|c| {
            let (id, name) = (c.id.clone(), c.name.clone());
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "category-{}",
                    c.id
                ))))
                .flex()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(theme::card())
                .border_1()
                .border_color(theme::edge())
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover()))
                .text_sm()
                .child(
                    Icon::new(category_icon(&c.name))
                        .size(px(14.))
                        .text_color(theme::accent()),
                )
                .child(c.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.go(
                        View::Category {
                            id: id.clone(),
                            name: name.clone(),
                        },
                        cx,
                    )
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading(
                IconName::LayoutDashboard.into(),
                t("store-categories"),
            ))
            .child(div().flex().flex_wrap().gap_2().children(chips))
            .into_any_element()
    }

    /// A row of the front page: its title, a page of its games, arrows to the next page.
    fn row(
        &mut self,
        section: &StoreSection,
        per_row: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pages = section.items.len().div_ceil(per_row).max(1);
        let page = self
            .pages
            .get(&section.id)
            .copied()
            .unwrap_or(0)
            .min(pages - 1);
        let from = page * per_row;
        let items: Vec<StoreItem> = section
            .items
            .iter()
            .skip(from)
            .take(per_row)
            .cloned()
            .collect();
        let turn = |id: &str, icon: IconName, to: usize, disabled: bool| {
            let key = section.id.clone();
            controls::button(SharedString::from(format!("{id}-{}", section.id)))
                .ghost()
                .small()
                .icon(icon)
                .off(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pages.insert(key.clone(), to);
                    cx.notify();
                }))
        };
        let prev = turn(
            "row-prev",
            IconName::ChevronLeft,
            page.saturating_sub(1),
            page == 0,
        );
        let next = turn(
            "row-next",
            IconName::ChevronRight,
            page + 1,
            page + 1 >= pages,
        );
        let whole = section.id.clone();
        let grid = self.grid(&format!("row-{}", section.id), &items, per_row, cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .child(heading(section_icon(&section.id), section.title.clone())),
                    )
                    .child(
                        controls::button(SharedString::from(format!("row-all-{}", section.id)))
                            .ghost()
                            .small()
                            .label(tf(
                                "store-see-all",
                                &[("count", section.items.len().into())],
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.go(View::Section(whole.clone()), cx)
                            })),
                    )
                    .child(prev)
                    .child(next),
            )
            .child(grid)
            .into_any_element()
    }

    fn home(&mut self, per_row: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let direct = self.section(DIRECT).map(|s| self.row(&s, per_row, cx));
        let home = match &self.home {
            None => return vec![coming("store-home", None, move || home_shape(per_row))],
            Some(Err(e)) => {
                let unread = message(t("store-unread-home"), &e.clone());
                return direct.into_iter().chain([unread]).collect();
            }
            Some(Ok(h)) => h.clone(),
        };
        let mut out = Vec::new();
        out.extend(self.featured(&home.featured, cx));
        let some = self.categories.as_ref().is_some_and(|c| !c.is_empty());
        let chips = some.then(|| self.category_chips(cx));
        out.extend(shapes::arriving(
            "store-categories",
            self.categories.is_none(),
            chips,
            categories_shape,
        ));
        out.extend(direct);
        for section in &home.sections {
            out.push(self.row(section, per_row, cx));
        }
        let all = div().flex().flex_col().gap_6().children(out);
        vec![coming(
            "store-home",
            Some(all.into_any_element()),
            move || home_shape(per_row),
        )]
    }

    /// A list of games under a title: a whole row, a category, a search.
    fn list(
        &mut self,
        title: String,
        items: Asked<Vec<StoreItem>>,
        per_row: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = vec![
            div()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .child(title)
                .into_any_element(),
        ];
        let list = items.map(|items| match items {
            Err(e) => message(t("store-unread"), &e),
            Ok(items) if items.is_empty() => message(t("store-nothing"), ""),
            Ok(items) => self.grid("list", &items, per_row, cx),
        });
        out.push(coming("store-list", list, move || grid_shape(per_row, 4)));
        out
    }

    /// Every store's price for a name, cheapest first.
    fn prices_list(&self, name: &str) -> AnyElement {
        let body = match self.prices.get(name) {
            None | Some(None) => None,
            Some(Some(Err(e))) => Some(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(tf("store-prices-unread", &[("error", e.as_str().into())]))
                    .into_any_element(),
            ),
            Some(Some(Ok(p))) if p.offers.is_empty() => Some(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("store-no-offers"))
                    .into_any_element(),
            ),
            Some(Some(Ok(p))) => {
                Some(crate::offers::Offers::new("store-offers", p, MAX_OFFERS).into_any_element())
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("store-compare")),
            )
            .child(fade::swap("store-prices", body, shapes::offers))
            .into_any_element()
    }

    /// Prices alone, for a game the shop window doesn't know.
    fn prices_only(&self, name: &str) -> Vec<AnyElement> {
        vec![
            div()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .child(name.to_string())
                .into_any_element(),
            crate::help::card()
                .max_w(px(560.))
                .p_4()
                .child(self.prices_list(name))
                .into_any_element(),
        ]
    }
}

impl Render for StorePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // as many cards in a row as fit the page
        let width =
            f32::from(window.viewport_size().width) - theme::RAIL_WIDTH - 2. * 16. - 2. * 24.;
        let per_row = (((width + GAP) / (CARD_MIN + GAP)).floor() as usize).clamp(2, 6);
        let body = match self.view.clone() {
            View::Home => self.home(per_row, cx),
            View::Section(id) => match self.section(&id) {
                Some(s) => self.list(s.title, Some(Ok(s.items)), per_row, cx),
                // opened from outside, before the games are read
                None if id == DIRECT && self.direct.is_none() => {
                    self.list(t("store-direct").into(), None, per_row, cx)
                }
                None => vec![message(t("store-nothing"), "")],
            },
            View::Category { id, name } => {
                let items = self
                    .lists
                    .get(&id)
                    .cloned()
                    .flatten()
                    .map(|r| r.map(|s| s.items));
                self.list(name, items, per_row, cx)
            }
            View::Search(term) => {
                let steam = self.results.get(&term).cloned().flatten();
                let direct = found(self.direct.as_deref().unwrap_or_default(), &term);
                let items = steam.map(|r| with(direct, r));
                self.list(
                    tf("store-results", &[("term", term.as_str().into())]),
                    items,
                    per_row,
                    cx,
                )
            }
            // the shell draws a game's page (as the library's)
            View::Game(_) => Vec::new(),
            View::Prices(name) => self.prices_only(&name),
        };
        let header = self.header(cx);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_2xl()
            .overflow_hidden()
            .bg(theme::island())
            .child(header)
            .child(
                div()
                    .id(("store-body", self.moves))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(div().flex().flex_col().gap_6().px_6().pb_6().children(body)),
            )
    }
}

impl StorePage {
    /// The game whose page is shown, when one is (the shell draws it as the library's).
    pub(crate) fn game_shown(&self) -> Option<StoreItem> {
        match &self.view {
            View::Game(item) => Some((**item).clone()),
            _ => None,
        }
    }

    /// Opening a page in Ludrift's Steam: whether it's on its way, and what went wrong.
    pub(crate) fn steam_state(&self) -> (bool, Option<String>) {
        (self.opening, self.error.clone())
    }

    /// Back, the Store's name (home) and the search.
    pub(crate) fn header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let at_home = self.view == View::Home;
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_6()
            .pt_4()
            .pb_3()
            .when(!at_home, |d| {
                d.child(
                    controls::button("store-back")
                        .ghost()
                        .small()
                        .icon(IconName::ArrowLeft)
                        .tooltip(t("store-back"))
                        .off(self.back.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                )
            })
            .child(
                div()
                    .id("store-title")
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.go_home(cx)))
                    .child(t("store-title")),
            )
            .child(div().flex_1())
            .child(
                div().w(px(380.)).child(
                    Input::new(&self.search)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small()),
                ),
            )
            .into_any_element()
    }
}

/// What a part of the page shows while it loads, then what it loaded.
fn coming(
    id: &'static str,
    content: Option<AnyElement>,
    shape: impl FnOnce() -> AnyElement + 'static,
) -> AnyElement {
    fade::swap(id, content, shape).into_any_element()
}

/// Rows of cards to come.
fn grid_shape(per_row: usize, rows: usize) -> AnyElement {
    let card = || {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_1p5()
            .child(fade::bone().w_full().aspect_ratio(CAPSULE))
            .child(fade::bone().h(px(12.)).w(relative(0.7)).rounded_sm())
            .child(fade::bone().h(px(12.)).w(relative(0.3)).rounded_sm())
    };
    div()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .children((0..rows).map(|_| {
            div()
                .flex()
                .gap(px(GAP))
                .children((0..per_row).map(|_| card()))
        }))
        .into_any_element()
}

/// The front page to come: the featured game, then rows.
fn home_shape(per_row: usize) -> AnyElement {
    let row = || {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(fade::bone().h(px(18.)).w(px(180.)).rounded_sm())
            .child(grid_shape(per_row, 1))
    };
    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(fade::bone().w_full().h(px(340.)).rounded_xl())
        .child(categories_shape())
        .children((0..3).map(|_| row()))
        .into_any_element()
}

/// The categories to come: their title, and chips.
fn categories_shape() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .h(px(28.))
                .flex()
                .items_center()
                .child(fade::bone().h(px(18.)).w(px(140.)).rounded_sm()),
        )
        .child(
            div().flex().flex_wrap().gap_2().children(
                [92., 110., 74., 98., 120., 80., 86., 104., 96., 88., 116.]
                    .map(|w: f32| fade::bone().h(px(34.)).w(px(w)).rounded_full()),
            ),
        )
        .into_any_element()
}

/// A game's card without a picture: its name.
fn no_picture(name: &str) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_2()
        .text_xs()
        .text_center()
        .text_color(theme::text_dim())
        .child(div().w_full().child(name.to_string()))
        .into_any_element()
}

/// Tells one of the Store's games from the others.
pub(crate) fn key(item: &StoreItem) -> String {
    let direct = item.direct.as_ref().map(|d| d.game.clone());
    direct.unwrap_or_else(|| item.app_id.clone())
}

/// Whether the library's game `name`, from `stores`, is this one. One straight from its maker is only
/// there when that copy is: the same game on Epic is another download.
fn is_it(item: &StoreItem, name: &str, stores: &[String]) -> bool {
    let from = item.direct.as_ref().and_then(|d| d.game.split_once(':'));
    plain(name) == plain(&item.name)
        && from.is_none_or(|(store, _)| stores.iter().any(|s| s == store))
}

/// The games straight from their makers that a search finds: each word of it is in the name, or in the
/// maker's.
fn found(direct: &[StoreItem], term: &str) -> Vec<StoreItem> {
    let words: Vec<String> = (term.split_whitespace().map(plain))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |i: &&StoreItem| {
        let maker = i.direct.as_ref().map_or("", |d| &d.maker);
        let said = plain(&format!("{}{maker}", i.name));
        !words.is_empty() && words.iter().all(|w| said.contains(w))
    };
    direct.iter().filter(has).cloned().collect()
}

/// What a search found: those first, then Steam's. They're shown when Steam can't be asked, too.
fn with(
    direct: Vec<StoreItem>,
    steam: Result<Vec<StoreItem>, String>,
) -> Result<Vec<StoreItem>, String> {
    match steam {
        Err(e) if direct.is_empty() => Err(e),
        steam => Ok(direct
            .into_iter()
            .chain(steam.unwrap_or_default())
            .collect()),
    }
}

/// A name as compared: lower case, letters and digits only ("DOOM: Eternal" is "doometernal").
pub(crate) fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A row's heading: its icon, its title.
fn heading(icon: gpui_kit::assets::IconName, title: impl Into<SharedString>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).size(px(18.)).text_color(theme::accent()))
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .into_any_element()
}

fn section_icon(id: &str) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as I;
    match id {
        "top-sellers" => I::TrendingUp,
        "specials" => I::BadgePercent,
        "most-played" => I::Flame,
        "new-releases" => I::Sparkles,
        "coming-soon" => I::CalendarClock,
        DIRECT => I::Download,
        _ => I::Tag,
    }
}

fn category_icon(name: &str) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as I;
    match name {
        "Action" => I::Swords,
        "Adventure" => I::Map,
        "RPG" => I::Swords,
        "Strategy" => I::Puzzle,
        "Simulation" => I::Gauge,
        "Indie" => I::Sparkles,
        "Racing" => I::Car,
        "Sports" => I::Trophy,
        "Casual" => I::Gamepad2,
        "Shooter" => I::Crosshair,
        "Open World" => I::Globe,
        "Survival" => I::Tent,
        "Horror" => I::Flame,
        "Puzzle" => I::Puzzle,
        "Co-op" => I::Users,
        "Free to Play" => I::Gift,
        _ => I::Tag,
    }
}

/// The money on a card: a discount's badge and the old price struck through, free, or when it
/// comes out.
fn price_line(item: &StoreItem) -> AnyElement {
    let currency = item.currency.clone().unwrap_or_default();
    let dim = |text: String| div().text_xs().text_color(theme::text_dim()).child(text);
    if item.coming_soon {
        return div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Icon::new(gpui_kit::assets::IconName::CalendarClock)
                    .size(px(12.))
                    .text_color(theme::text_dim()),
            )
            .child(dim(item
                .release
                .clone()
                .unwrap_or_else(|| t("store-soon").into())))
            .into_any_element();
    }
    if item.free {
        let free = div()
            .text_sm()
            .text_color(theme::accent())
            .child(t("store-free"));
        // whose it is, beside Steam's of the same name
        let maker = item.direct.as_ref().map(|d| dim(d.maker.clone()));
        return div()
            .flex()
            .items_center()
            .gap_2()
            .child(free)
            .children(maker)
            .into_any_element();
    }
    let Some(price) = item.price else {
        return dim(String::new()).into_any_element();
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .when(item.discount > 0, |d| {
            d.child(discount_badge(item.discount))
                .children(item.regular.map(|r| {
                    div()
                        .text_xs()
                        .line_through()
                        .text_color(theme::text_dim())
                        .child(data::money(r, &currency))
                }))
        })
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(data::money(price, &currency)),
        )
        .into_any_element()
}

/// The money on a banner or a game's page: larger.
pub(crate) fn price_tag(item: &StoreItem) -> AnyElement {
    let currency = item.currency.clone().unwrap_or_default();
    let big = |text: String| div().text_xl().font_weight(FontWeight::BOLD).child(text);
    if item.coming_soon {
        return div()
            .text_sm()
            .text_color(theme::text_dim())
            .child(match &item.release {
                Some(r) => tf("store-comes-out", &[("when", r.as_str().into())]),
                None => t("store-soon").into(),
            })
            .into_any_element();
    }
    if item.free {
        return big(t("store-free").into()).into_any_element();
    }
    let Some(price) = item.price else {
        return div().into_any_element();
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .when(item.discount > 0, |d| {
            d.child(discount_badge(item.discount))
        })
        .child(big(data::money(price, &currency)))
        .when(item.discount > 0, |d| {
            d.children(item.regular.map(|r| {
                div()
                    .text_sm()
                    .line_through()
                    .text_color(theme::text_dim())
                    .child(data::money(r, &currency))
            }))
        })
        .into_any_element()
}

pub(crate) fn discount_badge(percent: u8) -> AnyElement {
    div()
        .px_1p5()
        .rounded_md()
        .bg(theme::accent())
        .text_color(theme::on_accent())
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .child(format!("−{percent}%"))
        .into_any_element()
}

fn message(title: &str, text: &str) -> AnyElement {
    div()
        .py_16()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(theme::text_dim())
                .child(text.to_string()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(name: &str) -> StoreItem {
        StoreItem {
            name: name.into(),
            direct: Some(Direct {
                game: format!("twintail:{}", plain(name)),
                maker: "HoYoverse".into(),
            }),
            ..Default::default()
        }
    }

    fn steam(name: &str) -> StoreItem {
        StoreItem {
            name: name.into(),
            app_id: "1671200".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_search_finds_the_games_from_their_makers_first() {
        let games = ["Genshin Impact", "Honkai Impact 3rd", "Honkai: Star Rail"].map(direct);
        let names = |term: &str| -> Vec<String> {
            let found = found(&games, term).into_iter();
            found.map(|g| g.name).collect()
        };
        assert_eq!(names("genshin"), ["Genshin Impact"]);
        assert_eq!(names("honkai star"), ["Honkai: Star Rail"]);
        assert_eq!(names("Impact"), ["Genshin Impact", "Honkai Impact 3rd"]);
        assert_eq!(names("hoyoverse").len(), 3);
        assert!(names("doom").is_empty() && names(" : ").is_empty());

        let honkai = || found(&games, "honkai impact");
        let both = with(honkai(), Ok(vec![steam("Honkai Impact 3rd")])).unwrap();
        let apps: Vec<&str> = both.iter().map(|g| &*g.app_id).collect();
        assert_eq!(apps, ["", "1671200"]);
        assert_ne!(key(&both[0]), key(&both[1]));
        assert_eq!(with(honkai(), Err("offline".into())).unwrap().len(), 1);
        assert_eq!(
            with(Vec::new(), Err("offline".into())),
            Err("offline".into())
        );
    }

    #[test]
    fn another_stores_copy_isnt_the_makers() {
        let stores = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (epic, both) = (stores(&["epic"]), stores(&["epic", "twintail"]));
        let game = direct("Genshin Impact");
        assert!(!is_it(&game, "Genshin Impact", &epic));
        assert!(is_it(&game, "Genshin Impact", &both));
        assert!(is_it(&steam("Genshin Impact"), "Genshin Impact", &epic));
        assert!(!is_it(&steam("Genshin"), "Genshin Impact", &epic));
    }

    #[test]
    fn names_compare_plainly() {
        assert_eq!(super::plain("DOOM: Eternal"), "doometernal");
        assert_eq!(super::plain("Where Winds Meet"), "wherewindsmeet");
    }
}
