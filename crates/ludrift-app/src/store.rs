//! The Store page: a shop window to browse. Steam's front page (featured games, then rows: top
//! sellers, specials, most played, new releases, coming soon), its categories, a search, and each
//! game's own page with what every store asks for it, cheapest first. Buying happens at the seller:
//! a price opens it in the browser, and Steam's own page opens in Ludrift's Steam. The games Ludrift
//! gets straight from their makers have a row of their own, and Get installs them. A right click on
//! a game's card offers what its page does; a whole list can be sorted and narrowed (`store_sift`).

use crate::controls::{self, Off as _};
use crate::data::{self, Library};
use crate::fade;
use crate::finding::{self, Name, Search};
use crate::help;
use crate::i18n::{t, tf};
use crate::menus;
use crate::shapes;
use crate::store_sift::{self, Has, Sift};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Pixels, Point, Render, Rgba, ScrollHandle, SharedString, Subscription, Task,
    WeakEntity, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px, relative,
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
/// How long typing pauses before what's typed is searched.
const TYPING_PAUSE: Duration = Duration::from_millis(400);
/// The least that's searched while typing (Enter searches less).
const TYPED_LEAST: usize = 2;
/// A search's sort and filters, kept while its words change.
const SEARCH_LIST: &str = "search";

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
    /// Every store's price: of a card's game, or of a name the shop window doesn't know (a game
    /// from elsewhere). `game` is what `prices.compare` is asked for.
    Prices {
        name: String,
        game: String,
    },
}

/// A list of games under a title.
enum List {
    /// A row of the front page, whole, by its id.
    Row(String),
    Category(String),
    /// What a search found. `stale`: the last one's, while this one's comes. `unread`: why Steam
    /// couldn't be searched, when only the makers' games are there.
    Search {
        term: String,
        stale: bool,
        unread: Option<String>,
    },
}

impl List {
    /// Where its sort and filters are kept.
    fn key(&self) -> String {
        match self {
            List::Row(id) => format!("row:{id}"),
            List::Category(id) => format!("category:{id}"),
            List::Search { .. } => SEARCH_LIST.into(),
        }
    }
}

/// Something asked for: `None` while it comes.
type Asked<T> = Option<Result<T, String>>;

pub struct StorePage {
    engine: Arc<Engine>,
    library: Entity<Library>,
    /// Which of the library's games is which of the Store's.
    owned: Owned,
    search: Entity<InputState>,
    view: View,
    /// Where Back goes, each with how far down it was.
    back: Vec<(View, Point<Pixels>)>,
    /// How far down the view is (a game's page has the window's own).
    scroll: ScrollHandle,
    home: Asked<StoreHome>,
    /// The games Ludrift gets straight from their makers; `None` while they come.
    direct: Option<Vec<StoreItem>>,
    /// `None` while they come.
    categories: Option<Vec<StoreCategory>>,
    /// A category's games, by its id.
    lists: HashMap<String, Asked<StoreSection>>,
    /// What a search found, by what was searched.
    results: HashMap<String, Asked<Vec<StoreItem>>>,
    /// What the last search found: shown, faint, while the next one comes.
    last_found: Vec<StoreItem>,
    /// What's typed, waiting for a pause before it's searched.
    typing: Option<Task<()>>,
    /// The sort and filters of each list, by [`List::key`].
    sifts: HashMap<String, Sift>,
    /// Every store's prices, by what was asked for.
    prices: HashMap<String, Asked<Prices>>,
    /// The page of each row of the front page.
    pages: HashMap<String, usize>,
    /// The featured game shown, since when, and whether the pointer rests on it.
    feature: usize,
    feature_since: Instant,
    feature_hover: bool,
    /// What a button or a menu set going (its words), and what went wrong.
    busy: Option<&'static str>,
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
        let subscription =
            cx.subscribe_in(
                &search,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => this.typed(window, cx),
                    InputEvent::PressEnter { .. } => {
                        let term = state.read(cx).value().trim().to_string();
                        if !term.is_empty() {
                            this.search_for(term, cx);
                        }
                    }
                    _ => {}
                },
            );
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
        let listed = cx.observe(&library, |this, library, cx| {
            if this.owned.read(library.read(cx)) {
                cx.notify();
            }
        });
        let mut owned = Owned::default();
        owned.read(library.read(cx));
        let page = StorePage {
            engine,
            library,
            owned,
            search,
            view: View::Home,
            back: Vec::new(),
            scroll: ScrollHandle::new(),
            home: None,
            direct: None,
            categories: None,
            lists: HashMap::new(),
            results: HashMap::new(),
            last_found: Vec::new(),
            typing: None,
            sifts: HashMap::new(),
            prices: HashMap::new(),
            pages: HashMap::new(),
            feature: 0,
            feature_since: Instant::now(),
            feature_hover: false,
            busy: None,
            error: None,
            _subscriptions: vec![subscription, listed],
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

    /// The next featured game, when its time is up (not while the pointer rests on it or a menu is
    /// open, nor when the desktop asks for less motion).
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Home
            || self.feature_hover
            // its menu stays on the game it was opened on
            || menus::open()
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
        // what was still being typed doesn't pull away from where this goes
        self.typing = None;
        if view == self.view {
            return;
        }
        let at = self.scroll.offset();
        self.back
            .push((std::mem::replace(&mut self.view, view), at));
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.arrive(cx);
    }

    /// The view before, as far down as it was.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((view, at)) = self.back.pop() {
            self.view = view;
            self.scroll.set_offset(at);
            self.fill_search(window, cx);
            self.arrive(cx);
        }
    }

    fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.back.clear();
        self.view = View::Home;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.fill_search(window, cx);
        self.arrive(cx);
    }

    /// The keyboard goes to the search box.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// The search box says what's shown: a search's words, nothing on a list. A game's page and its
    /// prices leave it as it is.
    fn fill_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.typing = None;
        let term = match &self.view {
            View::Search(term) => term.clone(),
            View::Game(_) | View::Prices { .. } => return,
            _ => String::new(),
        };
        self.search
            .update(cx, |s, cx| s.set_value(term, window, cx));
    }

    /// What's typed is searched once typing pauses; an emptied box leaves the results.
    fn typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let term = self.search.read(cx).value().trim().to_string();
        self.typing = None;
        if term.is_empty() {
            self.leave_search(window, cx);
        } else if term.chars().count() >= TYPED_LEAST {
            self.typing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TYPING_PAUSE).await;
                this.update(cx, |this, cx| this.search_for(term, cx)).ok();
            }));
        }
    }

    /// Shows a search's results. A search that's already shown changes: Back leaves all of it.
    fn search_for(&mut self, term: String, cx: &mut Context<Self>) {
        self.typing = None;
        if let View::Search(shown) = &mut self.view {
            if *shown != term {
                *shown = term;
                self.scroll.set_offset(point(px(0.), px(0.)));
                self.arrive(cx);
            }
            return;
        }
        // a new search: nothing left out, nothing of the one before
        self.sifts.remove(SEARCH_LIST);
        self.last_found.clear();
        self.go(View::Search(term), cx);
    }

    /// From a search's results back to what was there before it.
    fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.view, View::Search(_)) {
            self.go_back(window, cx);
        }
    }

    /// Changes a list's sort or filters.
    pub(crate) fn sift(
        &mut self,
        key: &str,
        change: impl FnOnce(&mut Sift),
        cx: &mut Context<Self>,
    ) {
        change(self.sifts.entry(key.to_string()).or_default());
        cx.notify();
    }

    /// Asks for what the view shows, once; again when it couldn't be read.
    fn arrive(&mut self, cx: &mut Context<Self>) {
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
                if matches!(self.lists.get(&id), Some(Some(Err(_)))) {
                    self.lists.remove(&id);
                }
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
                if matches!(self.results.get(&term), Some(Some(Err(_)))) {
                    self.results.remove(&term);
                }
                if !self.results.contains_key(&term) {
                    self.results.insert(term.clone(), None);
                    data::call(
                        &self.engine,
                        "storefront.search",
                        json!({ "term": term }),
                        cx,
                        move |this: &mut StorePage, r: Result<Vec<StoreItem>, String>, cx| {
                            let direct = found(this.direct.as_deref().unwrap_or_default(), &term);
                            if let Ok(all) = with(direct, r.clone()) {
                                this.last_found = all;
                            }
                            this.results.insert(term.clone(), Some(r));
                            cx.notify();
                        },
                    );
                }
            }
            // the library asks for what a game's page shows
            View::Game(_) => {}
            View::Prices { game, .. } => self.want_prices(game, cx),
        }
        cx.notify();
    }

    fn want_prices(&mut self, game: String, cx: &mut Context<Self>) {
        if matches!(self.prices.get(&game), Some(Some(Err(_)))) {
            self.prices.remove(&game);
        }
        if self.prices.contains_key(&game) {
            return;
        }
        self.prices.insert(game.clone(), None);
        data::call(
            &self.engine,
            "prices.compare",
            json!({ "game": game }),
            cx,
            move |this: &mut StorePage, r: Result<Prices, String>, cx| {
                this.prices.insert(game.clone(), Some(r));
                cx.notify();
            },
        );
    }

    /// Opens the page of a game by name (from a game's page in the library): its shop window page
    /// when the store knows it by that name, else every store's prices for the name.
    pub fn show(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.typing = None;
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
                let wanted = same(&name);
                let same = all.find(|i| !i.dlc && same(&i.name) == wanted).cloned();
                match same {
                    Some(item) => this.go(View::Game(Box::new(item)), cx),
                    None => this.go(
                        View::Prices {
                            name: name.clone(),
                            game: name.clone(),
                        },
                        cx,
                    ),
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
        let game = self.owned.find(item, &self.library.read(cx).games)?;
        Some((game.id, game.installed))
    }

    /// Puts a game that comes straight from its maker in the library, shows it there, and asks where
    /// to install it.
    pub(crate) fn get(&mut self, direct: &Direct, cx: &mut Context<Self>) {
        // a menu opened before the button was pressed still offers it
        if self.busy.is_some() {
            return;
        }
        #[derive(serde::Deserialize)]
        struct There {
            id: i64,
        }
        self.busy = Some(t("store-busy-adding"));
        self.error = None;
        data::call(
            &self.engine,
            "direct.add",
            json!({ "game": direct.game }),
            cx,
            |this: &mut StorePage, r: Result<There, String>, cx| {
                this.busy = None;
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
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(t("store-busy-steam"));
        self.error = None;
        data::call(
            &self.engine,
            "steam.open-page",
            json!({ "app_id": app_id }),
            cx,
            |this: &mut StorePage, r: Result<serde_json::Value, String>, cx| {
                this.busy = None;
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
        let card = div()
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
                            .child(owned_badge(installed))
                    })),
            )
            .child(
                controls::line("name", item.name.clone())
                    .px_0p5()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(div().px_0p5().flex().child(price_line(item)));
        with_menu(card, item, cx.entity().downgrade())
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
                // (with a card's margins, so the others are as wide as those above)
                cards.push(div().flex_1().min_w_0().p_1p5().into_any_element());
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
        let dots = items.iter().enumerate().map(|(i, game)| {
            let dot = div()
                .id(("feature-dot", i))
                .h(px(6.))
                .w(px(if i == self.feature { 22. } else { 6. }))
                .rounded_full()
                .cursor_pointer()
                .bg(if i == self.feature {
                    theme::accent()
                } else {
                    Rgba {
                        a: 0.6,
                        ..theme::text_dim()
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| this.show_feature(i, cx)));
            help::hover(dot, game.name.clone())
        });
        let arrow = |id: &'static str, icon: IconName, to: usize, tip: &'static str| {
            controls::button(id)
                .ghost()
                .icon(icon)
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_feature(to, cx)
                }))
        };
        let prev = arrow(
            "feature-prev",
            IconName::ChevronLeft,
            (self.feature + count - 1) % count,
            t("store-featured-previous"),
        );
        let next = arrow(
            "feature-next",
            IconName::ChevronRight,
            (self.feature + 1) % count,
            t("store-featured-next"),
        );
        let banner = div()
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
            .on_click(
                cx.listener(move |this, _, _, cx| this.go(View::Game(Box::new(open.clone())), cx)),
            )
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
                linear_color_stop(Rgba { a: 0.95, ..ground }, 0.2),
                linear_color_stop(Rgba { a: 0., ..ground }, 0.75),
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
                    .children(
                        item.release
                            .clone()
                            .map(|r| div().text_sm().text_color(theme::text_soft()).child(r)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(price_tag(&item))
                            .children(owned.map(|(_, installed)| owned_badge(installed))),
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
            });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(with_menu(banner, &item, cx.entity().downgrade()))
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
        let turn = |id: &str, icon: IconName, to: usize, disabled: bool, tip: &'static str| {
            let key = section.id.clone();
            controls::button(SharedString::from(format!("{id}-{}", section.id)))
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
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
            t("store-row-previous"),
        );
        let next = turn(
            "row-next",
            IconName::ChevronRight,
            page + 1,
            page + 1 >= pages,
            t("store-row-next"),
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
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(heading(section_icon(&section.id), section.title.clone()))
                            .children(
                                (section.id == DIRECT)
                                    .then(|| info("store-direct-row-info", t("store-direct-help"))),
                            ),
                    )
                    .child(
                        controls::button(SharedString::from(format!("row-all-{}", section.id)))
                            .ghost()
                            .small()
                            .label(tf(
                                "store-see-all",
                                &[("count", section.items.len().into())],
                            ))
                            .tooltip(t("store-see-all-tip"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.go(View::Section(whole.clone()), cx)
                            })),
                    )
                    // (all of them there: nothing to turn to)
                    .when(pages > 1, |d| d.child(prev).child(next)),
            )
            .child(grid)
            .into_any_element()
    }

    fn home(&mut self, per_row: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let direct = self.section(DIRECT).map(|s| self.row(&s, per_row, cx));
        let home = match &self.home {
            None => return vec![coming("store-home", None, move || home_shape(per_row))],
            Some(Err(e)) => {
                let again = again("store-home-again", cx);
                let unread = message(
                    Lucide::TriangleAlert,
                    t("store-unread-home"),
                    e,
                    Some(again),
                );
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

    /// A list of games under a title: a whole row, a category, a search, as it's sorted and
    /// narrowed.
    fn list(
        &mut self,
        list: List,
        title: String,
        items: Asked<Vec<StoreItem>>,
        per_row: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let key = list.key();
        let sift = self.sifts.get(&key).copied().unwrap_or_default();
        let page = cx.entity().downgrade();
        let owned = |i: &StoreItem| self.owned(i, cx).is_some();
        let has = match &items {
            Some(Ok(items)) => Some((Has::of(items, owned), items.len())),
            _ => None,
        };
        let shown = items.map(|r| r.map(|all| (sift.apply(&all, owned), all.len())));
        let search = matches!(list, List::Search { .. });
        let stale = matches!(list, List::Search { stale: true, .. });

        let count: Option<SharedString> = match &shown {
            _ if stale => Some(t("store-searching").into()),
            Some(Ok((shown, all))) if *all > 0 => Some(
                match (sift.narrows(), search) {
                    (true, _) => tf(
                        "store-count-shown",
                        &[("shown", shown.len().into()), ("count", (*all).into())],
                    ),
                    (false, true) => tf("store-count-results", &[("count", (*all).into())]),
                    (false, false) => tf("store-count-games", &[("count", (*all).into())]),
                }
                .into(),
            ),
            _ => None,
        };
        // what the sorting and the filters act on (nothing to say where there are none)
        let of = has.as_ref().and_then(|(_, all)| match &list {
            List::Row(id) if id == DIRECT => Some(SharedString::from(t("store-direct-help"))),
            _ if *all < 2 => None,
            List::Row(_) => Some(tf("store-of-row", &[("count", (*all).into())]).into()),
            List::Category(_) => Some(tf("store-of-category", &[("count", (*all).into())]).into()),
            List::Search { .. } => Some(t("store-of-search").into()),
        });
        let has_currency = has
            .as_ref()
            .map(|(has, _)| has.currency().to_string())
            .unwrap_or_default();
        let buttons = has
            .filter(|(_, all)| *all > 1)
            .map(|(has, _)| store_sift::buttons(&page, &key, sift, has, search));
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            // a title is never cut for the sake of the count
            .child(
                div().min_w_0().child(
                    controls::line("list-title", title)
                        .text_2xl()
                        .font_weight(FontWeight::BOLD),
                ),
            )
            .children(count.map(|c| {
                div()
                    .flex_none()
                    .pt_1()
                    .text_sm()
                    .text_color(theme::text_soft())
                    .child(c)
            }))
            .children(of.map(|words| div().pt_1().child(info("store-list-info", words))))
            .child(div().flex_1())
            .children(buttons);
        let mut out = vec![
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .children(store_sift::chips(&page, &key, sift, &has_currency))
                .into_any_element(),
        ];

        if let List::Search {
            unread: Some(e), ..
        } = &list
        {
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .text_color(theme::warning())
                    .child(Icon::new(Lucide::TriangleAlert).size(px(14.)).flex_none())
                    .child(
                        controls::line(
                            "search-unread",
                            tf("store-search-partial", &[("error", e.as_str().into())]),
                        )
                        .flex_1(),
                    )
                    .child(again("store-search-again", cx))
                    .into_any_element(),
            );
        }
        let body = shown.map(|shown| match shown {
            Err(e) => {
                let title = match search {
                    true => t("store-unread-search"),
                    false => t("store-unread"),
                };
                message(
                    Lucide::TriangleAlert,
                    title,
                    &e,
                    Some(again("store-list-again", cx)),
                )
            }
            Ok((_, 0)) => match &list {
                List::Search { term, .. } => message(
                    Lucide::Search,
                    &tf("store-nothing-found", &[("term", term.as_str().into())]),
                    t("store-nothing-found-try"),
                    Some(
                        controls::button("store-search-clear")
                            .outline()
                            .small()
                            .label(t("store-search-clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search.update(cx, |s, cx| s.set_value("", window, cx));
                                this.leave_search(window, cx);
                            })),
                    ),
                ),
                _ => message(Lucide::Store, t("store-nothing"), "", None),
            },
            Ok((shown, _)) if shown.is_empty() => {
                let page = page.clone();
                let key = key.clone();
                let clear = controls::button("store-filters-clear")
                    .outline()
                    .small()
                    .label(t("store-filters-clear"))
                    .on_click(move |_, _, cx| {
                        page.update(cx, |p, cx| p.sift(&key, Sift::clear, cx)).ok();
                    });
                message(Lucide::Funnel, t("store-filtered-out"), "", Some(clear))
            }
            Ok((shown, _)) => self.grid("list", &shown, per_row, cx),
        });
        let grid = coming("store-list", body, move || grid_shape(per_row, 4));
        out.push(match stale {
            true => div().opacity(0.45).child(grid).into_any_element(),
            false => grid,
        });
        out
    }

    /// Every store's price for a game, cheapest first.
    fn prices_list(&mut self, game: &str, cx: &mut Context<Self>) -> AnyElement {
        let body = match self.prices.get(game) {
            None | Some(None) => None,
            Some(Some(Err(e))) => Some(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .text_sm()
                    .text_color(theme::text_soft())
                    .child(tf("store-prices-unread", &[("error", e.as_str().into())]))
                    .child(again("store-prices-again", cx))
                    .into_any_element(),
            ),
            Some(Some(Ok(p))) if p.offers.is_empty() => Some(
                div()
                    .text_sm()
                    .text_color(theme::text_soft())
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

    /// Prices alone: a card's, or those of a game the shop window doesn't know.
    fn prices_only(&mut self, name: &str, game: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            div()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .child(name.to_string())
                .into_any_element(),
            crate::help::card()
                .max_w(px(560.))
                .p_4()
                .child(self.prices_list(game, cx))
                .into_any_element(),
        ]
    }

    /// What a menu's or a card's action is doing, or why it didn't work.
    fn notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = div().flex().items_center().gap_2().px_6().pb_2().text_sm();
        if let Some(e) = &self.error {
            let close = controls::button("store-error-close")
                .ghost()
                .xsmall()
                .icon(IconName::Close)
                .tooltip(t("store-dismiss"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.error = None;
                    cx.notify();
                }));
            return Some(
                line.text_color(theme::danger())
                    .child(Icon::new(Lucide::TriangleAlert).size(px(14.)).flex_none())
                    .child(controls::line("store-error", e.clone()).flex_1())
                    .child(close)
                    .into_any_element(),
            );
        }
        let busy = self.busy?;
        Some(
            line.text_color(theme::text_soft())
                .child(busy)
                .into_any_element(),
        )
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
                Some(s) => self.list(List::Row(id), s.title, Some(Ok(s.items)), per_row, cx),
                // opened from outside, before the games are read
                None if id == DIRECT && self.direct.is_none() => {
                    let title = t("store-direct").into();
                    self.list(List::Row(id), title, None, per_row, cx)
                }
                None => vec![message(Lucide::Store, t("store-nothing"), "", None)],
            },
            View::Category { id, name } => {
                let items = self
                    .lists
                    .get(&id)
                    .cloned()
                    .flatten()
                    .map(|r| r.map(|s| s.items));
                self.list(List::Category(id), name, items, per_row, cx)
            }
            View::Search(term) => {
                let steam = self.results.get(&term).cloned().flatten();
                let direct = found(self.direct.as_deref().unwrap_or_default(), &term);
                let unread = match &steam {
                    Some(Err(e)) if !direct.is_empty() => Some(e.clone()),
                    _ => None,
                };
                let stale = steam.is_none() && !self.last_found.is_empty();
                let items = match steam {
                    None if stale => Some(Ok(self.last_found.clone())),
                    steam => steam.map(|r| with(direct, r)),
                };
                let title = tf("store-results", &[("term", term.as_str().into())]);
                let list = List::Search {
                    term,
                    stale,
                    unread,
                };
                self.list(list, title, items, per_row, cx)
            }
            // the shell draws a game's page (as the library's)
            View::Game(_) => Vec::new(),
            View::Prices { name, game } => self.prices_only(&name, &game, cx),
        };
        let header = self.header(cx);
        let notice = self.notice(cx);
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
            .children(notice)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("store-body")
                            .size_full()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .gap_6()
                                    .px_6()
                                    .pb_6()
                                    .children(body),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll),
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
        (self.busy.is_some(), self.error.clone())
    }

    /// Back, the Store's name (home) and the search.
    pub(crate) fn header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let at_home = self.view == View::Home;
        let title = div()
            .id("store-title")
            .text_lg()
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.go_home(window, cx)))
            .child(t("store-title"));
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
                        .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
                )
            })
            .child(help::hover(title, t("store-home-tip")))
            .child(div().flex_1())
            .child(
                controls::button("store-redeem")
                    .ghost()
                    .small()
                    .icon(Lucide::KeyRound)
                    .label(t("redeem-title"))
                    .tooltip(t("redeem-tip"))
                    .on_click(|_, window, cx| {
                        if let Some(shell) = crate::goto::shell(cx) {
                            shell.update(cx, |s, cx| s.redeem(window, cx)).ok();
                        }
                    }),
            )
            .child(
                div()
                    .w(px(380.))
                    // Escape empties the box first, then does what it does elsewhere
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        if this.search.read(cx).value().is_empty() {
                            cx.propagate();
                            return;
                        }
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        this.typing = None;
                        this.leave_search(window, cx);
                        cx.notify();
                    }))
                    .child(
                        Input::new(&self.search)
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    ),
            )
            .into_any_element()
    }
}

/// Gives a card (or the banner) of `item` its right-click menu.
fn with_menu(
    card: gpui_kit::Stateful<gpui_kit::Div>,
    item: &StoreItem,
    page: WeakEntity<StorePage>,
) -> AnyElement {
    let item = item.clone();
    menus::context(card, move |menu, _, cx| game_menu(menu, &item, &page, cx)).into_any_element()
}

/// What can be done with a game: open its page (as a click does), get it or show it in the library
/// (as its page's buttons do), its prices, its page at Steam, its link and name.
fn game_menu(
    menu: PopupMenu,
    item: &StoreItem,
    page: &WeakEntity<StorePage>,
    cx: &mut App,
) -> PopupMenu {
    let Some((owned, busy)) = page.upgrade().map(|p| {
        let page = p.read(cx);
        (page.owned(item, cx), page.busy.is_some())
    }) else {
        return menu;
    };
    let act =
        |icon: Lucide, words: &'static str| controls::menu_item(Icon::new(icon), words, false);
    let on = |act: fn(&mut StorePage, &StoreItem, &mut Context<StorePage>)| {
        let (page, item) = (page.clone(), item.clone());
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            page.update(cx, |p, cx| act(p, &item, cx)).ok();
        }
    };
    let mut menu = menu.item(
        act(Lucide::Eye, t("store-menu-open")).on_click(on(|p, item, cx| {
            p.go(View::Game(Box::new(item.clone())), cx);
        })),
    );
    menu = match (owned, &item.direct) {
        (Some((id, _)), _) => {
            let page = page.clone();
            menu.item(
                act(Lucide::Library, t("store-menu-show")).on_click(move |_, _, cx| {
                    page.update(cx, |_, cx| cx.emit(ShowInLibrary(id))).ok();
                }),
            )
        }
        (None, Some(_)) => menu.item(
            act(Lucide::Download, t("store-game-get-direct"))
                .disabled(busy)
                .on_click(on(|p, item, cx| {
                    if let Some(direct) = &item.direct {
                        p.get(direct, cx);
                    }
                })),
        ),
        (None, None) => menu,
    };
    // one from its maker, or one that's free, has no prices to compare
    let steam = item.direct.is_none();
    if steam && !item.free {
        menu = menu.item(
            act(Lucide::Tag, t("store-menu-compare")).on_click(on(|p, item, cx| {
                p.go(
                    View::Prices {
                        name: item.name.clone(),
                        game: format!("steam:{}", item.app_id),
                    },
                    cx,
                );
            })),
        );
    }
    menu = menu.item(PopupMenuItem::separator());
    if steam {
        menu = menu.item(
            act(Lucide::AppWindow, t("store-open-in-steam"))
                .disabled(busy)
                .on_click(on(|p, item, cx| p.open_in_steam(&item.app_id, cx))),
        );
        menu = menus::link_items(menu, steam_page(&item.app_id));
    }
    menu.item(menus::copy_item(
        t("store-menu-copy-name"),
        item.name.clone(),
    ))
}

/// A game's page on Steam's website.
pub(crate) fn steam_page(app_id: &str) -> String {
    format!("https://store.steampowered.com/app/{app_id}/")
}

/// "In library", on a card or the banner: whether it's installed too.
fn owned_badge(installed: bool) -> impl IntoElement {
    let (words, tip) = match installed {
        true => (t("store-installed"), t("store-installed-tip")),
        false => (t("store-in-library"), t("store-in-library-tip")),
    };
    let badge = div()
        .id("owned")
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
            Icon::new(Lucide::Library)
                .size(px(12.))
                .text_color(theme::accent()),
        )
        .child(words);
    help::hover(badge, tip)
}

/// An (i) after a word that needs it: what it means shows on resting on it, and a click keeps it.
pub(crate) fn info(id: &'static str, words: impl Into<SharedString>) -> AnyElement {
    div()
        .flex_none()
        .child(help::Label::new(id, "").help(words))
        .into_any_element()
}

/// Asks again for what the view couldn't read.
fn again(id: &'static str, cx: &mut Context<StorePage>) -> Button {
    controls::button(id)
        .outline()
        .small()
        .label(t("store-again"))
        .on_click(cx.listener(|this, _, _, cx| this.arrive(cx)))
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

/// The library's games by name, to know which of the Store's are in it. Worked out when the library
/// is listed: a page asks for each of its cards at every frame.
#[derive(Default)]
struct Owned {
    /// The library's `listed` it was worked out at.
    listed: Option<u64>,
    /// Places in the library's list, by the names' [`same`].
    by_name: HashMap<String, Vec<usize>>,
}

impl Owned {
    /// Reads the library again when it was listed since; whether it was.
    fn read(&mut self, library: &Library) -> bool {
        if self.listed == Some(library.listed) {
            return false;
        }
        self.listed = Some(library.listed);
        self.by_name.clear();
        for (at, game) in library.games.iter().enumerate() {
            self.by_name.entry(same(&game.name)).or_default().push(at);
        }
        true
    }

    /// The library's game this one is. One straight from its maker is only there when that copy is:
    /// the same game on Epic is another download.
    fn find<'a>(&self, item: &StoreItem, games: &'a [data::Game]) -> Option<&'a data::Game> {
        let from = item.direct.as_ref().and_then(|d| d.game.split_once(':'));
        let named = self.by_name.get(&same(&item.name))?;
        (named.iter().filter_map(|at| games.get(*at)))
            .find(|g| from.is_none_or(|(store, _)| g.stores.iter().any(|s| s == store)))
    }
}

/// A name as one game's copies on two stores are told to be the same: its plain letters, however
/// its words are parted ("DOOM: Eternal" is "doometernal"). One that's all signs is itself.
fn same(name: &str) -> String {
    let plain = finding::plain(name).replace(' ', "");
    if plain.is_empty() {
        name.to_string()
    } else {
        plain
    }
}

/// The games straight from their makers that a search finds, by their name or their maker's.
fn found(direct: &[StoreItem], term: &str) -> Vec<StoreItem> {
    let Some(search) = Search::new(term) else {
        return Vec::new();
    };
    let has = |i: &&StoreItem| {
        let maker = i.direct.as_ref().map_or("", |d| &d.maker);
        [i.name.clone(), format!("{} {maker}", i.name)]
            .iter()
            .any(|n| search.rank(&Name::of(n)).is_some())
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
        "RPG" => I::Shield,
        "Strategy" => I::Castle,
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
                Icon::new(Lucide::CalendarClock)
                    .size(px(14.))
                    .text_color(theme::text_dim()),
            )
            .child(
                div().text_sm().text_color(theme::text_soft()).child(
                    item.release
                        .clone()
                        .unwrap_or_else(|| t("store-soon").into()),
                ),
            )
            .into_any_element();
    }
    if item.free {
        let free = div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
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
    let cost = div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(data::money(price, &currency));
    div()
        .flex()
        .items_center()
        .gap_2()
        .when(item.discount > 0, |d| {
            let was = item.regular.map(|r| {
                div()
                    .text_xs()
                    .line_through()
                    .text_color(theme::text_dim())
                    .child(data::money(r, &currency))
            });
            d.child(sale(
                item,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(discount_badge(item.discount))
                    .children(was),
            ))
        })
        .child(cost)
        .into_any_element()
}

/// The money on a banner or a game's page: larger.
pub(crate) fn price_tag(item: &StoreItem) -> AnyElement {
    let currency = item.currency.clone().unwrap_or_default();
    let big = |text: String| div().text_xl().font_weight(FontWeight::BOLD).child(text);
    if item.coming_soon {
        return div()
            .text_sm()
            .text_color(theme::text_soft())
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
    let money = div()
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
        });
    match item.discount {
        0 => money.into_any_element(),
        _ => sale(item, money).into_any_element(),
    }
}

/// A discounted price, saying on resting on it what it was and, when the store says, until when.
fn sale(item: &StoreItem, price: gpui_kit::Div) -> gpui_kit::Stateful<gpui_kit::Div> {
    help::hover(price.id("sale"), sale_words(item))
}

fn sale_words(item: &StoreItem) -> String {
    let was = item.regular.map(|r| {
        let was = data::money(r, item.currency.as_deref().unwrap_or_default());
        tf(
            "store-sale-was",
            &[("percent", item.discount.into()), ("price", was.into())],
        )
    });
    let ends = item
        .sale_ends
        .map(|at| tf("store-sale-ends", &[("when", data::date(at).into())]));
    was.into_iter().chain(ends).collect::<Vec<_>>().join("\n")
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

/// What's said where games would be: why there are none, and what to do about it.
fn message(icon: Lucide, title: &str, text: &str, action: Option<Button>) -> AnyElement {
    div()
        .py_12()
        .flex()
        .child(crate::downloads_view::empty(
            icon,
            title.to_string(),
            text.to_string(),
            action,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(name: &str) -> StoreItem {
        StoreItem {
            name: name.into(),
            direct: Some(Direct {
                game: format!("twintail:{}", same(name)),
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
        assert_eq!(names("genshin hoyoverse"), ["Genshin Impact"]);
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

    /// A library with these games: a name, and the stores it's from.
    fn library(games: &[(&str, &[&str])]) -> (Owned, Vec<data::Game>) {
        let games: Vec<data::Game> = (games.iter().enumerate())
            .map(|(id, (name, stores))| {
                let game = json!({
                    "id": id, "name": name, "stores": stores, "last_played": null, "rating": null
                });
                serde_json::from_value(game).unwrap()
            })
            .collect();
        let mut owned = Owned::default();
        for (at, game) in games.iter().enumerate() {
            owned.by_name.entry(same(&game.name)).or_default().push(at);
        }
        (owned, games)
    }

    #[test]
    fn another_stores_copy_isnt_the_makers() {
        let (owned, games) = library(&[
            ("Genshin Impact", &["epic"]),
            ("Honkai: Star Rail", &["epic", "twintail"]),
            ("Pokémon Champions", &["steam"]),
            ("???", &["steam"]),
        ]);
        let there = |item: StoreItem| owned.find(&item, &games).map(|g| g.id);
        assert_eq!(there(direct("Genshin Impact")), None);
        assert_eq!(there(direct("Honkai: Star Rail")), Some(1));
        assert_eq!(there(steam("Genshin Impact")), Some(0));
        assert_eq!(there(steam("Genshin")), None);
        // written another way
        assert_eq!(there(steam("HONKAI Star-Rail™")), Some(1));
        assert_eq!(there(steam("Pokemon Champions")), Some(2));
        // no letters: only itself
        assert_eq!(there(steam("!!!")), None);
        assert_eq!(there(steam("???")), Some(3));
    }
}
