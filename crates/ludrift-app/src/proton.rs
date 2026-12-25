//! How a game runs on Linux, as players report it on ProtonDB (`protondb.reports`): its medal, then
//! each report: the medal it earned, the Proton build, launch options to copy, what was changed,
//! what went wrong, the player's own words, their hardware. They can be searched, narrowed by device,
//! launch options and Proton build, and sorted with this computer's graphics card first. A report's
//! right-click menu copies it or opens it on the site. Opened from the Proton chip and from a game's
//! Compatibility settings.

use crate::controls;
use crate::data;
use crate::fade;
use crate::help;
use crate::i18n::{t, tf};
use crate::menus;
use crate::sift;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DismissEvent, Div, Entity, EventEmitter, FontWeight,
    IntoElement, ListAlignment, ListState, ParentElement, Pixels, Render, Rgba, SharedString,
    Stateful, Subscription, Window, div, list, prelude::*, px,
};
use ludrift_core::{Engine, ProtonFault, ProtonReport, ProtonReports};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// How tall a report likely is: the scrollbar goes by it for those not drawn yet.
const LIKELY: Pixels = px(190.);

/// Which reports show: every one, the Steam Deck's, or desktops'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Device {
    #[default]
    All,
    Deck,
    Desktop,
}

/// Which reports come first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Order {
    #[default]
    Newest,
    /// Those from a graphics card like this computer's.
    Card,
}

impl Order {
    fn words(self) -> &'static str {
        t(match self {
            Order::Newest => "proton-order-newest",
            Order::Card => "proton-order-card",
        })
    }
}

/// Which reports show, and in what order.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    query: String,
    device: Device,
    /// Only reports with launch options.
    with_options: bool,
    /// Only reports with this Proton build.
    build: Option<String>,
    order: Order,
}

impl Wanted {
    /// Whether it may hide some.
    fn narrows(&self) -> bool {
        let all = Wanted {
            order: self.order,
            ..Wanted::default()
        };
        *self != all
    }

    /// Whether it shows a report, by all but its words.
    fn shows(&self, r: &ProtonReport) -> bool {
        let deck = r.device.as_deref() == Some("steam-deck");
        let device = match self.device {
            Device::All => true,
            Device::Deck => deck,
            Device::Desktop => !deck,
        };
        device
            && (!self.with_options || r.launch_options.is_some())
            && (self.build.is_none() || self.build == r.proton)
    }
}

/// What's counted in the reports: for the filters' own words.
#[derive(Default)]
struct Tally {
    deck: usize,
    with_options: usize,
    /// The builds they were made with, the most used first.
    builds: Vec<(String, usize)>,
}

impl Tally {
    fn of(reports: &[ProtonReport]) -> Tally {
        let mut t = Tally::default();
        let mut builds = BTreeMap::new();
        for r in reports {
            t.deck += usize::from(r.device.as_deref() == Some("steam-deck"));
            t.with_options += usize::from(r.launch_options.is_some());
            if let Some(b) = &r.proton {
                *builds.entry(b.clone()).or_insert(0) += 1;
            }
        }
        t.builds = builds.into_iter().collect();
        t.builds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        t
    }
}

/// A graphics card: its maker and the model numbers in its name.
#[derive(Clone, Debug, Default, PartialEq)]
struct Card {
    maker: Option<&'static str>,
    numbers: Vec<String>,
}

impl Card {
    /// "Radeon RX 6700/6700 XT" is AMD's, 6700.
    fn read(name: &str) -> Card {
        let name = name.to_lowercase();
        let word = |w: &str| {
            name.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|x| x == w)
        };
        let has = |w: &str| name.contains(w);
        let maker = if has("nvidia") || has("geforce") || has("rtx") || has("gtx") {
            Some("nvidia")
        } else if word("amd") || has("radeon") || word("ati") {
            Some("amd")
        } else if has("intel") || word("arc") || word("iris") {
            Some("intel")
        } else {
            None
        };
        let numbers = name
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| (3..=4).contains(&n.len()))
            .map(str::to_string)
            .collect();
        Card { maker, numbers }
    }

    /// This computer's, from `system.info`: the one with the most video memory.
    fn here(info: &Value) -> Option<Card> {
        let named = info["gpus"].as_array()?.iter().filter_map(|g| {
            let name = g["name"].as_str()?;
            let maker = g["vendor"].as_str().unwrap_or_default();
            let memory = g["vram_mib"].as_u64().unwrap_or_default();
            Some((memory, format!("{maker} {name}")))
        });
        let (_, name) = named.min_by_key(|(memory, _)| u64::MAX - memory)?;
        Some(Card::read(&name)).filter(|c| c.maker.is_some())
    }

    /// How near a report's card is to this one: the same model, the same maker, another.
    fn far(&self, other: Option<&str>) -> u8 {
        let Some(other) = other.map(Card::read) else {
            return 2;
        };
        match other.maker == self.maker {
            true if other.numbers.iter().any(|n| self.numbers.contains(n)) => 0,
            true => 1,
            false => 2,
        }
    }
}

/// The window.
pub struct ProtonDb {
    engine: Arc<Engine>,
    /// The game, as the engine names it (`#12`, `steam:46500`).
    game: String,
    name: String,
    found: Option<ProtonReports>,
    /// Why the last page asked for didn't come.
    error: Option<String>,
    loading: bool,
    wanted: Wanted,
    /// This computer's graphics card, once it's known.
    card: Option<Card>,
    tally: Tally,
    /// The places of the reports that show, and what they were worked out for.
    shown: Vec<usize>,
    shown_for: Option<(Wanted, usize, Option<Card>)>,
    /// Each report's words, read once something is searched for.
    words: Vec<String>,
    /// How far each one's graphics card is from this computer's, once they go by it.
    far: Vec<u8>,
    /// The reports on screen; after them, a line of its own (more of them, or why there are none).
    list: ListState,
    search: Option<Entity<InputState>>,
    _typed: Option<Subscription>,
}

impl EventEmitter<DismissEvent> for ProtonDb {}

impl ProtonDb {
    pub fn new(engine: Arc<Engine>, game: String, name: String, cx: &mut Context<Self>) -> Self {
        let mut w = ProtonDb {
            engine,
            game,
            name,
            found: None,
            error: None,
            loading: false,
            wanted: Wanted::default(),
            card: None,
            tally: Tally::default(),
            shown: Vec::new(),
            shown_for: None,
            words: Vec::new(),
            far: Vec::new(),
            list: ListState::new(1, ListAlignment::Top, px(400.)),
            search: None,
            _typed: None,
        };
        w.load(0, cx);
        data::call(
            &w.engine,
            "system.info",
            json!({}),
            cx,
            |this: &mut ProtonDb, r: Result<Value, String>, _| {
                this.card = r.ok().and_then(|info| Card::here(&info));
            },
        );
        w
    }

    /// A page of reports (40 to a page), after those shown.
    fn load(&mut self, page: u32, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let input = json!({ "game": self.game, "page": page });
        data::call(
            &self.engine,
            "protondb.reports",
            input,
            cx,
            |this, result: Result<ProtonReports, String>, _| {
                this.loading = false;
                match result {
                    Ok(page) => this.took(page),
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    fn took(&mut self, page: ProtonReports) {
        match &mut self.found {
            Some(found) => {
                found.reports.extend(page.reports);
                found.page = page.page;
                found.more = page.more;
            }
            None => self.found = Some(page),
        }
        self.tally = Tally::of(self.reports());
    }

    fn reports(&self) -> &[ProtonReport] {
        self.found.as_ref().map_or(&[], |f| &f.reports)
    }

    /// Works out which reports show, when they or what's wanted changed since the last time.
    fn work_out(&mut self) {
        let count = self.reports().len();
        // (the card counts once they go by it)
        let card = self
            .card
            .clone()
            .filter(|_| self.wanted.order == Order::Card);
        let wanted = (self.wanted.clone(), count, card);
        if self.shown_for.as_ref() == Some(&wanted) {
            return;
        }
        let reports = self.found.as_ref().map_or(&[][..], |f| &f.reports);
        let query = &self.wanted.query;
        if !query.is_empty() {
            let new = &reports[self.words.len()..];
            self.words.extend(new.iter().map(words));
        }
        let mut shown: Vec<usize> = (0..count)
            .filter(|i| self.wanted.shows(&reports[*i]))
            .filter(|i| query.is_empty() || help::matches(query, &self.words[*i]))
            .collect();
        if let Some(card) = &wanted.2 {
            let new = &reports[self.far.len()..];
            self.far
                .extend(new.iter().map(|r| card.far(r.gpu.as_deref())));
            // a stable sort: the newest stay first among those alike
            shown.sort_by_key(|i| self.far[*i]);
        }
        let had = self.shown.len();
        if shown.starts_with(&self.shown) {
            self.list.splice(had..had, shown.len() - had);
            self.list.clone().with_uniform_item_height(LIKELY);
        } else {
            self.list.reset_with_uniform_height(shown.len() + 1, LIKELY);
        }
        self.shown = shown;
        self.shown_for = Some(wanted);
    }

    /// Every report again, in the order they're in.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = Wanted {
            order: self.wanted.order,
            ..Wanted::default()
        };
        if let Some(s) = &self.search {
            s.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    /// The box that searches the reports, made the first time it's drawn.
    fn search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = match &self.search {
            Some(s) => s.clone(),
            None => {
                let state =
                    cx.new(|cx| InputState::new(window, cx).placeholder(t("proton-search")));
                self._typed = Some(cx.subscribe(&state, |w, state, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        w.wanted.query = state.read(cx).value().trim().to_string();
                        cx.notify();
                    }
                }));
                self.search = Some(state.clone());
                state
            }
        };
        Input::new(&state)
            .small()
            .prefix(
                Icon::new(IconName::Search)
                    .size(px(14.))
                    .text_color(theme::text_dim()),
            )
            .cleanable(true)
            .into_any_element()
    }

    /// Picks the build whose reports show.
    fn build_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tally.builds.len() < 2 {
            return None;
        }
        let builds = self.tally.builds.clone();
        let (this, now) = (cx.entity().downgrade(), self.wanted.build.clone());
        let label = now.clone().unwrap_or_else(|| t("proton-build-any").into());
        Some(
            controls::button("proton-build-pick")
                .outline()
                .small()
                .label(label)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let item = |words: String, of: Option<String>| {
                        let (this, on) = (this.clone(), of == now);
                        controls::menu_choice(words, on).on_click(move |_, _, cx| {
                            let of = of.clone();
                            this.update(cx, |w, cx| {
                                w.wanted.build = of;
                                cx.notify();
                            })
                            .ok();
                        })
                    };
                    menu = menu
                        .max_h(px(360.))
                        .scrollable(true)
                        .item(item(t("proton-build-any").into(), None));
                    for (build, n) in &builds {
                        menu = menu.item(item(format!("{build} ({n})"), Some(build.clone())));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    /// Picks what comes first, when this computer's card is known.
    fn order_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.card.as_ref()?;
        let (this, now) = (cx.entity().downgrade(), self.wanted.order);
        Some(
            controls::button("proton-order")
                .outline()
                .small()
                .label(now.words())
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for order in [Order::Newest, Order::Card] {
                        let this = this.clone();
                        menu =
                            menu.item(controls::menu_choice(order.words(), order == now).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |w, cx| {
                                        w.wanted.order = order;
                                        cx.notify();
                                    })
                                    .ok();
                                },
                            ));
                    }
                    menu
                })
                .into_any_element(),
        )
    }
}

impl ProtonDb {
    /// A line of the list: a report, or what stands after them.
    fn item(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(at), Some(found)) = (self.shown.get(ix), &self.found) else {
            return self.after(cx);
        };
        let r = &found.reports[*at];
        let (link, kept) = (format!("{}#{}", found.url, r.id), r.clone());
        menus::context(
            div()
                .id(SharedString::from(format!("proton-report-{}", r.id)))
                .child(report(r)),
            move |menu, _, _| report_menu(menu, &kept, Some(&link)),
        )
        .into_any_element()
    }

    /// The page to ask for next, when there's one: the first again when it didn't come.
    fn next_page(&self) -> Option<u32> {
        match &self.found {
            None => Some(0),
            Some(f) => f.more.then_some(f.page + 1),
        }
    }

    /// Why no report shows.
    fn none(&self) -> Option<&'static str> {
        let there = !self.reports().is_empty();
        let none = self.shown.is_empty() && !self.loading && (there || self.error.is_none());
        none.then(|| match there {
            true => t("proton-no-match"),
            false => t("proton-none"),
        })
    }

    /// After the reports: why there are none, the next page on its way, or the button that asks for
    /// it (again, when it didn't come).
    fn after(&self, cx: &mut Context<Self>) -> AnyElement {
        let ask = |label: &'static str, page: u32, cx: &mut Context<Self>| {
            controls::button("proton-more")
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.load(page, cx);
                    cx.notify();
                }))
        };
        let foot = match (self.loading, &self.error, self.next_page()) {
            (true, ..) => Some(report_shape()),
            (_, Some(why), Some(page)) => Some(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(div().text_color(theme::danger()).child(why.clone()))
                    .child(ask(t("proton-again"), page, cx))
                    .into_any_element(),
            ),
            (.., Some(page)) => Some(
                div()
                    .flex()
                    .justify_center()
                    .child(ask(t("proton-more"), page, cx).icon(IconName::ChevronDown))
                    .into_any_element(),
            ),
            _ => None,
        };
        let clear = self.wanted.narrows().then(|| {
            let words = Wanted {
                query: self.wanted.query.clone(),
                order: self.wanted.order,
                ..Wanted::default()
            };
            match self.wanted == words {
                true => t("pages-clear-search"),
                false => t("proton-clear"),
            }
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.none().map(|why| {
                div()
                    .py_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .text_color(theme::text_soft())
                    .child(why)
                    .children(clear.map(|words| {
                        controls::button("proton-clear")
                            .outline()
                            .small()
                            .label(words)
                            .on_click(cx.listener(|w, _, window, cx| w.clear(window, cx)))
                    }))
            }))
            .children(foot)
            .into_any_element()
    }
}

/// Opens the window for a game (`#12`, `steam:46500`) over Ludrift's.
pub fn open(game: String, name: String, window: &mut Window, cx: &mut App) {
    let _ = window;
    if let Some(shell) = crate::goto::shell(cx) {
        shell
            .update(cx, |s, cx| s.proton_reports(game, name, cx))
            .ok();
    }
}

/// A medal's colour, as ProtonDB shows it.
pub fn medal(tier: &str) -> Rgba {
    match tier {
        "platinum" => gpui_kit::rgb(0xb4c7dc),
        "gold" => gpui_kit::rgb(0xcfb53b),
        "silver" => gpui_kit::rgb(0xa6a6a6),
        "bronze" => gpui_kit::rgb(0xcd7f32),
        "borked" => gpui_kit::rgb(0xff5c5c),
        _ => theme::text_dim(),
    }
}

/// A medal's colour for words and icons: dark enough to read on the light theme's cards.
pub fn medal_ink(tier: &str) -> Rgba {
    let c = medal(tier);
    match theme::is_light() {
        true => Rgba {
            r: c.r * 0.5,
            g: c.g * 0.5,
            b: c.b * 0.5,
            a: c.a,
        },
        false => c,
    }
}

/// A medal as a small filled label.
pub(crate) fn medal_tag(tier: &str) -> AnyElement {
    div()
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_full()
        .bg(medal(tier))
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(gpui_kit::rgb(0x161616))
        .child(tier.to_uppercase())
        .into_any_element()
}

/// A small outlined chip with an icon. Words too long for its row are cut, and told on resting on
/// them.
fn chip(id: String, icon: Lucide, text: impl Into<SharedString>, tint: Rgba) -> AnyElement {
    div()
        .flex_none()
        .max_w_full()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(Rgba { a: 0.5, ..tint })
        .text_xs()
        .text_color(tint)
        .child(Icon::new(icon).xsmall())
        .child(controls::line(SharedString::from(id), text))
        .into_any_element()
}

/// A player's words without the marks of markdown (`**`, `__`, `` ` ``, `[text](link)`).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        // [text](link) → text
        if let Some(close) = after.find("](")
            && let Some(end) = after[close..].find(')')
        {
            out.push_str(&after[1..close]);
            rest = &after[close + end + 1..];
        } else {
            out.push('[');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .lines()
        .map(|l| l.trim_start_matches('#').trim_start_matches("> ").trim())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn fault_words(f: &ProtonFault) -> String {
    match f.details.is_empty() {
        true => f.topic.clone(),
        false => format!("{}: {}", f.topic, f.details.join(", ")),
    }
}

fn hardware(r: &ProtonReport) -> Vec<String> {
    [&r.gpu, &r.driver, &r.cpu, &r.kernel, &r.os]
        .into_iter()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .collect()
}

/// Everything in a report that a search looks through.
fn words(r: &ProtonReport) -> String {
    let mut all = vec![r.rating.clone()];
    all.extend(r.proton.clone());
    all.extend(r.launch_options.clone());
    all.extend(r.tweaks.iter().cloned());
    all.extend(r.faults.iter().map(fault_words));
    all.extend(r.notes.iter().map(|n| format!("{} {}", n.topic, n.text)));
    all.extend(hardware(r));
    all.join("\n")
}

/// A report as text, to paste elsewhere.
fn as_text(r: &ProtonReport) -> String {
    let mut first = vec![r.rating.to_uppercase(), data::date(r.at)];
    first.extend(device_name(r.device.as_deref()).map(|(_, name)| name.to_string()));
    first.extend(r.proton.clone());
    let mut lines = vec![first.join(" · ")];
    if let Some(o) = &r.launch_options {
        lines.push(tf("proton-text-options", &[("options", o.clone().into())]));
    }
    if !r.tweaks.is_empty() {
        let all = r.tweaks.join(", ");
        lines.push(tf("proton-text-changes", &[("changes", all.into())]));
    }
    lines.extend(r.faults.iter().map(fault_words));
    for n in r.notes.iter().filter(|n| !n.text.trim().is_empty()) {
        lines.push(match n.topic.as_str() {
            "Summary" => plain(&n.text),
            topic => format!("{topic}: {}", plain(&n.text)),
        });
    }
    let machine = hardware(r);
    if !machine.is_empty() {
        lines.push(machine.join(" · "));
    }
    lines.join("\n")
}

/// A report's menu: copy its launch options, its build or all of it, and its page.
fn report_menu(menu: PopupMenu, r: &ProtonReport, link: Option<&str>) -> PopupMenu {
    let options = r.launch_options.clone().filter(|o| !o.trim().is_empty());
    let menu = match options {
        Some(o) => menu.item(menus::copy_item(t("proton-copy-tip"), o)),
        None => menu,
    };
    let menu = match &r.proton {
        Some(build) => menu.item(menus::copy_item(t("proton-copy-build"), build.clone())),
        None => menu,
    };
    let menu = menu.item(menus::copy_item(t("proton-copy-report"), as_text(r)));
    match link {
        Some(link) => menus::link_items(menu.separator(), link),
        None => menu,
    }
}

fn device_name(device: Option<&str>) -> Option<(Lucide, &'static str)> {
    match device? {
        "steam-deck" => Some((Lucide::Gamepad2, t("proton-deck"))),
        "chrome-os" => Some((Lucide::Laptop, t("proton-chromeos"))),
        _ => Some((Lucide::Monitor, t("proton-desktop"))),
    }
}

/// One player's report.
fn report(r: &ProtonReport) -> AnyElement {
    let id = |what: &str| format!("proton-{}-{what}", r.id);
    let mut top = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .child(medal_tag(&r.rating))
        .child(
            div()
                .text_xs()
                .text_color(theme::text_dim())
                .child(data::date(r.at)),
        );
    if let Some((icon, name)) = device_name(r.device.as_deref()) {
        top = top.child(chip(id("device"), icon, name, theme::text_soft()));
    }
    if let Some(p) = &r.proton {
        top = top.child(chip(id("build"), Lucide::Atom, p.clone(), theme::text()));
    }
    let works = r.works_out_of_the_box.map(|as_is| {
        let (icon, what, tint) = if as_is {
            (Lucide::BadgeCheck, t("proton-as-is"), theme::accent())
        } else {
            (Lucide::Wrench, t("proton-tweaked"), theme::warning())
        };
        chip(id("works"), icon, what, tint)
    });
    top = top.children(works);
    let options = r.launch_options.clone().filter(|o| !o.trim().is_empty());
    let launch = options.map(|o| {
        let copied = o.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme::control())
            .child(
                Icon::new(Lucide::SquareTerminal)
                    .xsmall()
                    .text_color(theme::text_dim()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_family(theme::mono_font())
                    .child(o),
            )
            .child(
                controls::button(SharedString::from(id("copy")))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Copy)
                    .tooltip(t("proton-copy-tip"))
                    .on_click(move |_, _, cx| menus::copy(copied.clone(), cx)),
            )
    });
    let changes: Vec<AnyElement> = r
        .tweaks
        .iter()
        .enumerate()
        .map(|(n, w)| {
            chip(
                id(&format!("tweak-{n}")),
                Lucide::Wrench,
                w.clone(),
                theme::text_soft(),
            )
        })
        .chain(r.faults.iter().enumerate().map(|(n, f)| {
            chip(
                id(&format!("fault-{n}")),
                Lucide::TriangleAlert,
                fault_words(f),
                theme::warning(),
            )
        }))
        .collect();
    let notes: Vec<AnyElement> = r
        .notes
        .iter()
        .filter(|n| !n.text.trim().is_empty())
        .map(|n| {
            let summary = n.topic == "Summary";
            div()
                .text_sm()
                .line_height(gpui_kit::relative(1.5))
                .when(!summary, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_dim())
                            .child(n.topic.clone()),
                    )
                })
                .child(
                    div()
                        .text_color(if summary {
                            theme::text()
                        } else {
                            theme::text_soft()
                        })
                        .child(plain(&n.text)),
                )
                .into_any_element()
        })
        .collect();
    let hardware = hardware(r);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(top)
        .children(launch)
        .when(!changes.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap_1().children(changes))
        })
        .children(notes)
        .when(!hardware.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_start()
                    .gap_1p5()
                    .text_xs()
                    .text_color(theme::text_soft())
                    .child(div().pt(px(1.)).child(Icon::new(Lucide::Cpu).xsmall()))
                    .child(div().flex_1().min_w_0().child(hardware.join(" · "))),
            )
        })
        .into_any_element()
}

/// A report while the first ones are on their way: its labels, its words, its hardware.
fn report_shape() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(
            div().flex().gap_1p5().children(
                [68., 74., 160.]
                    .map(|w: f32| fade::bone().w(px(w)).h(px(23.)).flex_none().rounded_full()),
            ),
        )
        .child(fade::lines(&[0.45]))
        .child(fade::lines(&[0.15, 0.35]))
        .child(fade::lines(&[0.7]))
        .into_any_element()
}

/// The list while its first page is on its way.
fn reports_shape() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children((0..4).map(|_| report_shape()))
        .into_any_element()
}

/// A filter over the reports, and what a click makes of it.
fn pill(
    chip: Stateful<Div>,
    click: impl Fn(&mut ProtonDb, &mut Context<ProtonDb>) + 'static,
    cx: &mut Context<ProtonDb>,
) -> AnyElement {
    chip.on_click(cx.listener(move |this, _, _, cx| {
        click(this, cx);
        cx.notify();
    }))
    .into_any_element()
}

impl Render for ProtonDb {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let high = f32::from(window.viewport_size().height) - 64.;
        self.work_out();
        let total = self.reports().len();
        let (deck, with_options) = (self.tally.deck, self.tally.with_options);
        let url = self.found.as_ref().map(|f| f.url.clone());
        let summary = self.found.as_ref().and_then(|f| f.summary.clone());
        let more = self.found.as_ref().is_some_and(|f| f.more);
        // the first page: shapes stand for what comes
        let first = self.loading && self.found.is_none();

        let header = div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(t("proton-title")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_soft())
                            .child(self.name.clone()),
                    ),
            )
            .children(url.map(|u| {
                controls::button("proton-site")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .label(t("proton-open-site"))
                    .on_click(move |_, _, _| crate::pages::open(&u))
            }))
            .child(
                controls::button("proton-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(t("proton-close"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
            );

        // the game's medal, from every report
        let summary = summary.map(|s| {
            let (tint, ink) = (medal(&s.tier), medal_ink(&s.tier));
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_xl()
                .bg(Rgba { a: 0.10, ..tint })
                .border_1()
                .border_color(Rgba { a: 0.45, ..tint })
                .child(Icon::new(Lucide::Atom).text_color(ink))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(s.tier.to_uppercase()),
                )
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme::text_soft())
                        .child(tf(
                            "proton-summary",
                            &[
                                ("total", s.total.into()),
                                ("trend", crate::pages::capitalised(&s.trending_tier).into()),
                                ("confidence", s.confidence.clone().into()),
                            ],
                        )),
                )
                .into_any_element()
        });
        let summary = crate::shapes::arriving("proton-summary", first, summary, || {
            fade::bone()
                .w_full()
                .h(px(52.))
                .rounded_xl()
                .into_any_element()
        });

        let pills = div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .child(pill(
                sift::choice(
                    "proton-all",
                    None,
                    t("proton-filter-all"),
                    Some(total),
                    self.wanted.device == Device::All,
                ),
                |w, _| w.wanted.device = Device::All,
                cx,
            ))
            .child(pill(
                sift::choice(
                    "proton-deck",
                    None,
                    t("proton-deck"),
                    Some(deck),
                    self.wanted.device == Device::Deck,
                ),
                |w, _| w.wanted.device = Device::Deck,
                cx,
            ))
            .child(pill(
                sift::choice(
                    "proton-desktop",
                    None,
                    t("proton-desktop"),
                    Some(total - deck),
                    self.wanted.device == Device::Desktop,
                ),
                |w, _| w.wanted.device = Device::Desktop,
                cx,
            ))
            .child(pill(
                sift::switch(
                    "proton-options",
                    t("proton-filter-options"),
                    Some(with_options),
                    self.wanted.with_options,
                ),
                |w, _| w.wanted.with_options = !w.wanted.with_options,
                cx,
            ));

        let filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(pills.flex_1())
            .children(self.build_button(cx))
            .children(self.order_button(cx));
        let this = cx.entity().downgrade();
        let chip = self.wanted.build.clone().map(|b| {
            let this = this.clone();
            sift::InUse::new(b, move |_, cx| {
                this.update(cx, |w, cx| {
                    w.wanted.build = None;
                    cx.notify();
                })
                .ok();
            })
        });
        let chips = sift::bar("proton-in-use", chip.into_iter().collect(), move |_, cx| {
            this.update(cx, |w, cx| {
                w.wanted.build = None;
                cx.notify();
            })
            .ok();
        });
        let search = self.search_box(window, cx);
        let narrowed = self.wanted.narrows();
        let list = list(
            self.list.clone(),
            cx.processor(|this: &mut ProtonDb, ix, _, cx| {
                div().pb_2().child(this.item(ix, cx)).into_any_element()
            }),
        )
        .size_full()
        .into_any_element();

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgba(0x000000aa))
            .occlude()
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(DismissEvent)),
            )
            .child(
                div()
                    .w(px(780.))
                    // the same height while reports come in
                    .h(px(high.min(860.)))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg()
                    .text_color(theme::text())
                    // a click inside keeps it open
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation()
                    })
                    .child(header)
                    .children(summary)
                    .child(search)
                    .child(filters)
                    .children(chips)
                    // only what's been fetched is searched
                    .children((narrowed && more).then(|| {
                        let text = tf("proton-searched", &[("count", total.into())]);
                        div().text_xs().text_color(theme::text_dim()).child(text)
                    }))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            // (the scrollbar goes in the window's margin)
                            .mr(px(-12.))
                            .pr(px(12.))
                            .overflow_hidden()
                            .child(
                                fade::swap(
                                    "proton-reports",
                                    (!first).then_some(list),
                                    reports_shape,
                                )
                                .size_full(),
                            )
                            .vertical_scrollbar(&self.list),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AnyWindowHandle, HeadlessAppContext};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn cards_like_this_one_come_first() {
        let mine = Card::read("AMD Radeon RX 6700/6700 XT/6750 XT");
        assert_eq!(mine.maker, Some("amd"));
        assert_eq!(mine.far(Some("AMD Radeon RX 6700 XT (8 GB)")), 0);
        assert_eq!(mine.far(Some("AMD Radeon RX 580")), 1);
        assert_eq!(mine.far(Some("NVIDIA GeForce RTX 3070")), 2);
        assert_eq!(mine.far(None), 2);
        let nvidia = Card::read("GeForce RTX 3060");
        assert_eq!(nvidia.far(Some("NVIDIA GeForce RTX3060 Ti")), 0);
        assert_eq!(Card::read("Intel Arc A770").maker, Some("intel"));
        let here = Card::here(&json!({ "gpus": [
            { "vendor": "AMD", "name": "Radeon Graphics", "vram_mib": 512 },
            { "vendor": "NVIDIA", "name": "GeForce RTX 3060", "vram_mib": 12288 },
        ] }));
        assert_eq!(here.unwrap().numbers, ["3060"]);
        assert_eq!(Card::here(&json!({ "gpus": [] })), None);
    }

    /// Holds the window's content, and counts how often it's drawn.
    struct Drawn {
        content: Entity<ProtonDb>,
        times: Rc<Cell<usize>>,
    }

    impl Render for Drawn {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.times.set(self.times.get() + 1);
            assert!(self.times.get() < 40, "it's drawn again and again");
            div().size_full().relative().child(self.content.clone())
        }
    }

    /// The window with `count` reports in it, in an engine that has no more of them; and how often
    /// it was drawn.
    fn opened(
        count: usize,
        width: f32,
        cx: &mut HeadlessAppContext,
    ) -> (Entity<ProtonDb>, AnyWindowHandle, Rc<Cell<usize>>) {
        let long = "It crackles in every menu, then the music stops for good ".repeat(4);
        let reports = (0..count).map(|n| ProtonReport {
            id: n.to_string(),
            rating: "gold".into(),
            proton: Some(format!("GE-Proton{}-{}", n % 7, &long[..n % 40 * 5])),
            launch_options: (n % 2 == 0).then(|| long[..n % 40 * 5 + 1].to_owned()),
            tweaks: vec![long[..n % 40 * 3].to_owned(), "winetricks".into()],
            faults: vec![ProtonFault {
                topic: "Audio".into(),
                details: vec![long[..n % 40 * 5].to_owned()],
            }],
            gpu: (n == 30).then(|| "NVIDIA GeForce RTX 3060".into()),
            ..Default::default()
        });
        let reports = ProtonReports {
            reports: reports.collect(),
            more: true,
            ..Default::default()
        };
        let times = Rc::new(Cell::new(0));
        let drawn = times.clone();
        let mut content = None;
        let window = cx
            .open_window(gpui_kit::size(px(width), px(700.)), |_, cx| {
                let engine = Arc::new(Engine::builder().build().unwrap());
                let view = cx.new(|cx| {
                    let mut w = ProtonDb::new(engine, "#1".into(), "A game".into(), cx);
                    w.took(reports);
                    w
                });
                content = Some(view.clone());
                cx.new(|_| Drawn {
                    content: view,
                    times: drawn,
                })
            })
            .unwrap();
        for _ in 0..4 {
            cx.run_until_parked();
            cx.advance_clock(std::time::Duration::from_millis(250));
        }
        (content.unwrap(), window.into(), times)
    }

    fn headless() -> HeadlessAppContext {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::new(text);
        cx.update(gpui_kit::init);
        cx
    }

    #[test]
    fn the_window_comes_to_rest() {
        let mut cx = headless();
        for width in [520., 660., 780., 900.] {
            // (it panics when it's drawn without end)
            let (_, window, times) = opened(40, width, &mut cx);
            assert!(times.get() > 0);
            cx.update_window(window, |_, w, _| w.remove_window())
                .unwrap();
        }
    }

    #[test]
    fn what_shows_is_worked_out_once() {
        let mut cx = headless();
        let (view, ..) = opened(60, 780., &mut cx);
        view.update(&mut cx, |w, _| {
            // nothing searched for: no words read
            assert_eq!((w.shown.len(), w.words.len(), w.far.len()), (60, 0, 0));
            assert_eq!(w.list.item_count(), 61);
            w.wanted.query = "crackles menu".into();
            w.work_out();
            assert_eq!(w.words.len(), 60);
            assert!(w.shown.len() < 60 && !w.shown.is_empty());
            w.wanted.query.clear();
            w.card = Some(Card::read("GeForce RTX 3060"));
            w.wanted.order = Order::Card;
            w.work_out();
            assert_eq!((w.shown[0], w.shown[1], w.far.len()), (30, 0, 60));
            assert!(!w.wanted.narrows());
        });
    }

    #[test]
    fn a_page_that_didnt_come_leaves_the_rest() {
        let mut cx = headless();
        let (view, ..) = opened(5, 780., &mut cx);
        view.update(&mut cx, |w, _| {
            // the engine knows no reports: the page asked for failed
            assert!(w.error.is_some());
            assert_eq!(w.next_page(), Some(1));
            assert_eq!(w.none(), None);
            for narrow in [
                Wanted {
                    device: Device::Deck,
                    ..Wanted::default()
                },
                Wanted {
                    query: "nothing like it".into(),
                    ..Wanted::default()
                },
            ] {
                w.wanted = narrow;
                assert!(w.wanted.narrows());
                w.work_out();
                assert_eq!(w.none(), Some(t("proton-no-match")));
            }
            w.found = None;
            w.wanted = Wanted::default();
            w.work_out();
            // the reason alone, and the first page to ask for again
            assert_eq!((w.none(), w.next_page()), (None, Some(0)));
        });
    }

    #[test]
    fn a_search_looks_through_the_whole_report() {
        let r = ProtonReport {
            rating: "gold".into(),
            proton: Some("Proton 9.0-4".into()),
            launch_options: Some("PROTON_USE_WINED3D=1 %command%".into()),
            gpu: Some("AMD Radeon RX 6800".into()),
            faults: vec![ProtonFault {
                topic: "Audio".into(),
                details: vec!["crackles".into()],
            }],
            ..Default::default()
        };
        for q in ["wined3d", "audio crackles", "6800", "proton 9.0"] {
            assert!(help::matches(q, &words(&r)), "{q}");
        }
        assert!(!help::matches("nvidia", &words(&r)));
        let text = as_text(&r);
        assert!(text.starts_with("GOLD · "), "{text}");
        assert!(
            text.contains("Audio: crackles") && text.contains("6800"),
            "{text}"
        );
    }

    #[test]
    fn players_words_lose_their_marks() {
        assert_eq!(
            plain("**Works** with `PROTON_USE_WINED3D=1`, see [the guide](https://x.y)"),
            "Works with PROTON_USE_WINED3D=1, see the guide"
        );
        assert_eq!(plain("# Fine\n> quoted"), "Fine\nquoted");
    }
}
