//! How a game runs on Linux, as players report it on ProtonDB (`protondb.reports`): its medal, then
//! each report, newest first: the medal it earned, the Proton build, launch options to copy, what
//! was changed, what went wrong, the player's own words, their hardware. Opened from the Proton
//! chip and from a game's Compatibility settings.

use crate::controls;
use crate::data;
use crate::fade;
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, DismissEvent, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, Rgba, SharedString, Window, div, prelude::*, px,
};
use ludrift_core::{Engine, ProtonReport, ProtonReports};
use serde_json::json;
use std::sync::Arc;

/// Which reports show: every one, the Steam Deck's, or desktops'.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Device {
    All,
    Deck,
    Desktop,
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
        };
        w.load(0, cx);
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

    fn shown(&self) -> Vec<&ProtonReport> {
        let Some(found) = &self.found else {
            return Vec::new();
        };
        found
            .reports
            .iter()
            .filter(|r| match self.device {
                Device::All => true,
                Device::Deck => r.device.as_deref() == Some("steam-deck"),
                Device::Desktop => r.device.as_deref() != Some("steam-deck"),
            })
            .filter(|r| !self.with_options || r.launch_options.is_some())
            .collect()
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
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                    }),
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
            let what = if f.details.is_empty() {
                f.topic.clone()
            } else {
                format!("{}: {}", f.topic, f.details.join(", "))
            };
            chip(
                id(&format!("fault-{n}")),
                Lucide::TriangleAlert,
                what,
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
                            theme::text_dim()
                        })
                        .child(plain(&n.text)),
                )
                .into_any_element()
        })
        .collect();
    let hardware: Vec<String> = [&r.gpu, &r.driver, &r.cpu, &r.kernel, &r.os]
        .into_iter()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .collect();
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

        let filters = div()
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

        let shown = self.shown();
        let mut list: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(i, r)| report(i, r))
            .collect();
        if list.is_empty() && !self.loading {
            let why = self
                .error
                .clone()
                .unwrap_or_else(|| t("proton-none").to_string());
            list.push(
                div()
                    .py_6()
                    .flex()
                    .justify_center()
                    .text_sm()
                    .text_color(theme::text_dim())
                    .child(why)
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
                    .child(filters)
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
    fn players_words_lose_their_marks() {
        assert_eq!(
            plain("**Works** with `PROTON_USE_WINED3D=1`, see [the guide](https://x.y)"),
            "Works with PROTON_USE_WINED3D=1, see the guide"
        );
        assert_eq!(plain("# Fine\n> quoted"), "Fine\nquoted");
    }
}
