//! Renders Ludrift's window to a PNG, with no screen and no compositor (gpui's headless renderer).
//! Used to check the look while someone else is using the PC, and for screenshots in docs.
//!
//!     cargo run -p ludrift-app --example shot -- OUT.png [library|store|clips] [stats|downloads|settings|game|alerts|none] [empty] [palette] [ai] [light] [list|grid] [setup] [downloading] [links] [ways] [adding] [installers] [failed|crashed] [minimised|stuck|gone] [updates] [pretend] [early] [choosing [voices]|moving|linked|uninstalling [shared] [own]] [checking] [speeds [paused]] [beside] [preparing] [alerts] [moves]
//!
//! SHOT_WAIT=seconds lets the network answer longer before the picture.
//! SHOT_DRAG=x1,y1,x2,y2 drags the mouse before the picture (logical pixels).
//! SHOT_THEN_CLICK=x,y clicks again once the first click has had its answer; SHOT_LAST_CLICK=x,y once
//! more after that (with SHOT_POPPED: in that panel's own window).
//! SHOT_RIGHT=x,y clicks the right button there (after SHOT_DRAG and SHOT_KEYS): the menu shows.
//! SHOT_SIZE=WxH draws a window of that size (logical pixels).
//! SHOT_GAME="a game" opens that game of the library.
//! SHOT_COMPARE="a game" opens the Store page on that game's prices (uses the network).
//! SHOT_SCROLL=x,y,pixels scrolls down at a point (logical pixels) before the picture.
//! SHOT_THEN_SCROLL=x,y,pixels scrolls again after the click and the keys.
//! SHOT_KEYS="tab tab enter" presses keys before the picture.
//! SHOT_TAB=general|pictures|versions|files|compat|graphics|…|changed opens the selected game's
//! settings at that tab (of a pretend game: `own`, one of your own; `leftover`, not installed).
//! SHOT_STEAM=599140 makes the pretend game that one of Steam's (its settings, by that number).
//! SHOT_DIALOG=redeem[:asking|added|two|unsure|page|wallet|failed|out|a code] opens the dialog that
//! redeems a code; add-game[:/a/file] the one that adds a game; pictures (or pictures-loading,
//! -none, -no-key, -failed) the Pictures tab with pretend pictures (no network, no key);
//! versions[:steam|gog|epic|password|working|none|loading] the Versions tab of a game's settings by
//! itself: of a pretend game of that store, or (alone) of the one SHOT_GAME names.
//! SHOT_POPPED=settings|downloads|alerts|game draws that panel in a window of its own (game: with
//! SHOT_TAB); toast: a notification as it comes over the screen.
//! SHOT_LOADING=1 leaves everything about the pretend game on its way (the shapes that stand for it).
//! SHOT_HERO=hero.jpg,logo.png gives the pretend games a background picture and a logo;
//! SHOT_LOGO=maker|bottom-left|center|none says where it sits (none: it's cleared), SHOT_NAMED=1 that
//! the name stands at the bottom left beside one in the centre.
//!
//! Settings, a game's settings, Downloads, Alerts and Stats open where `window.toml` in
//! `LUDRIFT_CONFIG_DIR` says (`[windows.downloads]`: width, height, x, y, maximized).
//!
//! It reads the real library; set `LUDRIFT_LIBRARY` to use another database file.

#[path = "../tests/support/headless.rs"]
mod headless;

use ludrift_app::shell::{Page, Panel};
use ludrift_core::playing::Look;

fn main() {
    // a picture never makes a sound (a trailer clicked in it plays silent)
    // SAFETY: nothing else runs yet
    unsafe { std::env::set_var("LUDRIFT_SILENT", "1") };
    // the window's own preferences: its density
    ludrift_app::theme::set_dense(ludrift_app::looks::Looks::load().compact);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "ludrift.png".into());
    let page = match args.get(1).map(String::as_str) {
        Some("store") => Page::Store,
        Some("clips") => Page::Clips,
        _ => Page::Library,
    };
    let panel = match args.get(2).map(String::as_str) {
        Some("stats") => Some(Panel::Stats),
        Some("downloads") => Some(Panel::Downloads),
        Some("settings") => Some(Panel::Settings),
        Some("game") => Some(Panel::Game),
        Some("alerts") => Some(Panel::Notifications),
        _ => None,
    };
    let has = |word: &str| args.iter().any(|a| a == word);
    let image = headless::render(headless::View {
        page,
        panel,
        empty: has("empty") || has("pretend"),
        pretend: has("pretend"),
        palette: has("palette"),
        ai_request: has("ai"),
        light: has("light"),
        layout: if has("list") {
            ludrift_app::data::Layout::List
        } else if has("grid") {
            ludrift_app::data::Layout::Grid
        } else {
            ludrift_app::data::Layout::Covers
        },
        setup: has("setup"),
        downloading: has("downloading"),
        links: has("links"),
        ways: has("ways"),
        tab: std::env::var("SHOT_TAB")
            .ok()
            .map(|t| &*Box::leak(t.into_boxed_str())),
        adding: has("adding"),
        installers: has("installers").then_some(("Alone in the Dark 3", "1207660973")),
        failed: has("failed"),
        crashed: has("crashed"),
        running: [
            ("minimised", Look::Minimised),
            ("stuck", Look::Stuck),
            ("gone", Look::Gone),
        ]
        .into_iter()
        .find_map(|(n, look)| has(n).then_some(look)),
        updates: has("updates"),
        choosing: has("choosing"),
        moving: has("moving"),
        voices: has("voices"),
        early: has("early"),
        linked: has("linked"),
        own: has("own"),
        uninstalling: match (has("uninstalling"), has("shared")) {
            (true, shared) => Some(if shared { "Tidewater" } else { "" }),
            _ => None,
        },
        checking: has("checking"),
        reloaded: std::env::var("SHOT_RELOADED")
            .ok()
            .map(|r| &*Box::leak(r.into_boxed_str())),
        speeds: has("speeds"),
        paused: has("paused"),
        beside: has("beside"),
        preparing: has("preparing"),
        kept: true,
        saves: false,
        store_id: None,
        steam: std::env::var("SHOT_STEAM")
            .ok()
            .map(|n| &*Box::leak(n.into_boxed_str())),
        // leaked: the picture is taken once, then the program ends
        compare: std::env::var("SHOT_COMPARE")
            .ok()
            .map(|n| &*Box::leak(n.into_boxed_str())),
        size: std::env::var("SHOT_SIZE")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or((0., 0.)),
        game: std::env::var("SHOT_GAME")
            .ok()
            .map(|n| &*Box::leak(n.into_boxed_str())),
        focus_games: false,
        popped: std::env::var("SHOT_POPPED")
            .ok()
            .map(|p| &*Box::leak(p.into_boxed_str())),
        named: std::env::var_os("SHOT_NAMED").is_some(),
        logo: std::env::var("SHOT_LOGO")
            .ok()
            .map(|l| &*Box::leak(l.into_boxed_str())),
        hero: std::env::var("SHOT_HERO").ok().map(|h| {
            let mut parts = h
                .splitn(2, ',')
                .map(|p| &*Box::leak(p.to_string().into_boxed_str()));
            (parts.next().unwrap_or(""), parts.next().unwrap_or(""))
        }),
        dialog: std::env::var("SHOT_DIALOG")
            .ok()
            .map(|d| &*Box::leak(d.into_boxed_str())),
        select: has("preparing").then_some(3),
        keys: std::env::var("SHOT_KEYS").map_or(&[][..], |k| {
            let words: Vec<&'static str> = k
                .split_whitespace()
                .map(|w| &*Box::leak(w.to_string().into_boxed_str()))
                .collect();
            Box::leak(words.into_boxed_slice())
        }),
        scroll: std::env::var("SHOT_SCROLL").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 3).then(|| ((n[0], n[1]), n[2]))
        }),
        then_scroll: std::env::var("SHOT_THEN_SCROLL").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 3).then(|| ((n[0], n[1]), n[2]))
        }),
        wait: std::env::var("SHOT_WAIT")
            .ok()
            .and_then(|w| w.parse().ok())
            .unwrap_or(0.),
        then_click: std::env::var("SHOT_THEN_CLICK").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 2).then(|| (n[0], n[1]))
        }),
        last_click: std::env::var("SHOT_LAST_CLICK").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 2).then(|| (n[0], n[1]))
        }),
        drag: std::env::var("SHOT_DRAG").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 4).then(|| ((n[0], n[1]), (n[2], n[3])))
        }),
        hover: std::env::var("SHOT_HOVER").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 2).then(|| (n[0], n[1]))
        }),
        right: std::env::var("SHOT_RIGHT").ok().and_then(|d| {
            let n: Vec<f32> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 2).then(|| (n[0], n[1]))
        }),
        by_store: has("by-store"),
        comes: has("comes"),
        media: has("media"),
        leftover: has("leftover"),
        cancelling: has("cancelling"),
        alerts: has("alerts"),
        moves: has("moves"),
    })
    .expect("the window renders");
    image.save(&out).expect("the PNG is written");
    println!("{out}");
}
