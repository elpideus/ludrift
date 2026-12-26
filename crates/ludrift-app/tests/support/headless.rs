//! Draws Ludrift's window with no screen and no compositor (gpui's headless renderer). Shared by
//! the render tests and the `shot` example (which includes this file with `#[path]`).

use gpui_kit::component::Root;
use gpui_kit::{AppContext, HeadlessAppContext, px, size};
use image::RgbaImage;
use ludrift_app::shell::{self, Page, Panel, Shell};
use ludrift_app::{WINDOW_SIZE, assets, theme};
use ludrift_core::{AiAccess, Caller};
use std::sync::Arc;
use std::time::Duration;

/// What to draw.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub page: Page,
    pub panel: Option<Panel>,
    /// The library loads nothing; else it reads the real library (or `LUDRIFT_LIBRARY`'s).
    pub empty: bool,
    /// A few pretend games in an empty library (tests never read the real one).
    pub pretend: bool,
    /// Ctrl+K's palette is open.
    pub palette: bool,
    /// An AI assistant asks to change something (the approval dialog shows).
    pub ai_request: bool,
    /// The light colours (else dark, whatever the desktop says).
    pub light: bool,
    /// How the library shows games.
    pub layout: ludrift_app::data::Layout,
    /// Drags the left mouse button from one point to another (logical pixels) before the picture.
    pub drag: Option<((f32, f32), (f32, f32))>,
    /// The pointer rests here (logical pixels) before the drag, so what shows on hover shows.
    pub hover: Option<(f32, f32)>,
    /// Clicks the right button here (logical pixels), after the first click and the keys: the menu it
    /// opens shows; `then_click` picks from it.
    pub right: Option<(f32, f32)>,
    /// The selected pretend game has three pictures (that don't load: only their places show).
    pub media: bool,
    /// The selected pretend game isn't installed, and a stopped install left 21 GB of it.
    pub leftover: bool,
    /// "Stop installing?" is asked for the selected pretend game.
    pub cancelling: bool,
    /// Shows the first-start setup when it isn't done (else never).
    pub setup: bool,
    /// A pretend download in progress (a progress event; nothing downloads).
    pub downloading: bool,
    /// A few pretend downloads (links and torrents) in the list.
    pub links: bool,
    /// A pretend game has several ways to start.
    pub ways: bool,
    /// The selected game's settings are open at this tab: "general", "pictures", "versions", "files",
    /// one of the engine's ("compat", "graphics"…) or "changed".
    pub tab: Option<&'static str>,
    /// The dialog that adds a download is open.
    pub adding: bool,
    /// The installers of this GOG game are offered (uses the network and the sign-in).
    pub installers: Option<(&'static str, &'static str)>,
    /// The selected game's last start failed.
    pub failed: bool,
    /// The same: it was started, and crashed.
    pub crashed: bool,
    /// The selected game runs, and its window does this.
    pub running: Option<ludrift_core::playing::Look>,
    /// The first few installed games have an update.
    pub updates: bool,
    /// "Which library?" is asked for a game to install (or with `moving`, to move).
    pub choosing: bool,
    pub moving: bool,
    /// The game to install has voice languages to choose from.
    pub voices: bool,
    /// The selected game has a version to download before its release.
    pub early: bool,
    /// A link asks to start the selected game.
    pub linked: bool,
    /// "Uninstall?" is asked for the selected pretend game, which leaves 3 GB: its prefix alone, or
    /// one this other game uses too.
    pub uninstalling: Option<&'static str>,
    /// The selected pretend game is one of your own.
    pub own: bool,
    /// The Store page, comparing prices for this game (uses the network).
    pub compare: Option<&'static str>,
    /// The window's size (logical pixels); (0, 0): Ludrift's own first size.
    pub size: (f32, f32),
    /// Opens this game of the library (its name) instead of the first one.
    pub game: Option<&'static str>,
    /// Scrolls at a point (logical pixels) by this many pixels down, before the picture.
    pub scroll: Option<((f32, f32), f32)>,
    /// Scrolls again after the click and the keys.
    pub then_scroll: Option<((f32, f32), f32)>,
    /// Clicks again (logical pixels) after the first click has had its answer.
    pub then_click: Option<(f32, f32)>,
    /// And once more after that one (as on an item of the menu it opened); in the panel's own window
    /// when it's `popped` out.
    pub last_click: Option<(f32, f32)>,
    /// The games have the keyboard's focus (as after a click on one).
    pub focus_games: bool,
    /// The pretend game selected (by its id: 1, 2, 3), instead of the first.
    pub select: Option<i64>,
    /// The pretend games' background picture and logo (files).
    pub hero: Option<(&'static str, &'static str)>,
    /// Where that logo was said to sit ("maker", "bottom-left", "center"), or "none": it's cleared
    /// ("none-center": and its place is the middle).
    pub logo: Option<&'static str>,
    /// Its name was said to stand at the bottom left beside a logo in the middle.
    pub named: bool,
    /// A panel in a window of its own ("settings", "downloads", "alerts", or "game" with a `tab`):
    /// the picture is of that window.
    pub popped: Option<&'static str>,
    /// The dialog that redeems a code: "redeem", at a step "redeem:asking", with a code typed in
    /// "redeem:AAAAA-BBBBB-CCCCC" (see `Redeem::rehearse`).
    /// The dialog that adds a game: "add-game", with a file "add-game:/path/Setup.exe"; "installing"
    /// or "installing-muted": the same with an installer at work. "pictures": the Pictures tab of the
    /// pretend game's settings, with pretend pictures; more states in [`pictures`]. "versions", with
    /// ":steam", ":gog", ":epic", ":password", ":working", ":none" or ":loading": the Versions tab of a
    /// pretend game's settings by itself (alone: of the game `game` of the library). "proton:" and a
    /// game as the engine names it ("proton:steam:268910"): its reports on ProtonDB (uses the network).
    pub dialog: Option<&'static str>,
    /// Keys pressed one after the other, as gpui writes them ("tab", "ctrl-j"), before the picture.
    pub keys: &'static [&'static str],
    /// Seconds to let the network answer before the picture (0: the usual second).
    pub wait: f32,
    /// Windows over the page open where `window.toml` keeps them (else where they first do).
    pub kept: bool,
    /// Where they're moved to is saved there.
    pub saves: bool,
    /// A game downloads, and has for a minute (its speeds).
    pub speeds: bool,
    /// The user paused what downloads.
    pub paused: bool,
    /// A Proton build comes at the same time, and two games are done.
    pub beside: bool,
    /// The third pretend game's Windows folder is being made.
    pub preparing: bool,
    /// The stores are being asked for new games (the library column's mark); with no games, the
    /// first start.
    pub checking: bool,
    /// The stores were just asked again: "new" games came, "nothing", or some couldn't be asked
    /// ("out"); see [`ludrift_app::reloading::rehearse`].
    pub reloaded: Option<&'static str>,
    /// The pretend games are on Epic too, and the library is grouped by store.
    pub by_store: bool,
    /// A game comes into the library, first in the list, after the right click.
    pub comes: bool,
    /// The selected pretend game's Epic id, which finds its settings file (left out: its name in
    /// lower case).
    pub store_id: Option<&'static str>,
    /// That game is on Steam, by its number there, in place of Epic.
    pub steam: Option<&'static str>,
    /// A few pretend notifications in Alerts, some of them new.
    pub alerts: bool,
    /// While the menu that `right` opened is open, what's listed changes: the link that downloads
    /// (`links`) is done, a new notification (`alerts`) comes.
    pub moves: bool,
}

#[path = "pictures.rs"]
mod pictures;

/// Genshin's, about.
fn pretend_voices() -> Vec<ludrift_app::voices::Voice> {
    ["zh-cn", "en-us", "ja-jp", "ko-kr"]
        .map(|id| ludrift_app::voices::Voice {
            id: id.into(),
            bytes: 17_900_000_000,
            wanted: id == "en-us",
            games_own: false,
        })
        .to_vec()
}

/// The first pretend link, while it downloads.
const DOWNLOADING: (&str, u64) = ("running", 41);

/// The pretend links of the Downloads window; `first`: the state and the speed of the first one.
fn pretend_links(first: (&str, u64)) -> ludrift_core::Event {
    let link = |id: u64, name: &str, state: &str, done: u64, speed: u64| {
        serde_json::json!({ "id": id, "name": name, "state": state, "done": done << 20,
            "total": 795u64 << 20, "speed": speed << 20, "folder": "/home/you/Downloads",
            "file": format!("/home/you/Downloads/{name}"),
            "finished": (state == "done").then(|| std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()) - id * 4000),
            "why": (state == "failed").then_some("The server doesn't have this file.") })
    };
    ludrift_core::Event::new(
        "downloads.changed",
        serde_json::json!({ "waits": null, "items": [
            link(5, "debian-13.8.0-amd64-netinst.iso", first.0, 340, first.1),
            link(4, "Big Buck Bunny", "paused", 120, 0),
            link(3, "setup_alone_in_the_dark_3_1.0_cs_(28191).exe", "done", 795, 0),
            link(2, "mod_pack.zip", "failed", 0, 0),
            link(1, "A soundtrack.zip", "done", 795, 0),
        ]}),
    )
}

/// The pretend notifications, the oldest first: how long ago (seconds), title, body, and the game or
/// the conversation it's about.
const ALERTS: [(u64, &str, &str, &str); 6] = [
    (3 * 86_400, "Ludrift 0.4.1", "Installed.", ""),
    (86_400, "Syberia", "Installed.", "steam:46500"),
    (
        7_300,
        "Wuthering Waves",
        "Update stopped: no space left on the drive. 31 GB needed, 12 GB free. Free some space, \
         then start it again from Downloads.",
        "epic:wuwa",
    ),
    (3_700, "Epic Games", "Epic Games sign-in needed.", ""),
    (300, "Ana", "Up for a round tonight?", "steam:chat:1"),
    (20, "Cuphead", "Update installed.", "steam:268910"),
];

/// Pretend notification `n`, as it comes from the engine.
fn alert(n: usize) -> ludrift_core::Notification {
    let (_, title, body, about) = ALERTS[n];
    let chat = about.starts_with("steam:chat:");
    ludrift_core::Notification {
        title: title.into(),
        body: body.into(),
        game: (!chat && !about.is_empty()).then(|| about.into()),
        group: chat.then(|| about.into()),
    }
}

/// Puts it in the list, at its time; no toast.
fn list_alert(list: &mut ludrift_app::notices::Notices, n: usize) {
    let at = ludrift_app::notices::now() - ALERTS[n].0;
    ludrift_app::notices::add(&mut list.list, &alert(n), at, &mut (n as u64 + 1));
}

/// The colours are process-wide (dark or light): renders take turns.
pub fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Renders one view of the window. Err: no usable renderer here.
pub fn render(view: View) -> Result<RgbaImage, String> {
    render_in(&turn(), view)
}

/// [`render`], in a turn that's kept for more than one picture.
pub fn render_in(
    _: &std::sync::MutexGuard<'static, ()>,
    mut view: View,
) -> Result<RgbaImage, String> {
    if view.size.0 <= 0. {
        view.size = WINDOW_SIZE;
    }
    let engine = Arc::new(ludrift_modules::engine().map_err(|e| e.to_string())?);
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::force(Some(view.light));
        theme::apply(cx);
        shell::init(cx);
        ludrift_app::float::rehearse(view.kept, view.saves, cx);
    });
    if let Some(which) = view.dialog.and_then(|d| d.strip_prefix("versions")) {
        return versions(&mut cx, engine, &view, which.trim_start_matches(':'));
    }
    let library = cx.update(|cx| shell::library_model(engine.clone(), view.empty, cx));
    let games = library.clone();
    cx.update(|cx| library.update(cx, |l, _| l.layout = view.layout));
    // (of a real game, `art.*` answers itself)
    if let Some(d) = view.dialog.filter(|d| d.starts_with("pictures"))
        && view.pretend
    {
        cx.update(|cx| pictures::rehearse(d, cx));
    }
    let mut shell_entity = None;
    let window = cx
        .open_window(size(px(view.size.0), px(view.size.1)), |window, cx| {
            let shell = cx.new(|cx| {
                let shell = Shell::new(library, window, cx).with_view(view.page, view.panel);
                if view.setup {
                    shell
                } else {
                    shell.skip_setup()
                }
            });
            shell_entity = Some(shell.clone());
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .map_err(|e| e.to_string())?;
    if let (Some(name), Some(shell)) = (view.compare, &shell_entity) {
        cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| s.compare_prices(name.to_string(), window, cx))
        })
        .map_err(|e| e.to_string())?;
    }
    if view.downloading {
        engine.emit(&ludrift_core::Event::new(
            "downloads.progress",
            match view.speeds {
                // the other one works: this one has its turn after it
                true => serde_json::json!({ "name": "Warframe", "what": "wait", "of": "update",
                    "done": 0, "total": 0 }),
                false => serde_json::json!({ "name": "Warframe", "what": "update", "done": 42,
                    "total": 100 }),
            },
        ));
        engine.emit(&ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": "Syberia", "what": "paused", "of": "install",
                "done": 7u64 << 30, "total": 10u64 << 30,
                "why": "It goes on when the game is closed.", "wait": { "kind": "game" } }),
        ));
    }
    if let Some(d @ ("installing" | "installing-muted")) = view.dialog {
        engine.emit(&ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": "Syberia", "what": "setup", "done": 3u64 << 30,
                "total": 80u64 << 30, "muted": d == "installing-muted" }),
        ));
    }
    if let Some(shell) = &shell_entity {
        cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| {
                if view.adding {
                    s.add_download(window, cx);
                }
                if let Some((name, id)) = view.installers {
                    s.installers(name.into(), id.into(), cx);
                }
            })
        })
        .map_err(|e| e.to_string())?;
    }
    if view.ai_request {
        engine.set_ai_access(AiAccess::Ask);
        let e = engine.clone();
        // waits for an answer that never comes; the program ends after the picture
        std::thread::spawn(move || {
            e.call(
                Caller::Ai,
                "game.favorite",
                serde_json::json!({ "game": "Syberia", "on": true }),
            )
        });
    }
    // nothing is caught halfway through a fade
    cx.update(|cx| cx.set_reduce_motion(true));
    // let the library load, then the images it names (both happen off the UI thread); the
    // window's own timers (AI requests, library changes) run on the test clock
    let quick =
        view.empty && !view.ai_request && view.compare.is_none() && view.installers.is_none();
    let rounds = if quick {
        2
    } else {
        20.max((view.wait * 1000. / 300.) as usize)
    };
    let mut picked = view.game.is_none();
    for _ in 0..rounds {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        cx.advance_clock(Duration::from_millis(250));
        // the game asked for, once the library has loaded
        if !picked && let Some(name) = view.game {
            cx.update(|cx| {
                let id = games
                    .read(cx)
                    .games
                    .iter()
                    .find(|g| g.name.eq_ignore_ascii_case(name))
                    .map(|g| g.id);
                if let Some(id) = id {
                    games.update(cx, |l, cx| l.select(id, cx));
                    picked = true;
                }
            });
        }
    }
    // the line they stand in
    if view.downloading || view.links || view.speeds {
        let (games, links) = (["Syberia", "Warframe"], ["link:5", "link:4"]);
        let mut items: Vec<serde_json::Value> = Vec::new();
        for (n, name) in games.into_iter().enumerate() {
            if view.downloading || (view.speeds && n == 0) {
                items.push(
                    serde_json::json!({ "item": format!("game:{}", n + 2), "name": name,
                    "paused": view.paused && n == 0 }),
                );
            }
        }
        for (n, item) in links.into_iter().enumerate().filter(|_| view.links) {
            items.push(serde_json::json!({ "item": item, "name": "", "paused": n == 1 }));
        }
        let now = (!view.paused).then(|| items[0]["item"].clone());
        engine.emit(&ludrift_core::Event::new(
            "downloads.line",
            serde_json::json!({ "items": items, "held": view.paused, "now": now }),
        ));
    }
    if view.links {
        let first = match view.speeds || view.downloading {
            true => ("waiting", 0),
            false => DOWNLOADING,
        };
        engine.emit(&pretend_links(first));
    }
    if view.links {
        // the window's own clock: it looks at the list now and then
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    if view.pretend {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                for (id, name) in ["Cuphead", "Syberia", "Warframe"].into_iter().enumerate() {
                    let mut game = serde_json::json!({ "id": id + 1, "name": name,
                        "stores": ["steam"], "installed": true, "playtime_minutes": 41 });
                    if let Some((hero, logo)) = view.hero {
                        game["art"] = serde_json::json!({ "hero": hero, "logo": logo });
                    }
                    match view.logo {
                        Some(none @ ("none" | "none-center")) => {
                            game["art"]["logo"] = serde_json::Value::Null;
                            game["cleared"] = serde_json::json!(["logo"]);
                            if none == "none-center" {
                                game["logo_place"] = "center".into();
                            }
                        }
                        place => game["logo_place"] = place.into(),
                    }
                    if view.named {
                        game["name_with_logo"] = true.into();
                    }
                    l.games.extend(serde_json::from_value(game));
                }
                // everything about the game still on its way, for the shapes that stand for it
                if std::env::var_os("SHOT_LOADING").is_some() {
                    use ludrift_app::data::Part;
                    let id = view.select.unwrap_or(1);
                    l.coming
                        .extend([Part::Details, Part::News, Part::Reviews].map(|p| (id, p)));
                    l.verdicts.insert(id, None);
                    l.prices.insert(id, None);
                    l.buying.players.insert(id, None);
                    l.buying.videos.insert(id, None);
                    l.buying.critics.insert(id, None);
                    l.buying.dlc.insert(id, None);
                }
                if view.media {
                    let shots = ["one", "two", "three"].map(|n| format!("/nonexistent/{n}.jpg"));
                    l.details.insert(
                        view.select.unwrap_or(1),
                        Some(ludrift_core::GameDetails {
                            screenshots: shots.to_vec(),
                            ..Default::default()
                        }),
                    );
                }
                if view.by_store {
                    l.group = ludrift_app::data::Group::Store;
                    for g in &mut l.games {
                        g.stores = vec!["steam".into(), "epic".into()];
                    }
                }
                // (as if the stores had listed them)
                l.listed += 1;
                l.selected = Some(view.select.unwrap_or(1));
                if view.checking {
                    l.checking = 1;
                }
                // its settings open (an Epic game's: its settings file is made on the first change)
                if view.panel == Some(Panel::Game) || view.tab.is_some() {
                    let id = view.select.unwrap_or(1);
                    let name = ["Cuphead", "Syberia", "Warframe"][(id as usize - 1).min(2)];
                    let here = !view.leftover;
                    let store = match view.steam {
                        Some(_) => "steam",
                        None if view.own => "custom",
                        None => "epic",
                    };
                    let store_id = view.steam.or(view.store_id);
                    let folder = "/home/you/Games/Cuphead";
                    let program = format!("{folder}/Cuphead.exe");
                    l.info = serde_json::from_value(serde_json::json!({ "id": id, "name": name,
                        "stores": [store], "installed": here, "playtime_minutes": 41,
                        "own": view.own.then(|| serde_json::json!({ "program": program })),
                        "copies": [{ "store": store,
                            "store_id": store_id.map_or(name.to_lowercase(), String::from),
                            "installed": here, "cared_for": !view.own,
                            "size_bytes": here.then_some(4_044_947_883u64),
                            "install_dir": here.then_some(folder) }] }))
                    .ok();
                }
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if let (true, Some(shell)) = (view.alerts, &shell_entity) {
        cx.update(|cx| {
            let notices = shell.read(cx).notices.clone();
            notices.update(cx, |list, cx| {
                // the last one comes when they move
                for n in 0..ALERTS.len() - 1 {
                    list_alert(list, n);
                    // the old ones were looked at
                    list.list[0].read = n < 2;
                }
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if let Some(which) = view.reloaded {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                ludrift_app::reloading::rehearse(l, which);
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    // the first start: no games yet, while the stores are asked
    if view.checking && !view.pretend {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                l.checking = 1;
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.speeds {
        // most of a minute of a game downloading, on the window's own clock
        let mut done = 9u64 << 30;
        for second in 0..70u64 {
            // (it stalls once, as they do)
            let rate = match second {
                44..49 => 6 + second % 3,
                _ => 38 + (second * 7) % 23 + (second / 9) % 3 * 9,
            };
            done += rate << 20;
            engine.emit(&ludrift_core::Event::new(
                "downloads.progress",
                serde_json::json!({ "name": "Syberia", "what": "install", "done": done,
                    "total": 24u64 << 30, "speed": rate << 20, "disk": (rate + rate / 3) << 20 }),
            ));
            for _ in 0..4 {
                cx.advance_clock(Duration::from_millis(250));
                cx.run_until_parked();
            }
        }
    }
    if view.beside {
        let tell = |v: serde_json::Value| {
            engine.emit(&ludrift_core::Event::new("downloads.progress", v));
            cx.advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        };
        tell(
            serde_json::json!({ "name": "GE-Proton10-26", "what": "", "done": 210u64 << 20,
            "total": 480u64 << 20 }),
        );
        for (name, what) in [("Wuthering Waves", "update"), ("SilverPalace", "install")] {
            tell(
                serde_json::json!({ "name": name, "what": what, "done": 1u64 << 30,
                "total": 31u64 << 30 }),
            );
            tell(
                serde_json::json!({ "name": name, "what": what, "done": 1, "total": 1, "ok": true }),
            );
        }
    }
    if view.preparing {
        engine.emit(&ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": "Warframe", "what": "prepare", "done": 40, "total": 100 }),
        ));
        cx.advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    if view.paused {
        engine.emit(&ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": "Syberia", "what": "paused", "of": "install",
                "done": 12u64 << 30, "total": 24u64 << 30 }),
        ));
        cx.advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    if view.leftover {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let id = l.selected.unwrap_or(1);
                if let Some(g) = l.games.iter_mut().find(|g| g.id == id) {
                    g.installed = false;
                }
                l.leftovers.insert(
                    id,
                    Some(ludrift_app::data::Leftover {
                        store: "epic".into(),
                        folder: "/home/you/Games/Ludrift/PC_Games/Epic/rocketleague".into(),
                        bytes: 22_870_000_000,
                    }),
                );
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.cancelling {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                l.confirm_cancel = Some(l.selected.unwrap_or(1));
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.ways {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let list = ["Play", "with DirectX 11", "Level editor"].map(|name| {
                    ludrift_app::ways::Way {
                        id: format!("store:{name}"),
                        name: name.into(),
                        default: name == "Play",
                        ..Default::default()
                    }
                });
                l.ways.insert(l.selected.unwrap_or(1), list.to_vec());
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if let (Some(tab), Some(shell)) = (view.tab, &shell_entity) {
        cx.update(|cx| shell.update(cx, |s, cx| s.game_settings_at(tab, cx)));
        // its settings and what's in the tab come from the engine (or are still on their way)
        let rounds = match std::env::var_os("SHOT_LOADING") {
            Some(_) => 0,
            None => 12.max((view.wait * 1000. / 300.) as usize),
        };
        for _ in 0..rounds {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
    }
    if view.updates {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let chosen = l.selected;
                for g in l.games.iter_mut().take(2) {
                    g.installed = true;
                    g.update = Some("1.4.2".into());
                }
                if let Some(g) = l.games.iter_mut().find(|g| Some(g.id) == chosen) {
                    g.update = Some("1.4.2".into());
                }
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.early {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let next = ludrift_app::data::Next {
                    version: "6.5.0".into(),
                    ready: false,
                };
                l.nexts.insert(l.selected.unwrap_or(1), next);
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.choosing || view.moving {
        let place = |folder: &str, free: u64| ludrift_app::libraries::Place {
            folder: folder.into(),
            there: true,
            free,
            ..Default::default()
        };
        let mut places = vec![
            place("/mnt/Storage/Ludrift", 1_527_000_000_000),
            place("/mnt/USB/Ludrift", 2_100_000_000),
        ];
        if view.choosing {
            places.insert(0, place("/home/you/Games/Ludrift", 412_000_000_000));
        }
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                l.choice = Some(ludrift_app::libraries::Choice {
                    game: l.selected.unwrap_or(0),
                    moving: view.moving,
                    picked: places[0].folder.clone(),
                    places,
                    size: view.moving.then_some(4_044_947_883),
                    voices: match view.voices {
                        true => pretend_voices(),
                        false => Vec::new(),
                    },
                });
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if let Some(other) = view.uninstalling {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let id = l.selected.unwrap_or(1);
                if view.own {
                    // pretend games have no details of their own
                    l.info = serde_json::from_value(serde_json::json!({
                        "id": id, "name": "Cuphead", "added": 0, "last_played": null,
                        "rating": null,
                        "copies": [{ "store": "custom", "installed": true }],
                        "own": { "folder": "/games/Cuphead" },
                    }))
                    .ok();
                }
                l.confirm_uninstall = Some(id);
                l.rest = Some((
                    id,
                    ludrift_app::data::Rest {
                        size_bytes: 3 << 30,
                        shared_with: (!other.is_empty())
                            .then(|| other.into())
                            .into_iter()
                            .collect(),
                    },
                ));
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.linked {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                l.confirm_start = Some(l.selected.unwrap_or(0));
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if let Some(look) = view.running {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                l.play.told(vec![ludrift_core::playing::Session {
                    game: l.selected,
                    phase: ludrift_core::playing::Phase::Running,
                    look,
                    ..Default::default()
                }]);
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    if view.failed || view.crashed {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                if let Some(id) = l.selected {
                    let why = match view.crashed {
                        true => "It crashed after 3 s (signal 11).",
                        false => "Steam is busy (an install or a game): try again when it's done.",
                    };
                    ludrift_app::play::fail(id, why.into());
                    cx.notify();
                }
            })
        });
        cx.run_until_parked();
    }
    if let (Some(d), Some(shell)) = (view.dialog, &shell_entity) {
        cx.update_window(window.into(), |_, w, cx| {
            shell.update(cx, |s, cx| match d {
                d if d.starts_with("pictures") => s.game_settings_at("pictures", cx),
                d if d.starts_with("redeem") => {
                    s.redeem_at(d.strip_prefix("redeem:").unwrap_or(""), w, cx)
                }
                "installing" | "installing-muted" => s.game_at_work("Syberia".into(), w, cx),
                d if d.starts_with("proton:") => {
                    s.proton_reports(d["proton:".len()..].into(), "A game".into(), cx)
                }
                d => s.add_game(d.strip_prefix("add-game:").map(Into::into), w, cx),
            })
        })
        .map_err(|e| e.to_string())?;
        for _ in 0..4.max((view.wait * 20.) as usize) {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let scroll = |cx: &mut HeadlessAppContext, ((x, y), down): ((f32, f32), f32)| {
        use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, point};
        let event = PlatformInput::Scroll(ScrollEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
            ..Default::default()
        });
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(event, cx);
        })
        .ok();
        for _ in 0..4 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
    };
    if let Some(s) = view.scroll {
        scroll(&mut cx, s);
    }
    let drag = |cx: &mut HeadlessAppContext,
                on: gpui_kit::AnyWindowHandle,
                (from, to): ((f32, f32), (f32, f32))| {
        use gpui_kit::{
            MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point,
        };
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        let mut send = |e: PlatformInput| {
            cx.update_window(on, |_, w, cx| {
                w.dispatch_event(e, cx);
            })
            .ok();
            cx.run_until_parked();
        };
        send(PlatformInput::MouseMove(MouseMoveEvent {
            position: at(from),
            ..Default::default()
        }));
        send(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at(from),
            click_count: 1,
            ..Default::default()
        }));
        for step in 1..=8 {
            let t = step as f32 / 8.0;
            send(PlatformInput::MouseMove(MouseMoveEvent {
                position: at((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)),
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }));
        }
        send(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at(to),
            click_count: 1,
            ..Default::default()
        }));
    };
    if let Some((x, y)) = view.hover {
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(
                gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                    position: gpui_kit::point(px(x), px(y)),
                    ..Default::default()
                }),
                cx,
            );
        })
        .map_err(|e| e.to_string())?;
        // drawn again with what shows on hover, before the click
        for _ in 0..5 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
    }
    if let Some(d) = view.drag {
        drag(&mut cx, window.into(), d);
    }
    if let (true, Some(shell)) = (view.focus_games, &shell_entity) {
        cx.update_window(window.into(), |_, window, cx| {
            let focus = shell.read(cx).games_focus();
            window.focus(&focus, cx)
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    for key in view.keys {
        let stroke = gpui_kit::Keystroke::parse(key).map_err(|e| e.to_string())?;
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_keystroke(stroke, cx);
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    // what a click or a key asked for comes from the network too
    if view.wait > 0. && (view.drag.is_some() || !view.keys.is_empty()) {
        for _ in 0..rounds {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
    }
    if let Some(at) = view.right {
        click(&mut cx, window.into(), gpui_kit::MouseButton::Right, at)?;
    }
    if let (true, Some(shell)) = (view.moves, &shell_entity) {
        if view.links {
            engine.emit(&pretend_links(("done", 0)));
        }
        if view.alerts {
            cx.update(|cx| {
                let notices = shell.read(cx).notices.clone();
                notices.update(cx, |list, cx| {
                    list_alert(list, ALERTS.len() - 1);
                    cx.notify();
                })
            });
        }
        for _ in 0..4 {
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(250));
        }
    }
    if view.comes {
        cx.update(|cx| {
            games.update(cx, |l, cx| {
                let game = serde_json::json!({ "id": 9, "name": "Abzu", "stores": ["steam"],
                    "installed": true });
                l.games
                    .insert(0, serde_json::from_value(game).expect("a game"));
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    let last = view.last_click.filter(|_| view.popped.is_none());
    for p in [view.then_click, last].into_iter().flatten() {
        drag(&mut cx, window.into(), (p, p));
        for _ in 0..rounds {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
    }
    if let Some(s) = view.then_scroll {
        scroll(&mut cx, s);
    }
    if view.palette {
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(ludrift_app::palette::TogglePalette), cx)
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    if let (Some(which), Some(shell)) = (view.popped, &shell_entity) {
        cx.update_window(window.into(), |_, _, cx| {
            shell.update(cx, |s, cx| match which {
                "downloads" => s.pop_out_panel(Panel::Downloads, cx),
                "alerts" => s.pop_out_panel(Panel::Notifications, cx),
                "toast" => s.notices.update(cx, |list, cx| list.push(alert(2), cx)),
                "game" => s.pop_out_game(cx),
                _ => s.pop_out_settings(cx),
            })
        })
        .map_err(|e| e.to_string())?;
        for _ in 0..10 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(50));
            cx.advance_clock(Duration::from_millis(250));
        }
        let other = cx
            .update(|cx| cx.windows())
            .into_iter()
            .find(|w| w.window_id() != window.window_id())
            .ok_or("no window of its own")?;
        if let Some(p) = view.last_click {
            drag(&mut cx, other, (p, p));
            for _ in 0..rounds {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(50));
                cx.advance_clock(Duration::from_millis(250));
            }
        }
        return cx.capture_screenshot(other).map_err(|e| e.to_string());
    }
    cx.capture_screenshot(window.into())
        .map_err(|e| e.to_string())
}

/// A button pressed and let go at a point (logical pixels), and the answer waited for.
fn click(
    cx: &mut HeadlessAppContext,
    window: gpui_kit::AnyWindowHandle,
    button: gpui_kit::MouseButton,
    (x, y): (f32, f32),
) -> Result<(), String> {
    let position = gpui_kit::point(px(x), px(y));
    for e in [
        gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
            position,
            ..Default::default()
        }),
        gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
    ] {
        cx.update_window(window, |_, w, cx| {
            w.dispatch_event(e, cx);
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    for _ in 0..4 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        cx.advance_clock(Duration::from_millis(250));
    }
    Ok(())
}

/// The Versions tab on the ground its window gives it.
struct Tab(gpui_kit::Entity<ludrift_app::versions::Versions>);

impl gpui_kit::Render for Tab {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{
            InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
        };
        use gpui_kit::{Styled as _, div};
        div()
            .id("tab")
            .size_full()
            .overflow_y_scroll()
            .p(px(16.))
            .bg(theme::flyout())
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .child(self.0.clone())
    }
}

/// The Versions tab by itself: of a game of the library, or as `versions.json` says it is.
fn versions(
    cx: &mut HeadlessAppContext,
    engine: Arc<ludrift_core::Engine>,
    view: &View,
    which: &str,
) -> Result<RgbaImage, String> {
    use ludrift_app::versions::Versions;
    let told: serde_json::Value =
        serde_json::from_str(include_str!("versions.json")).map_err(|e| e.to_string())?;
    let game = view.game.filter(|_| which.is_empty()).and_then(|name| {
        let input = serde_json::json!({ "game": name });
        let info = engine.call(Caller::Window, "game.info", input).ok()?;
        info["id"].as_i64()
    });
    let mut tab = None;
    let window = cx
        .open_window(size(px(view.size.0), px(view.size.1)), |window, cx| {
            let v = cx.new(|cx| Versions::new(engine.clone(), game.unwrap_or(-1), cx));
            tab = Some(v.clone());
            let host = cx.new(|_| Tab(v));
            cx.new(|cx| Root::new(host, window, cx))
        })
        .map_err(|e| e.to_string())?;
    cx.update(|cx| cx.set_reduce_motion(true));
    if which == "loading" {
        return cx
            .capture_screenshot(window.into())
            .map_err(|e| e.to_string());
    }
    for _ in 0..20.max((view.wait * 20.) as usize) {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(v) = tab.filter(|_| !which.is_empty()) {
        let mut case = told[which].clone();
        if let Some(other) = case["list"].as_str() {
            case["list"] = told[other]["list"].clone();
        }
        cx.update(|cx| v.update(cx, |v, cx| v.rehearse(&case, cx)));
        cx.run_until_parked();
    }
    if let Some(((x, y), down)) = view.scroll {
        use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, point};
        let event = PlatformInput::Scroll(ScrollEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
            ..Default::default()
        });
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(event, cx);
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    // a box clicked and typed into (the search)
    if let Some(at) = view.then_click {
        click(cx, window.into(), gpui_kit::MouseButton::Left, at)?;
    }
    for key in view.keys {
        let stroke = gpui_kit::Keystroke::parse(key).map_err(|e| e.to_string())?;
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_keystroke(stroke, cx);
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    if let Some(at) = view.right {
        click(cx, window.into(), gpui_kit::MouseButton::Right, at)?;
    }
    cx.capture_screenshot(window.into())
        .map_err(|e| e.to_string())
}
