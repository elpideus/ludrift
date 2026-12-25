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
    AnyElement, App, AppContext as _, Context, DismissEvent, ElementId, Entity, EventEmitter,
    FontWeight, IntoElement, ParentElement, Render, Rgba, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use ludrift_core::{Engine, ProtonFault, ProtonReport, ProtonReports};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Which reports show: every one, the Steam Deck's, or desktops'.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Device {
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
    error: Option<String>,
    loading: bool,
    device: Device,
    /// Only reports with launch options.
    with_options: bool,
    /// Only reports with this Proton build.
    build: Option<String>,
    order: Order,
    /// This computer's graphics card, once it's known.
    card: Option<Card>,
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
            device: Device::All,
            with_options: false,
            build: None,
            order: Order::Newest,
            card: None,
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
        let input = json!({ "game": self.game, "page": page });
        data::call(
            &self.engine,
            "protondb.reports",
            input,
            cx,
            |this, result: Result<ProtonReports, String>, _| {
                this.loading = false;
                match result {
                    Ok(more) => match &mut this.found {
                        Some(found) => {
                            found.reports.extend(more.reports);
                            found.page = more.page;
                            found.more = more.more;
                        }
                        None => this.found = Some(more),
                    },
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    fn shown(&self, query: &str) -> Vec<&ProtonReport> {
        let Some(found) = &self.found else {
            return Vec::new();
        };
        let mut list: Vec<_> = found
            .reports
            .iter()
            .filter(|r| match self.device {
                Device::All => true,
                Device::Deck => r.device.as_deref() == Some("steam-deck"),
                Device::Desktop => r.device.as_deref() != Some("steam-deck"),
            })
            .filter(|r| !self.with_options || r.launch_options.is_some())
            .filter(|r| {
                self.build
                    .as_ref()
                    .is_none_or(|b| r.proton.as_ref() == Some(b))
            })
            .filter(|r| help::matches(query, &words(r)))
            .collect();
        // a stable sort: the newest stay first among those alike
        if self.order == Order::Card
            && let Some(card) = &self.card
        {
            list.sort_by_key(|r| card.far(r.gpu.as_deref()));
        }
        list
    }

    fn query(&self, cx: &App) -> String {
        let typed = self
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_string());
        typed.unwrap_or_default()
    }

    /// Every report again: the search, the device, the options and the build.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.device = Device::All;
        self.with_options = false;
        self.build = None;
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
                self._typed = Some(cx.subscribe(&state, |_, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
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

    /// The builds the reports were made with, the most used first.
    fn builds(&self) -> Vec<(String, usize)> {
        let mut count = BTreeMap::new();
        for r in self.found.iter().flat_map(|f| &f.reports) {
            if let Some(b) = &r.proton {
                *count.entry(b.clone()).or_insert(0) += 1;
            }
        }
        let mut all: Vec<_> = count.into_iter().collect();
        all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        all
    }

    /// Picks the build whose reports show.
    fn build_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let builds = self.builds();
        if builds.len() < 2 {
            return None;
        }
        let (this, now) = (cx.entity().downgrade(), self.build.clone());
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
                                w.build = of;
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
        let (this, now) = (cx.entity().downgrade(), self.order);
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
                                        w.order = order;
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

/// A medal as a small filled label.
fn medal_tag(tier: &str) -> AnyElement {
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
fn report(i: usize, r: &ProtonReport) -> AnyElement {
    let id = |what: &str| format!("proton-{i}-{what}");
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
        top = top.child(chip(id("device"), icon, name, theme::text_dim()));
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
                controls::button(SharedString::from(format!("proton-copy-{i}")))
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
                theme::text_dim(),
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
                    .text_color(theme::text_dim())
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

/// A filter as a pill: its words and how many it lets through.
fn pill(
    id: &'static str,
    label: &str,
    count: usize,
    on: bool,
    click: impl Fn(&mut ProtonDb, &mut Context<ProtonDb>) + 'static,
    cx: &mut Context<ProtonDb>,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .border_color(if on { theme::accent() } else { theme::edge() })
        .text_xs()
        .text_color(if on { theme::accent() } else { theme::text() })
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .child(format!("{label} {count}"))
        .on_click(cx.listener(move |this, _, _, cx| {
            click(this, cx);
            cx.notify();
        }))
        .into_any_element()
}

impl Render for ProtonDb {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let high = f32::from(window.viewport_size().height) - 64.;
        let all = self.found.as_ref().map_or(&[][..], |f| &f.reports[..]);
        let deck = all
            .iter()
            .filter(|r| r.device.as_deref() == Some("steam-deck"))
            .count();
        let with_options = all.iter().filter(|r| r.launch_options.is_some()).count();
        let total = all.len();
        let url = self.found.as_ref().map(|f| f.url.clone());
        let summary = self.found.as_ref().and_then(|f| f.summary.clone());
        let more = self.found.as_ref().is_some_and(|f| f.more);
        let page = self.found.as_ref().map_or(0, |f| f.page);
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
                            .text_color(theme::text_dim())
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
            let tint = medal(&s.tier);
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_xl()
                .bg(Rgba { a: 0.10, ..tint })
                .border_1()
                .border_color(Rgba { a: 0.45, ..tint })
                .child(Icon::new(Lucide::Atom).text_color(tint))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(tint)
                        .child(s.tier.to_uppercase()),
                )
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(tf(
                            "proton-summary",
                            &[
                                ("total", s.total.into()),
                                ("trend", s.trending_tier.to_uppercase().into()),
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
                "proton-all",
                t("proton-filter-all"),
                total,
                self.device == Device::All,
                |w, _| w.device = Device::All,
                cx,
            ))
            .child(pill(
                "proton-deck",
                t("proton-deck"),
                deck,
                self.device == Device::Deck,
                |w, _| w.device = Device::Deck,
                cx,
            ))
            .child(pill(
                "proton-desktop",
                t("proton-desktop"),
                total - deck,
                self.device == Device::Desktop,
                |w, _| w.device = Device::Desktop,
                cx,
            ))
            .child(pill(
                "proton-options",
                t("proton-filter-options"),
                with_options,
                self.with_options,
                |w, _| w.with_options = !w.with_options,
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
        let chip = self.build.clone().map(|b| {
            let this = this.clone();
            sift::InUse::new(b, move |_, cx| {
                this.update(cx, |w, cx| {
                    w.build = None;
                    cx.notify();
                })
                .ok();
            })
        });
        let chips = sift::bar("proton-in-use", chip.into_iter().collect(), move |_, cx| {
            this.update(cx, |w, cx| {
                w.build = None;
                cx.notify();
            })
            .ok();
        });
        let search = self.search_box(window, cx);
        let query = self.query(cx);
        let page_url = self.found.as_ref().map(|f| f.url.clone());
        let narrowed = !query.is_empty() || self.build.is_some();
        let shown = self.shown(&query);
        let mut list: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let link = page_url.as_ref().map(|u| format!("{u}#{}", r.id));
                let (row, kept) = (report(i, r), (*r).clone());
                menus::context(
                    div()
                        .id(ElementId::NamedInteger("proton-report".into(), i as u64))
                        .child(row),
                    move |menu, _, _| report_menu(menu, &kept, link.as_deref()),
                )
                .into_any_element()
            })
            .collect();
        // hidden by the filters, or there are none at all
        let hidden = list.is_empty() && total > 0 && self.error.is_none();
        if list.is_empty() && !self.loading {
            let why = match hidden {
                true => t("proton-no-match").to_string(),
                false => self
                    .error
                    .clone()
                    .unwrap_or_else(|| t("proton-none").to_string()),
            };
            list.push(
                div()
                    .py_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .text_color(theme::text_dim())
                    .child(why)
                    .children(hidden.then(|| {
                        controls::button("proton-clear")
                            .outline()
                            .small()
                            .label(t("proton-clear"))
                            .on_click(cx.listener(|w, _, window, cx| w.clear(window, cx)))
                    }))
                    .into_any_element(),
            );
        }
        if self.loading && !first {
            // the next page, on its way
            list.push(report_shape());
        } else if more {
            list.push(
                div()
                    .flex()
                    .justify_center()
                    .child(
                        controls::button("proton-more")
                            .small()
                            .icon(IconName::ChevronDown)
                            .label(t("proton-more"))
                            .on_click(cx.listener(move |this, _, _, cx| this.load(page + 1, cx))),
                    )
                    .into_any_element(),
            );
        }

        let list = div()
            .flex()
            .flex_col()
            .gap_2()
            .children(list)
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
                            .id("proton-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .pr_2()
                            .child(
                                fade::swap(
                                    "proton-reports",
                                    (!first).then_some(list),
                                    reports_shape,
                                )
                                .flex_none(),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
