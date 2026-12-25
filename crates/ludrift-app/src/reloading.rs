//! Asking every store again, for a game bought a moment ago: the library column's reload button,
//! what came, and the stores that couldn't be asked.

use crate::controls::{self, Off as _};
use crate::data::{Library, store_label};
use crate::finding::Filter;
use crate::goto::{self, Goto};
use crate::i18n::{t, tf};
use crate::shell::Shell;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Task, div, prelude::*, px};
use serde::Deserialize;
use std::collections::HashSet;
use std::time::Duration;

/// How long what came is said.
const SAID_FOR: Duration = Duration::from_secs(15);

/// More new games than this, and they aren't marked one by one: a store's games came for the first
/// time.
const MANY: usize = 30;

/// Where asking the stores again stands.
#[derive(Default)]
pub struct Reloading {
    /// They're being asked.
    pub running: bool,
    /// What came, for a moment after.
    pub brought: Option<Brought>,
    /// The games that came: new ones, whatever else came with them.
    pub added: HashSet<i64>,
    /// The stores that couldn't be asked, until they're put away or asked again.
    pub troubles: Vec<Trouble>,
    /// Takes `brought` away.
    fades: Option<Task<()>>,
}

/// What a store answered (`library.refresh`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Report {
    pub store: String,
    /// The games it told about.
    pub games: usize,
    /// Copies the library didn't have.
    pub new: usize,
    /// The games it didn't have at all.
    pub added: Vec<i64>,
    /// Nobody is signed in to it any more.
    pub signed_out: bool,
    pub error: Option<String>,
}

/// What a reload brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brought {
    /// Games the library didn't have.
    pub games: usize,
    /// More copies of games it had, in other stores.
    pub copies: usize,
}

impl Brought {
    fn words(self) -> String {
        match self {
            Brought {
                games: 0,
                copies: 0,
            } => t("pages-reload-nothing").into(),
            Brought { games: 0, copies } => tf("pages-reload-copies", &[("count", copies.into())]),
            Brought { games, .. } => tf("pages-reload-games", &[("count", games.into())]),
        }
    }
}

/// A store that couldn't be asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    /// What's wrong, with the store's name.
    pub words: String,
    /// Where it's put right.
    pub fix: Option<Goto>,
}

impl Trouble {
    fn of(r: &Report) -> Option<Trouble> {
        let store = store_label(&r.store);
        if r.signed_out {
            return Some(Trouble {
                words: tf("pages-reload-signed-out", &[("store", store.into())]),
                fix: Some(Goto::Stores),
            });
        }
        let why = r.error.as_ref()?;
        Some(Trouble {
            // some say their store themselves
            words: match why.starts_with(&store) {
                true => why.clone(),
                false => tf(
                    "pages-reload-failed",
                    &[("store", store.into()), ("why", why.as_str().into())],
                ),
            },
            fix: goto::fix_for(why),
        })
    }
}

impl Reloading {
    /// Takes the stores' answers.
    fn told(&mut self, answer: Result<Vec<Report>, String>) {
        self.running = false;
        let reports = match answer {
            Ok(reports) => reports,
            Err(why) => {
                let fix = goto::fix_for(&why);
                self.troubles = vec![Trouble { words: why, fix }];
                return;
            }
        };
        self.troubles = reports.iter().filter_map(Trouble::of).collect();
        self.added = reports.iter().flat_map(|r| r.added.clone()).collect();
        let games = self.added.len();
        if games > MANY {
            self.added.clear();
        }
        let copies: usize = reports.iter().map(|r| r.new).sum();
        let brought = Brought {
            games,
            copies: copies.saturating_sub(games),
        };
        // "No new games" only when an account answered (the games made here have none)
        let own = ["twintail", "custom"];
        let answered = reports.iter().any(|r| {
            r.error.is_none() && !r.signed_out && r.games > 0 && !own.contains(&r.store.as_str())
        });
        let came = brought.games + brought.copies > 0;
        self.brought = (came || answered || self.troubles.is_empty()).then_some(brought);
    }
}

impl Library {
    /// Asks every store's account again, for a game bought a moment ago. Once at a time.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        if self.reloading.running {
            return;
        }
        self.reloading = Reloading {
            running: true,
            ..Reloading::default()
        };
        self.call(
            "library.refresh",
            serde_json::json!({ "anew": true }),
            cx,
            |this, answer, cx| {
                this.reloading.told(answer);
                this.reload(false, cx);
                this.reloading.fades = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SAID_FOR).await;
                    this.update(cx, |l, cx| {
                        l.reloading.brought = None;
                        cx.notify();
                    })
                    .ok();
                }));
            },
        );
        cx.notify();
    }
}

/// Shows how a reload ends, for tests and pictures (no store is asked): "new" games came (the first
/// two), "nothing", or stores that couldn't be asked ("out").
pub fn rehearse(library: &mut Library, which: &str) {
    let report = |store: &str| Report {
        store: store.into(),
        games: 1,
        ..Report::default()
    };
    let mut steam = report("steam");
    if which == "new" {
        steam.added = library.games.iter().take(2).map(|g| g.id).collect();
        steam.new = steam.added.len();
    }
    let mut reports = vec![steam];
    if which == "out" {
        let epic = Report {
            signed_out: true,
            ..report("epic")
        };
        let why = "It can't be reached: check the internet connection.";
        let gog = Report {
            error: Some(why.into()),
            ..report("gog")
        };
        reports.extend([epic, gog]);
    }
    library.reloading.told(Ok(reports));
    let added = &library.reloading.added;
    let came = library.games.iter().filter(|g| added.contains(&g.id));
    library.index.mark_new(came);
}

/// The button that asks the stores again. While they're asked (by it, or on Ludrift's own account)
/// it turns; `words`: there's room to say so beside it.
pub fn button(library: &Library, words: bool, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let running = library.reloading.running;
    let busy = running || library.checking > 0;
    let button = controls::button("reload")
        .ghost()
        .xsmall()
        .off(running)
        .map(|b| match busy {
            true => b
                .child(
                    gpui_kit::component::spinner::Spinner::new()
                        .xsmall()
                        .color(theme::text_dim().into()),
                )
                .tooltip(t("pages-reloading-tip")),
            false => b.icon(IconName::RefreshCw).tooltip_with_action(
                t("pages-reload-tip"),
                &crate::keys::Reload,
                Some(crate::keys::SHELL),
            ),
        });
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .when(busy && words, |d| d.child(t("pages-reloading")))
        .child(button.on_click(
            cx.listener(|this, _, _, cx| this.library.update(cx, |l, cx| l.ask_again(cx))),
        ))
}

/// What the last reload brought, for the column's line; a click on new games shows only those.
pub fn brought(library: &Library, cx: &Context<Shell>) -> Option<AnyElement> {
    let r = &library.reloading;
    let b = r.brought?;
    let line = controls::line("brought", b.words());
    if r.added.is_empty() {
        let copies = b.games == 0 && b.copies > 0;
        return Some(
            line.when(copies, |l| l.tip(t("pages-reload-copies-tip")))
                .text_color(theme::text_soft())
                .into_any_element(),
        );
    }
    Some(
        div()
            .id("show-brought")
            .min_w_0()
            .cursor_pointer()
            .text_color(theme::accent())
            .hover(|s| s.text_color(theme::accent_hover()))
            .child(line.tip(t("pages-reload-games-tip")))
            .on_click(cx.listener(|this, _, window, cx| {
                this.clear_search(window, cx);
                this.library.update(cx, |l, cx| {
                    l.clear_filters();
                    l.filter(Filter::New);
                    cx.notify();
                })
            }))
            .into_any_element(),
    )
}

/// The stores that couldn't be asked, each with what to do about it.
pub fn troubles(library: &Library, cx: &Context<Shell>) -> Vec<AnyElement> {
    let all = library.reloading.troubles.iter().enumerate();
    all.map(|(n, trouble)| {
        div()
            .flex()
            .items_start()
            .gap_2()
            .pl_2()
            .pr_1()
            .py_1()
            .rounded_lg()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            .text_xs()
            .text_color(theme::text_soft())
            .child(
                Icon::new(Lucide::TriangleAlert)
                    .size(px(14.))
                    .mt(px(4.))
                    .flex_none()
                    .text_color(theme::warning()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(2.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1p5()
                    .child(div().w_full().child(trouble.words.clone()))
                    .children(trouble.fix.map(|to| {
                        controls::button(("reload-fix", n))
                            .xsmall()
                            .label(to.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                put_away(this, n, cx);
                                this.open_setting(to, window, cx);
                            }))
                    })),
            )
            .child(
                controls::button(("reload-put-away", n))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip(t("pages-reload-put-away"))
                    .on_click(cx.listener(move |this, _, _, cx| put_away(this, n, cx))),
            )
            .into_any_element()
    })
    .collect()
}

fn put_away(shell: &Shell, n: usize, cx: &mut Context<Shell>) {
    shell.library.update(cx, |l, cx| {
        if n < l.reloading.troubles.len() {
            l.reloading.troubles.remove(n);
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(reports: Vec<Report>) -> Reloading {
        let mut r = Reloading {
            running: true,
            ..Reloading::default()
        };
        r.told(Ok(reports));
        assert!(!r.running);
        r
    }

    fn store(id: &str) -> Report {
        Report {
            store: id.into(),
            games: 5,
            ..Report::default()
        }
    }

    #[test]
    fn a_reload_says_what_came() {
        let words = |r: &Reloading| r.brought.map(Brought::words);
        let nothing = told(vec![store("steam"), store("epic")]);
        assert_eq!(words(&nothing).as_deref(), Some("No new games"));
        let two = Report {
            new: 2,
            added: vec![7, 9],
            ..store("steam")
        };
        // one of them is on Epic too: a copy more, not a game more
        let same = Report {
            new: 1,
            ..store("epic")
        };
        let came = told(vec![two, same.clone()]);
        assert_eq!(words(&came).as_deref(), Some("2 new games"));
        assert_eq!(came.added.len(), 2);
        let copy = told(vec![store("steam"), same]);
        assert_eq!(words(&copy).as_deref(), Some("1 more copy"));
        assert!(copy.added.is_empty());
        // a store's games for the first time: none is marked
        let all = Report {
            new: 510,
            added: (0..510).collect(),
            ..store("steam")
        };
        let all = told(vec![all]);
        assert_eq!(words(&all).as_deref(), Some("510 new games"));
        assert!(all.added.is_empty());
    }

    #[test]
    fn a_store_that_couldnt_be_asked_says_why() {
        let out = Report {
            signed_out: true,
            games: 0,
            ..store("epic")
        };
        let r = told(vec![store("steam"), out]);
        assert_eq!(r.troubles.len(), 1);
        assert_eq!(r.troubles[0].words, "Epic Games: signed out.");
        assert_eq!(r.troubles[0].fix, Some(Goto::Stores));
        // Steam answered: there's nothing new there
        assert_eq!(
            r.brought,
            Some(Brought {
                games: 0,
                copies: 0
            })
        );

        let failed = |id: &str, why: &str| Report {
            error: Some(why.into()),
            ..store(id)
        };
        // no account answered: "No new games" would be a guess
        let r = told(vec![
            failed("gog", "no connection"),
            failed(
                "epic",
                "Epic Games didn't answer: check the internet connection.",
            ),
            store("twintail"),
        ]);
        assert_eq!(r.brought, None);
        assert_eq!(r.troubles[0].words, "GOG: no connection");
        assert!(r.troubles[1].words.starts_with("Epic Games didn't answer"));
        assert_eq!(r.troubles[1].fix, None);

        let mut r = Reloading::default();
        r.told(Err("The library is locked.".into()));
        assert_eq!(r.troubles[0].words, "The library is locked.");
        assert_eq!(r.brought, None);
    }
}
