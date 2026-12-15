//! The Store page: a shop window to browse. Steam's front page (featured games, then rows: top
//! sellers, specials, most played, new releases, coming soon), its categories, a search, and each
//! game's own page with what every store asks for it, cheapest first. Buying happens at the seller:
//! a price opens it in the browser, and Steam's own page opens in Ludrift's Steam.

use crate::data::{self, Library};
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, EventEmitter, FontWeight, IntoElement, ObjectFit,
    ParentElement, Render, Rgba, SharedString, Subscription, Window, div, img, linear_color_stop,
    linear_gradient, prelude::*, px, relative,
};
use ludrift_core::{
    Engine, GameDetails, Prices, StoreCategory, StoreHome, StoreItem, StoreSection,
};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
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
    categories: Vec<StoreCategory>,
    /// A category's games, by its id.
    lists: HashMap<String, Asked<StoreSection>>,
    /// What a search found, by what was searched.
    results: HashMap<String, Asked<Vec<StoreItem>>>,
    /// A game's store details, by app id (`Ok(None)`: the store has none).
    details: HashMap<String, Asked<Option<GameDetails>>>,
    /// Every store's prices, by name.
    prices: HashMap<String, Asked<Prices>>,
    /// Pictures fetched into the cache: their path by URL (`None` while fetching).
    pics: HashMap<String, Option<String>>,
    /// The page of each row of the front page.
    pages: HashMap<String, usize>,
    /// The featured game shown, since when, and whether the pointer rests on it.
    feature: usize,
    feature_since: Instant,
    feature_hover: bool,
    /// The screenshot shown on a game's page.
    shot: usize,
    /// Games whose description shows whole (by app id).
    about_open: std::collections::HashSet<String>,
    /// The players of the description's clips.
    clips: crate::rich::Clips,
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
            categories: Vec::new(),
            lists: HashMap::new(),
            results: HashMap::new(),
            details: HashMap::new(),
            prices: HashMap::new(),
            pics: HashMap::new(),
            pages: HashMap::new(),
            feature: 0,
            feature_since: Instant::now(),
            feature_hover: false,
            shot: 0,
            about_open: Default::default(),
            clips: Default::default(),
            moves: 0,
            opening: false,
            error: None,
            _subscriptions: vec![subscription],
        };
        page.load_home(cx);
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
                this.categories = r.unwrap_or_default();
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
        self.shot = 0;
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
            View::Game(item) => {
                let id = item.app_id.clone();
                if !self.details.contains_key(&id) {
                    self.details.insert(id.clone(), None);
                    data::call(
                        &self.engine,
                        "storefront.details",
                        json!({ "app_id": id }),
                        cx,
                        move |this: &mut StorePage, r: Result<Option<GameDetails>, String>, cx| {
                            this.details.insert(id.clone(), Some(r));
                            cx.notify();
                        },
                    );
                }
                // nothing to compare for a free game
                if !item.free {
                    self.want_prices(item.name.clone(), cx);
                }
            }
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
                let same = r.as_ref().ok().and_then(|items| {
                    items
                        .iter()
                        .find(|i| !i.dlc && plain(&i.name) == plain(&name))
                        .cloned()
                });
                match same {
                    Some(item) => this.go(View::Game(Box::new(item)), cx),
                    None => this.go(View::Prices(name.clone()), cx),
                }
            },
        );
    }

    /// Stops the description's clips (the page isn't shown).
    pub fn stop_clips(&mut self) {
        self.clips = Default::default();
    }

    /// A picture's local path, once fetched (asks for it the first time).
    fn pic(&mut self, url: Option<&String>, cx: &mut Context<Self>) -> Option<String> {
        let url = url?;
        if let Some(path) = self.pics.get(url) {
            return path.clone();
        }
        self.pics.insert(url.clone(), None);
        let key = url.clone();
        data::call(
            &self.engine,
            "art.fetch",
            json!({ "url": url }),
            cx,
            move |this: &mut StorePage, r: Result<serde_json::Value, String>, cx| {
                if let Some(path) = r.ok().and_then(|v| v["path"].as_str().map(String::from)) {
                    this.pics.insert(key.clone(), Some(path));
                    cx.notify();
                }
            },
        );
        None
    }

    /// The library game of the same name: its id and whether it's installed.
    fn owned(&self, name: &str, cx: &gpui_kit::App) -> Option<(i64, bool)> {
        let name = plain(name);
        self.library
            .read(cx)
            .games
            .iter()
            .find(|g| plain(&g.name) == name)
            .map(|g| (g.id, g.installed))
    }

    /// Opens a game's page in Ludrift's Steam.
    fn open_in_steam(&mut self, app_id: &str, cx: &mut Context<Self>) {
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
        let pic = self.pic(item.capsule.as_ref().or(item.header.as_ref()), cx);
        let owned = self.owned(&item.name, cx);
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
                    .bg(theme::control())
                    .children(pic.map(|p| {
                        img(PathBuf::from(p))
                            .size_full()
                            .rounded_md()
                            .object_fit(ObjectFit::Cover)
                    }))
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
            .child(div().px_0p5().text_sm().truncate().child(item.name.clone()))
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
        let pic = self.pic(item.hero.as_ref().or(item.capsule.as_ref()), cx);
        let side = self.pic(item.capsule.as_ref(), cx);
        let owned = self.owned(&item.name, cx);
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
            Button::new(id)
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
                        .children(pic.map(|p| {
                            img(PathBuf::from(p))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .rounded_xl()
                                .object_fit(ObjectFit::Cover)
                        }))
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
                        .children(side.filter(|_| item.hero.is_some()).map(|p| {
                            div()
                                .absolute()
                                .right(px(28.))
                                .bottom(px(28.))
                                .w(px(280.))
                                .aspect_ratio(CAPSULE)
                                .rounded_lg()
                                .overflow_hidden()
                                .shadow_lg()
                                .child(
                                    img(PathBuf::from(p))
                                        .size_full()
                                        .rounded_lg()
                                        .object_fit(ObjectFit::Cover),
                                )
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
        let chips = self.categories.iter().map(|c| {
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
            Button::new(SharedString::from(format!("{id}-{}", section.id)))
                .ghost()
                .small()
                .icon(icon)
                .disabled(disabled)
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
                        Button::new(SharedString::from(format!("row-all-{}", section.id)))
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
        let home = match &self.home {
            None => return vec![message(t("store-loading"), "")],
            Some(Err(e)) => return vec![message(t("store-unread-home"), &e.clone())],
            Some(Ok(h)) => h.clone(),
        };
        let mut out = Vec::new();
        out.extend(self.featured(&home.featured, cx));
        if !self.categories.is_empty() {
            out.push(self.category_chips(cx));
        }
        for section in &home.sections {
            out.push(self.row(section, per_row, cx));
        }
        out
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
        match items {
            None => out.push(message(t("store-loading"), "")),
            Some(Err(e)) => out.push(message(t("store-unread"), &e)),
            Some(Ok(items)) if items.is_empty() => out.push(message(t("store-nothing"), "")),
            Some(Ok(items)) => out.push(self.grid("list", &items, per_row, cx)),
        }
        out
    }

    /// A game's page in the shop window.
    fn game(
        &mut self,
        item: &StoreItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let details = self
            .details
            .get(&item.app_id)
            .cloned()
            .flatten()
            .and_then(|r| r.ok())
            .flatten();
        let hero = self.pic(item.hero.as_ref().or(item.capsule.as_ref()), cx);
        let owned = self.owned(&item.name, cx);
        let ground = theme::ground();
        let mut out = Vec::new();

        // the banner: its art, its name, who made it
        let by = details
            .as_ref()
            .map(|d| d.developers.join(", "))
            .filter(|d| !d.is_empty());
        let rating = details.as_ref().and_then(|d| d.player_rating.clone());
        out.push(
            div()
                .relative()
                .w_full()
                .h(px(260.))
                .rounded_xl()
                .overflow_hidden()
                .bg(theme::card())
                .children(hero.map(|p| {
                    img(PathBuf::from(p))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded_xl()
                        .object_fit(ObjectFit::Cover)
                }))
                .child(div().absolute().inset_0().rounded_xl().bg(linear_gradient(
                    180.,
                    linear_color_stop(Rgba { a: 0., ..ground }, 0.3),
                    linear_color_stop(Rgba { a: 0.95, ..ground }, 1.),
                )))
                .child(
                    div()
                        .absolute()
                        .left(px(24.))
                        .right(px(24.))
                        .bottom(px(20.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_3xl()
                                .font_weight(FontWeight::BOLD)
                                .child(item.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .text_sm()
                                .text_color(theme::text_dim())
                                .children(by)
                                .children(item.release.clone())
                                .children(rating.map(|r| {
                                    let words = r
                                        .summary
                                        .clone()
                                        .unwrap_or_else(|| format!("{:.1} ★", r.stars));
                                    div().text_color(theme::accent()).child(words)
                                })),
                        ),
                )
                .into_any_element(),
        );

        // the pictures and the words at the left; buying and the facts at the right
        let left = self.game_media(details.as_ref(), cx);
        let about = details.as_ref().filter(|d| !d.about.is_empty()).map(|d| {
            let open = self.about_open.contains(&item.app_id);
            let shown = if open {
                d.about.len()
            } else {
                crate::rich::fold(&d.about)
            };
            let clips = &mut self.clips;
            let blocks = crate::rich::render(
                "store-about",
                &d.about[..shown],
                &mut |i, block, cx| clips.element("store-clip", i, block, cx),
                cx,
            );
            let app_id = item.app_id.clone();
            let this = cx.entity().downgrade();
            let more = (shown < d.about.len()).then(|| {
                crate::pages::read_more("store-about-more", move |cx| {
                    this.update(cx, |s, cx| {
                        s.about_open.insert(app_id.clone());
                        cx.notify();
                    })
                    .ok();
                })
            });
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading(IconName::BookOpen.into(), t("store-about")))
                .children(blocks)
                .children(more)
        });
        let buy = self.buy_card(item, owned, cx);
        let facts = facts_card(item, details.as_ref());
        let wide = window.viewport_size().width > px(1100.);
        let side = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(buy)
            .child(facts)
            .when(wide, |d| d.w(px(340.)).flex_none());
        let main = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_5()
            .children(left)
            .children(about);
        out.push(if wide {
            div()
                .flex()
                .items_start()
                .gap_5()
                .child(main)
                .child(side)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(side)
                .child(main)
                .into_any_element()
        });
        out
    }

    /// A game's screenshots: one large, the rest small below it.
    fn game_media(
        &mut self,
        details: Option<&GameDetails>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shots: Vec<String> = details?.screenshots.iter().take(16).cloned().collect();
        if shots.is_empty() {
            return None;
        }
        let shown = self.shot.min(shots.len() - 1);
        let big = self.pic(shots.get(shown), cx);
        let thumbs: Vec<AnyElement> = shots
            .iter()
            .enumerate()
            .map(|(i, url)| {
                let pic = self.pic(Some(url), cx);
                div()
                    .id(("store-shot", i))
                    .w(px(112.))
                    .h(px(63.))
                    .flex_none()
                    .rounded_md()
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(theme::control())
                    .border_2()
                    .border_color(if i == shown {
                        theme::accent()
                    } else {
                        gpui_kit::transparent_black().into()
                    })
                    .children(pic.map(|p| {
                        img(PathBuf::from(p))
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shot = i;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .rounded_lg()
                        .overflow_hidden()
                        .bg(gpui_kit::black())
                        .children(big.map(|p| {
                            img(PathBuf::from(p))
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                        })),
                )
                .child(
                    div()
                        .id("store-shots")
                        .flex()
                        .gap_2()
                        .overflow_x_scroll()
                        .children(thumbs),
                )
                .into_any_element(),
        )
    }

    /// What it costs, in the library or not, and every store's price.
    fn buy_card(
        &mut self,
        item: &StoreItem,
        owned: Option<(i64, bool)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app_id = item.app_id.clone();
        let steam_button = Button::new("store-open-steam")
            .small()
            .icon(Icon::new(gpui_kit::assets::IconName::AppWindow))
            .label(t("store-open-in-steam"))
            .tooltip(t("store-open-in-steam-tip"))
            .loading(self.opening)
            .disabled(self.opening)
            .on_click(cx.listener(move |this, _, _, cx| this.open_in_steam(&app_id, cx)));
        let mine = owned.map(|(id, installed)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_lg()
                .bg(theme::control())
                .child(
                    Icon::new(gpui_kit::assets::IconName::Library)
                        .size(px(16.))
                        .text_color(theme::accent()),
                )
                .child(div().flex_1().text_sm().child(if installed {
                    t("store-installed-long")
                } else {
                    t("store-in-library-long")
                }))
                .child(
                    Button::new("store-show-in-library")
                        .primary()
                        .small()
                        .label(t("store-show"))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ShowInLibrary(id)))),
                )
        });
        let prices = (!item.free).then(|| self.prices_list(&item.name));
        let card = crate::help::card().p_4().gap_3();
        card.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().child(price_tag(item)))
                .children(item.deck.clone().map(|d| {
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(tf("store-deck", &[("rating", d.into())]))
                })),
        )
        .children(mine)
        .child(div().flex().gap_2().child(steam_button))
        .children(
            self.error
                .clone()
                .map(|e| div().text_xs().text_color(theme::danger()).child(e)),
        )
        .children(prices.map(|p| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().h(px(1.)).bg(theme::edge()))
                .child(p)
        }))
        .into_any_element()
    }

    /// Every store's price for a name, cheapest first.
    fn prices_list(&self, name: &str) -> AnyElement {
        let body = match self.prices.get(name) {
            None | Some(None) => div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("store-looking"))
                .into_any_element(),
            Some(Some(Err(e))) => div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(tf("store-prices-unread", &[("error", e.as_str().into())]))
                .into_any_element(),
            Some(Some(Ok(p))) if p.offers.is_empty() => div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(t("store-no-offers"))
                .into_any_element(),
            Some(Some(Ok(p))) => {
                crate::offers::Offers::new("store-offers", p, MAX_OFFERS).into_any_element()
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
            .child(body)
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
            View::Section(id) => {
                let section = match &self.home {
                    Some(Ok(h)) => h.sections.iter().find(|s| s.id == id).cloned(),
                    _ => None,
                };
                match section {
                    Some(s) => self.list(s.title, Some(Ok(s.items)), per_row, cx),
                    None => vec![message(t("store-nothing"), "")],
                }
            }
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
                let items = self.results.get(&term).cloned().flatten();
                self.list(
                    tf("store-results", &[("term", term.as_str().into())]),
                    items,
                    per_row,
                    cx,
                )
            }
            View::Game(item) => self.game(&item, window, cx),
            View::Prices(name) => self.prices_only(&name),
        };
        // clips not on this view stop
        self.clips.sweep();
        let at_home = self.view == View::Home;
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_6()
            .pt_4()
            .pb_3()
            .when(!at_home, |d| {
                d.child(
                    Button::new("store-back")
                        .ghost()
                        .small()
                        .icon(IconName::ArrowLeft)
                        .tooltip(t("store-back"))
                        .disabled(self.back.is_empty())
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
            );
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

/// A name as compared: lower case, letters and digits only ("DOOM: Eternal" is "doometernal").
fn plain(name: &str) -> String {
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
        return div()
            .text_sm()
            .text_color(theme::accent())
            .child(t("store-free"))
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
fn price_tag(item: &StoreItem) -> AnyElement {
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

fn discount_badge(percent: u8) -> AnyElement {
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

/// Who made it, when, what kind, how it runs here.
fn facts_card(item: &StoreItem, details: Option<&GameDetails>) -> AnyElement {
    let line = |label: &'static str, value: String| {
        div()
            .flex()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .text_color(theme::text_dim())
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    };
    let mut lines = Vec::new();
    if let Some(d) = details {
        if !d.developers.is_empty() {
            lines.push(line(t("store-developer"), d.developers.join(", ")));
        }
        if !d.publishers.is_empty() {
            lines.push(line(t("store-publisher"), d.publishers.join(", ")));
        }
        if !d.genres.is_empty() {
            lines.push(line(t("store-genres"), d.genres.join(", ")));
        }
    }
    if let Some(r) = item
        .release
        .clone()
        .or_else(|| details.and_then(|d| d.release_date.clone()))
    {
        lines.push(line(t("store-release"), r));
    }
    let mut chips: Vec<AnyElement> = Vec::new();
    if item.linux {
        chips.push(small_chip(t("store-linux")));
    }
    if let Some(tier) = details.and_then(|d| d.protondb_tier.clone()) {
        chips.push(crate::pages::protondb_chip(
            &tier,
            (format!("steam:{}", item.app_id), item.name.clone()),
        ));
    }
    crate::help::card()
        .p_4()
        .gap_2()
        .children(lines)
        .when(!chips.is_empty(), |d| {
            d.child(div().pt_1().flex().flex_wrap().gap_2().children(chips))
        })
        .into_any_element()
}

fn small_chip(text: &str) -> AnyElement {
    div()
        .px_2()
        .py(px(3.))
        .rounded_full()
        .border_1()
        .border_color(theme::edge())
        .text_xs()
        .child(text.to_string())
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
    #[test]
    fn names_compare_plainly() {
        assert_eq!(super::plain("DOOM: Eternal"), "doometernal");
        assert_eq!(super::plain("Where Winds Meet"), "wherewindsmeet");
    }
}
