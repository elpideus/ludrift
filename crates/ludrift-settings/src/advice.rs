//! Advice on a game's settings page: one short line under a setting, said while it holds, with a
//! change to make where there is one. It looks at the settings' values together with this PC: its
//! screen, its cards, the programs that are here and the Proton build the game runs with.
//!
//! What isn't known gives no advice, and a line that is waved away stays away: for the game (`[advice]`
//! in its file), or for every game (in settings.toml). One line per setting at most: the first of
//! [`RULES`] that holds for it.
//!
//! [`fit`] also fits the choices that depend on the screen to it: its frame caps, its refresh rates.

use crate::mouse::Reach;
use crate::page::{Item, Page};
use crate::plan;
use crate::schema::Choice;
use crate::screen::{self, Screen};
use crate::value::Value;
use ludrift_steam::System;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One line of advice, as the page gives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Advice {
    /// What `settings.advice` hides it by.
    pub id: &'static str,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
}

/// What it offers to do: values for `settings.set`, together (one change to undo).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub label: String,
    pub values: BTreeMap<String, Value>,
}

/// What the page knows of its game, for the rules.
#[derive(Clone, Debug, Default)]
pub struct Game {
    /// the settings' values, with the facts (facts.rs)
    pub values: BTreeMap<String, Value>,
    /// its folder was looked through: `dlss`, `fsr` and `xess` are what it ships
    pub folder: bool,
    /// it starts as a Linux game: nothing here that Proton or DXVK does reaches it
    pub native: bool,
    /// the version on this PC, where the one that starts next is another
    pub other_version: Option<System>,
    /// it runs in a sandbox that brings its own programs (Sober)
    pub sandboxed: bool,
    /// the advice waved away for this game
    pub waved: BTreeSet<String>,
    /// and for every game
    pub waved_everywhere: BTreeSet<String>,
}

/// What the rules need to know of this PC.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub screens: Vec<Screen>,
    /// the graphics cards, `10de:2504`
    pub cards: Vec<String>,
    /// programs a setting would use that aren't here
    pub missing: BTreeSet<String>,
    /// whether a mouse here has a DPI Ludrift can set
    pub mouse: Reach,
    /// the frame cap in MangoHud's own settings file
    pub mangohud_cap: Option<i64>,
    /// Ludrift tells GameMode of the games it starts
    pub gamemode: bool,
    /// the Proton build the game runs with
    pub build: Option<Build>,
}

/// A Proton build, and what it brings.
#[derive(Clone, Debug, Default)]
pub struct Build {
    pub name: String,
    pub low_latency: bool,
    pub fsr4: bool,
}

impl Build {
    /// What a build brings is what its `proton` script reads. None: it has no such script.
    pub fn read(name: &str, folder: &std::path::Path) -> Option<Build> {
        let script = std::fs::read(folder.join("proton")).ok()?;
        let script = String::from_utf8_lossy(&script);
        Some(Build {
            name: name.to_string(),
            low_latency: script.contains("PROTON_DXVK_LOWLATENCY"),
            fsr4: script.contains("PROTON_FSR4_UPGRADE"),
        })
    }
}

/// The cap that keeps a game within what a screen with variable refresh can follow. At the screen's
/// own rate a frame that comes early falls out of it (it tears, or waits as with plain VSync), so the
/// cap leaves a little over a quarter of a millisecond per frame: 3600 × Hz ÷ (Hz + 3600), which is
/// what NVIDIA's Reflex caps at (138 of 144 Hz, 157 of 165, 225 of 240). At low rates that is less
/// than the 3 frames Blur Busters measured to be needed, so it's at least those.
pub fn cap_within(hz: u32) -> i64 {
    let hz = i64::from(hz);
    (3600 * hz / (hz + 3600)).min(hz - 3).max(1)
}

/// What a rule looks at.
struct Seen<'a> {
    game: &'a Game,
    pc: &'a Around,
    settings: &'a [Item],
}

impl Seen<'_> {
    fn on(&self, key: &str) -> bool {
        self.game.values.get(key).is_some_and(Value::as_bool)
    }
    fn text(&self, key: &str) -> &str {
        self.game.values.get(key).map_or("", Value::as_str)
    }
    fn num(&self, key: &str) -> i64 {
        let n = self.game.values.get(key).and_then(Value::as_f64);
        n.unwrap_or(0.) as i64
    }
    fn item(&self, key: &str) -> Option<&Item> {
        self.settings.iter().find(|i| i.def.key == key)
    }
    /// The value is the one the game's community profile suggests, for a reason of the game's.
    fn followed(&self, key: &str) -> bool {
        self.item(key).is_some_and(|i| i.suggested_why.is_some())
    }
    /// The screen the game is taken to be on, and what to call it.
    fn screen(&self) -> Option<(&Screen, &'static str)> {
        let screen = screen::main(&self.pc.screens)?;
        let name = match (self.pc.screens.len(), screen.primary) {
            (1, _) => "Your screen",
            (_, true) => "Your primary screen",
            _ => "Your largest screen",
        };
        Some((screen, name))
    }
    /// The most frames that show in a second: Gamescope's rate, else the screen's.
    fn shown(&self) -> Option<i64> {
        if self.on("gamescope") && self.num("refresh_rate") > 0 {
            return Some(self.num("refresh_rate"));
        }
        let (screen, _) = self.screen()?;
        (screen.refresh > 0).then_some(i64::from(screen.refresh))
    }
    /// The cap that keeps the game within variable refresh, where that reaches the game: on in the
    /// desktop, and in Gamescope if the game is in it.
    fn within(&self) -> Option<i64> {
        let (screen, _) = self.screen()?;
        let reaches = screen.vrr_on == Some(true)
            && (!self.on("gamescope") || self.on("adaptive_sync"))
            && screen.refresh > 30;
        reaches.then(|| cap_within(screen.refresh))
    }
    /// The game was set to draw with something other than DirectX 8 to 12.
    fn vulkan(&self) -> bool {
        self.text("graphics_api") == "vulkan"
    }
    /// The game was set to draw with DirectX. Else it isn't known, and what only reaches such a game is
    /// said to.
    fn directx(&self) -> bool {
        self.text("graphics_api").starts_with("d3d")
    }
    /// The frame cap doesn't reach the game: it's DXVK's and vkd3d-proton's, and MangoHud's for a
    /// Linux game (see plan.rs).
    fn beyond_cap(&self) -> bool {
        match self.game.native {
            true => !self.on("mangohud"),
            false => self.vulkan(),
        }
    }
    /// What a cap or a forced VSync does is known to reach this very game: it was set to draw with
    /// DirectX, or MangoHud holds it.
    fn reached(&self) -> bool {
        self.directx() || self.game.native
    }
    /// It may be one of the games DXVK holds at 60 by itself, for their physics, speed or input go wrong
    /// above it (42 of the profiles in DXVK 3.2.1). Most are old and use DirectX 8 or 9, but Fallout 4
    /// is one too: nothing here tells them for certain. One that brings a new upscaler or draws with
    /// DirectX 12 isn't.
    fn maybe_held(&self) -> bool {
        let new = self.game.folder && ["dlss", "fsr", "xess"].iter().any(|k| self.on(k));
        !new && !self.game.native && !self.vulkan() && self.text("graphics_api") != "d3d12"
    }
    fn missing(&self, program: &str) -> bool {
        !self.game.sandboxed && self.pc.missing.contains(program)
    }
}

/// A line, and the change it offers.
struct Say(String, Option<Change>);

fn say(text: impl Into<String>) -> Option<Say> {
    Some(Say(text.into(), None))
}

impl Say {
    fn offer(mut self, label: impl Into<String>, values: &[(&str, Value)]) -> Say {
        self.1 = Some(Change {
            label: label.into(),
            values: values
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        });
        self
    }
}

struct Rule {
    id: &'static str,
    /// the setting it's said under
    key: &'static str,
    says: fn(&Seen) -> Option<Say>,
}

const fn rule(id: &'static str, key: &'static str, says: fn(&Seen) -> Option<Say>) -> Rule {
    Rule { id, key, says }
}

/// Every rule, the more important first where one setting has several.
const RULES: &[Rule] = &[
    rule("other-version", "runtime", |s| {
        let (here, next) = match s.game.other_version? {
            System::Linux => ("Linux", "Windows"),
            System::Windows => ("Windows", "Linux"),
        };
        say(format!(
            "The {here} version is on this PC. Steam downloads the {next} one in its place before the next start."
        ))
    }),
    // the programs a setting needs: without one of the first four the game doesn't start
    rule("run-before-missing", "run_before", run_before_missing),
    rule("gamescope-missing", "gamescope", |s| {
        not_here(s, "gamescope", "gamescope", "Gamescope")
    }),
    rule("mangohud-missing", "mangohud", |s| {
        not_here(s, "mangohud", "mangohud", "MangoHud")
    }),
    rule("obs-missing", "obs_capture", |s| {
        not_here(s, "obs_capture", "obs-gamecapture", "obs-vkcapture")
    }),
    rule("clipboard-missing", "clipboard", |s| {
        if !s.on("clipboard") || !s.missing("gamescope-clipboard") {
            return None;
        }
        say("This needs gamescope-clipboard, which isn't on this PC: nothing is pasted.")
    }),
    rule("mouse-missing", "mouse", |s| {
        if s.text("mouse") != "dpi" {
            return None;
        }
        match s.pc.mouse {
            Reach::Yes => None,
            Reach::No => say(
                "No mouse here has a DPI Ludrift can set: it takes a Razer one and OpenRazer's \
                 driver. The mouse keeps its speed.",
            ),
            Reach::Locked => say(
                "OpenRazer's driver doesn't let you set the mouse's DPI: your user isn't in its \
                 group. The mouse keeps its speed.",
            ),
        }
    }),
    // the frame rate
    rule("screen-slow", "frame_cap", screen_slow),
    rule("vrr-off", "frame_cap", vrr_off),
    rule("cap-vulkan", "frame_cap", |s| {
        if s.num("frame_cap") == 0 || !s.beyond_cap() {
            return None;
        }
        if s.game.native {
            return say(
                "In a Linux game, MangoHud holds the cap, and it's off: the cap does nothing.",
            )
            .map(|a| a.offer("Turn MangoHud on", &[("mangohud", true.into())]));
        }
        say("The cap is for DirectX games, and this one is set to Vulkan: it does nothing.")
    }),
    rule("cap-mangohud", "frame_cap", cap_mangohud),
    rule("cap-vrr", "frame_cap", cap_vrr),
    rule("cap-over", "frame_cap", cap_over),
    rule("cap-held", "frame_cap", |s| {
        if s.num("frame_cap") <= 60 || !s.maybe_held() || s.followed("frame_cap") {
            return None;
        }
        say("Some games go wrong above 60: DXVK holds those at 60, and a cap here replaces that.")
    }),
    rule("vsync-vulkan", "vsync", |s| {
        if !forced(s) || s.on("mangohud") || !s.beyond_cap() {
            return None;
        }
        say(match s.game.native {
            true => "This reaches DirectX games, and this is a Linux game. With MangoHud on it works.",
            false => {
                "This reaches DirectX games, and the game is set to Vulkan. With MangoHud on it works."
            }
        })
        .map(|a| a.offer("Turn MangoHud on", &[("mangohud", true.into())]))
    }),
    rule("vsync-vrr", "vsync", vsync_vrr),
    rule("vsync-own", "vsync", vsync_own),
    rule("latency-build", "low_latency", |s| {
        let build = s.pc.build.as_ref()?;
        if !s.on("low_latency") || build.low_latency {
            return None;
        }
        say(format!(
            "{} has no low-latency DXVK: this does nothing. DW-Proton and Proton-CachyOS have it.",
            build.name
        ))
    }),
    rule("latency-api", "low_latency", |s| {
        let api = match s.text("graphics_api") {
            "d3d12" => "DirectX 12",
            "vulkan" => "Vulkan",
            _ => return None,
        };
        if !s.on("low_latency") {
            return None;
        }
        say(format!(
            "This is for DirectX 8 to 11, and the game is set to {api}: it does nothing."
        ))
    }),
    // the card
    rule("dlss-heavy", "dlss_preset", dlss_heavy),
    rule("fsr4-build", "fsr4_upgrade", |s| {
        let build = s.pc.build.as_ref()?;
        if !s.on("fsr4_upgrade") || build.fsr4 {
            return None;
        }
        say(format!(
            "{} doesn't bring FSR 4: this does nothing. GE-Proton and DW-Proton do.",
            build.name
        ))
    }),
    rule("fsr4-game", "fsr4_upgrade", |s| {
        if !s.on("fsr4_upgrade") {
            return None;
        }
        say("Turn FSR 3.1 on in the game's own options too: FSR 4 takes its place there.")
    }),
    rule("api-native", "graphics_api", |s| {
        if !s.game.native || !s.directx() {
            return None;
        }
        say("DirectX is the Windows version's, and the Linux one starts: this does nothing.")
    }),
    // Gamescope
    rule("gamescope-idle", "gamescope", gamescope_idle),
    rule("scale-own", "render_scale", scale_own),
    rule("sync-inside", "adaptive_sync", sync_inside),
    rule("hdr", "gamescope_args", hdr),
    rule("mouse-gamescope", "mouse", |s| {
        if s.text("mouse") != "gamescope" || s.on("gamescope") {
            return None;
        }
        say("Gamescope is off: nothing slows the mouse.")
            .map(|a| a.offer("Turn Gamescope on", &[("gamescope", true.into())]))
    }),
    rule("gamemode-twice", "run_before", gamemode_twice),
];

/// VSync is forced underneath the game.
fn forced(s: &Seen) -> bool {
    matches!(s.text("vsync"), "on" | "off" | "fast")
}

/// A program that stands in front of the game's command.
fn not_here(s: &Seen, key: &str, program: &str, name: &str) -> Option<Say> {
    if !s.on(key) || !s.missing(program) {
        return None;
    }
    say(format!("{name} isn't installed: the game won't start."))
        .map(|a| a.offer("Turn off", &[(key, false.into())]))
}

/// The first program of "Commands in front".
pub fn first_program(run_before: &str) -> Option<String> {
    let words = plan::words(run_before).ok()?;
    words.into_iter().find(|w| !plan::is_assignment(w))
}

fn run_before_missing(s: &Seen) -> Option<Say> {
    let program = first_program(s.text("run_before"))?;
    if !s.missing(&program) {
        return None;
    }
    say(format!("{program} isn't on this PC: the game won't start."))
}

fn gamemode_twice(s: &Seen) -> Option<Say> {
    let is = |w: &String| w == "gamemoderun" || w.ends_with("/gamemoderun");
    let mut words = plan::words(s.text("run_before")).ok()?;
    if !s.pc.gamemode || !words.iter().any(is) {
        return None;
    }
    words.retain(|w| !is(w));
    say("Ludrift turns GameMode on by itself: gamemoderun isn't needed.").map(|a| {
        a.offer(
            "Remove it",
            &[("run_before", Value::str(shell_words::join(words)))],
        )
    })
}

fn screen_slow(s: &Seen) -> Option<Say> {
    let (screen, name) = s.screen()?;
    let best = *screen.rates.first()?;
    // 59.94 beside 60 isn't another rate
    if screen.refresh == 0 || best < screen.refresh + 5 {
        return None;
    }
    say(format!(
        "{name} runs at {} Hz and can do {best} Hz. The desktop's display settings change it.",
        screen.refresh
    ))
}

fn vrr_off(s: &Seen) -> Option<Say> {
    let (screen, name) = s.screen()?;
    if screen.vrr != Some(true) || screen.vrr_on != Some(false) {
        return None;
    }
    say(format!(
        "{name} has variable refresh (G-Sync, FreeSync) and the desktop has it off. \
         Its display settings turn it on: no tearing, and little delay."
    ))
}

fn cap_mangohud(s: &Seen) -> Option<Say> {
    let hud = s.pc.mangohud_cap.filter(|c| *c > 0)?;
    let cap = s.num("frame_cap");
    if !s.on("mangohud") || (cap > 0 && cap <= hud) {
        return None;
    }
    say(format!(
        "MangoHud's own settings file caps the game at {hud} FPS."
    ))
}

fn cap_vrr(s: &Seen) -> Option<Say> {
    let within = s.within()?;
    let (screen, name) = s.screen()?;
    let there = |cap: i64| (1..=within).contains(&cap);
    if there(s.num("frame_cap"))
        || (s.on("gamescope") && there(s.num("refresh_rate")))
        || s.beyond_cap()
        || s.followed("frame_cap")
    {
        return None;
    }
    let game = if s.reached() {
        "the game"
    } else {
        "DirectX games"
    };
    let text = format!(
        "{name} has variable refresh up to {} FPS. A cap of {within} keeps {game} under that",
        screen.refresh
    );
    let held = if within > 60 && s.maybe_held() {
        " The cap also lifts DXVK's limit of 60 for games that go wrong above it."
    } else {
        ""
    };
    let cap = ("frame_cap", Value::Int(within));
    // VSync only steps in where a frame still comes too early: with a cap it adds no wait
    if s.text("vsync") == "game" {
        return say(format!("{text}, and VSync On stops the odd tear.{held}")).map(|a| {
            a.offer(
                format!("Cap at {within}, VSync on"),
                &[cap, ("vsync", "on".into())],
            )
        });
    }
    say(format!("{text}.{held}")).map(|a| a.offer(format!("Cap at {within}"), &[cap]))
}

fn cap_over(s: &Seen) -> Option<Say> {
    let shown = s.shown()?;
    if s.num("frame_cap") <= shown || s.text("vsync") != "on" {
        return None;
    }
    say(format!(
        "With VSync on, no more than {shown} frames a second show: this cap does nothing."
    ))
    .map(|a| a.offer("Remove the cap", &[("frame_cap", Value::Int(0))]))
}

fn vsync_vrr(s: &Seen) -> Option<Say> {
    let within = s.within()?;
    if !matches!(s.text("vsync"), "off" | "fast")
        || !(1..=within).contains(&s.num("frame_cap"))
        || s.beyond_cap()
    {
        return None;
    }
    let with = if s.reached() {
        "With"
    } else {
        "In a DirectX game with"
    };
    say(format!(
        "{with} variable refresh and your cap, On stops tearing and adds next to no delay."
    ))
    .map(|a| a.offer("Turn VSync on", &[("vsync", "on".into())]))
}

/// The interval forced here replaces the one the game asks DXVK or MangoHud for, so there is no second
/// wait for the screen. But a game's own option does more than ask: some then buffer another frame,
/// or limit their frame rate, which is why Blur Busters' G-SYNC 101 also wants it off.
fn vsync_own(s: &Seen) -> Option<Say> {
    if !forced(s) {
        return None;
    }
    // DXVK's reaches DirectX games, MangoHud's every one
    let every = s.on("mangohud");
    let game = if every || s.directx() {
        "the game's"
    } else {
        "a DirectX game's"
    };
    say(format!(
        "Keep VSync off in {game} own options: this one replaces it, and the game's can add delay."
    ))
}

/// The newest DLSS models work in a number format (FP8) that RTX 20 and 30 cards don't have.
fn dlss_heavy(s: &Seen) -> Option<Say> {
    let preset = s.text("dlss_preset");
    if !matches!(preset, "M" | "L") {
        return None;
    }
    let picked = s.text("gpu");
    let mut cards =
        s.pc.cards
            .iter()
            .filter(|c| c.starts_with("10de:") && (picked.is_empty() || *c == picked))
            .peekable();
    if cards.peek().is_none() || !cards.all(|c| rtx_20_or_30(c)) {
        return None;
    }
    say(format!(
        "{preset} was made for RTX 40 and 50 cards. Yours runs it much slower than K."
    ))
    .map(|a| a.offer("Use K", &[("dlss_preset", "K".into())]))
}

/// By its PCI id: NVIDIA's Turing and Ampere cards, without the GTX 16 ones.
fn rtx_20_or_30(card: &str) -> bool {
    let id = card.split(':').nth(1);
    let id = id.and_then(|id| u32::from_str_radix(id, 16).ok());
    id.is_some_and(|id| {
        (0x1e00..0x2600).contains(&id)
            && !(0x1f80..0x2000).contains(&id)
            && !(0x2180..0x2200).contains(&id)
    })
}

/// Gamescope with nothing set in it.
fn gamescope_idle(s: &Seen) -> Option<Say> {
    let untouched = |key: &str| {
        s.item(key)
            .is_none_or(|i| i.value.same(&i.def.default) || !i.applies)
    };
    let all = [
        "gamescope_output",
        "render_scale",
        "gamescope_render",
        "refresh_rate",
        "adaptive_sync",
        "fullscreen",
        "clipboard",
        "gamescope_args",
    ];
    if !s.on("gamescope")
        || !all.into_iter().all(untouched)
        || s.text("mouse") == "gamescope"
        || s.followed("gamescope")
    {
        return None;
    }
    say("Gamescope makes a game faster only when it draws less than the screen shows.")
        .map(|a| a.offer("Draw at 75%", &[("render_scale", Value::Int(75))]))
}

fn scale_own(s: &Seen) -> Option<Say> {
    let scale = s.num("render_scale");
    if !s.on("gamescope")
        || !(1..100).contains(&scale)
        || !s.game.folder
        || s.followed("render_scale")
    {
        return None;
    }
    let own = if s.on("dlss") && s.on("gpu_nvidia") {
        "DLSS"
    } else if s.on("fsr") {
        "FSR"
    } else if s.on("xess") {
        "XeSS"
    } else {
        return None;
    };
    say(format!(
        "The game comes with {own}. Turned on in the game, with 100% here, it gives as many frames and a better picture."
    ))
    .map(|a| a.offer("Back to 100%", &[("render_scale", Value::Int(100))]))
}

fn sync_inside(s: &Seen) -> Option<Say> {
    let (screen, name) = s.screen()?;
    if !s.on("gamescope") {
        return None;
    }
    match (s.on("adaptive_sync"), screen.vrr, screen.vrr_on) {
        (true, Some(false), _) => say(format!(
            "{name} has no variable refresh: this does nothing."
        ))
        .map(|a| a.offer("Turn off", &[("adaptive_sync", false.into())])),
        (true, _, Some(false)) => say(
            "The desktop has variable refresh off, and Gamescope follows it. \
             The desktop's display settings turn it on.",
        ),
        (false, _, Some(true)) => say(format!(
            "{name} uses variable refresh. In Gamescope the game only gets it with this on."
        ))
        .map(|a| a.offer("Turn on", &[("adaptive_sync", true.into())])),
        _ => None,
    }
}

fn hdr(s: &Seen) -> Option<Say> {
    let (screen, name) = s.screen()?;
    let args = s.text("gamescope_args").trim();
    if !s.on("gamescope") || screen.hdr_on != Some(true) || args.contains("--hdr") {
        return None;
    }
    say(format!(
        "{name} shows HDR now. A game's HDR only comes through Gamescope with --hdr-enabled."
    ))
    .map(|a| {
        let all = format!("{args} --hdr-enabled");
        a.offer("Add it", &[("gamescope_args", Value::str(all.trim()))])
    })
}

/// Whether there is advice by this name.
pub fn known(id: &str) -> bool {
    RULES.iter().any(|r| r.id == id)
}

/// Puts the advice that holds on a page.
pub fn fill(page: &mut Page, pc: &Around) {
    let found: Vec<(Option<Advice>, Option<&'static str>)> = {
        let seen = Seen {
            game: &page.about,
            pc,
            settings: &page.settings,
        };
        let of = |i: &Item| {
            // the profile's own suggestion is a line already
            if !i.applies || i.suggestion.is_some() {
                return (None, None);
            }
            let mut waved = None;
            for r in RULES.iter().filter(|r| r.key == i.def.key) {
                let Some(Say(text, change)) = (r.says)(&seen) else {
                    continue;
                };
                // known already, and hidden everywhere: the next one may be news
                if page.about.waved_everywhere.contains(r.id) {
                    waved = waved.or(Some(r.id));
                    continue;
                }
                // waved away here: nothing takes its place
                if page.about.waved.contains(r.id) {
                    return (None, Some(r.id));
                }
                let id = r.id;
                return (Some(Advice { id, text, change }), waved);
            }
            (None, waved)
        };
        page.settings.iter().map(of).collect()
    };
    for (item, (advice, waved)) in page.settings.iter_mut().zip(found) {
        item.advice = advice;
        item.advice_hidden = waved;
    }
}

/// Fits the choices that depend on the screen to the one the game is on, and tells what each render
/// scale comes to. Without a screen to ask, they stay as the schema has them.
pub fn fit(page: &mut Page, screens: &[Screen]) {
    let Some(screen) = screen::main(screens).filter(|s| s.refresh > 0) else {
        return;
    };
    let hz = i64::from(screen.refresh);
    let output = match page.about.values.get("gamescope_output") {
        Some(Value::Str(own)) if !own.is_empty() && own != "native" => plan::parse_size(own),
        _ => Some((screen.width, screen.height)),
    };
    for item in &mut page.settings {
        let choices = &mut item.def.choices;
        match item.def.key.as_str() {
            "frame_cap" => {
                // a cap the screen can't show is of no use to most games: it can still be typed
                choices.retain(|c| c.value.as_i64().is_none_or(|n| n < hz));
                if screen.vrr == Some(true) {
                    let within = cap_within(screen.refresh);
                    put(choices, within, "FPS", "Keeps to variable refresh");
                }
                put(choices, hz, "FPS", "Your screen's rate");
            }
            "refresh_rate" => {
                choices[0].about = Some(format!("{hz} Hz now"));
                if !screen.rates.is_empty() {
                    choices.truncate(1);
                    choices.extend(
                        screen
                            .rates
                            .iter()
                            .map(|r| Choice::new(i64::from(*r), format!("{r} Hz"))),
                    );
                }
            }
            "render_scale" => {
                let Some((w, h)) = output else { continue };
                for c in choices {
                    if let Some(scale) = c.value.as_f64() {
                        let (w, h) = plan::render_size(w, h, scale);
                        c.about = Some(format!("{w} × {h}"));
                    }
                }
            }
            _ => {}
        }
    }
}

/// A number among a setting's choices, in its place; one that is there gets the words.
fn put(choices: &mut Vec<Choice>, n: i64, unit: &str, about: &str) {
    let of = |c: &Choice| c.value.as_i64().unwrap_or(0);
    match choices.iter_mut().find(|c| of(c) == n) {
        Some(there) => there.about = Some(about.into()),
        None => {
            let at = choices.iter().position(|c| of(c) > n);
            let new = Choice::new(n, format!("{n} {unit}")).about(about);
            choices.insert(at.unwrap_or(choices.len()), new);
        }
    }
}

/// The frame cap in MangoHud's settings file: the first of its `fps_limit`s, which it starts with.
pub fn mangohud_cap(conf: &str) -> Option<i64> {
    let limits = conf
        .lines()
        .filter_map(|l| l.split('#').next()?.trim().strip_prefix("fps_limit"))
        .filter_map(|l| l.trim_start().strip_prefix('='))
        .next_back()?;
    let first = limits.split([',', '+']).next()?.trim();
    first.parse::<f64>().ok().map(|n| n as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{Which, view};
    use crate::{GameConfig, Paths};

    /// A game's page as advice sees it: these settings, on a PC like `pc`. `file`: more of the game's
    /// settings file.
    fn page_with(values: &str, file: &str, pc: &Around, facts: &[(&str, Value)]) -> Page {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().join("home"),
        };
        std::fs::create_dir_all(paths.games()).unwrap();
        let text =
            format!("[game]\nname = \"G\"\nengine = \"unity\"\n[settings]\n{values}\n{file}");
        std::fs::write(GameConfig::path_for(&paths, "g"), text).unwrap();
        let which = Which {
            game: Some("g".into()),
            ..Default::default()
        };
        let mut page = view(&paths, &which).unwrap();
        // the cards and the folder of whoever runs the tests don't count
        page.about
            .values
            .extend(facts.iter().map(|(k, v)| (k.to_string(), v.clone())));
        for i in &mut page.settings {
            i.applies = i.def.when.as_deref().is_none_or(|w| {
                crate::when::When::parse(w)
                    .unwrap()
                    .holds(&page.about.values)
            });
        }
        fit(&mut page, &pc.screens);
        fill(&mut page, pc);
        page
    }

    fn on(page: &Page, key: &str) -> Option<Advice> {
        let item = page.settings.iter().find(|i| i.def.key == key).unwrap();
        item.advice.clone()
    }

    /// The id of what is said under a setting, and what its button changes.
    fn said(values: &str, pc: &Around, key: &str) -> Option<(&'static str, String)> {
        let a = on(&page_with(values, "", pc, &[]), key)?;
        let change = a.change.map(|c| {
            let values = c.values.iter().map(|(k, v)| format!("{k}={v}"));
            values.collect::<Vec<_>>().join(" ")
        });
        Some((a.id, change.unwrap_or_default()))
    }

    fn screen(fake: &str) -> Around {
        Around {
            screens: screen::parse_fake(fake),
            ..Default::default()
        }
    }

    fn is(id: &'static str, change: &str) -> Option<(&'static str, String)> {
        Some((id, change.to_string()))
    }

    #[test]
    fn a_cap_keeps_the_game_within_variable_refresh() {
        for (hz, cap) in [
            (60, 57),
            (75, 72),
            (120, 116),
            (144, 138),
            (165, 157),
            (240, 225),
        ] {
            assert_eq!(cap_within(hz), cap);
        }
        let vrr = screen("3440x1440@165+vrr");
        let both = is("cap-vrr", "frame_cap=157 vsync=on");
        assert_eq!(said("", &vrr, "frame_cap"), both);
        assert_eq!(said("frame_cap = 160", &vrr, "frame_cap"), both);
        // with a VSync of your own, only the cap; then On is offered where it's better
        let cap = is("cap-vrr", "frame_cap=157");
        assert_eq!(said("vsync = \"off\"", &vrr, "frame_cap"), cap);
        let capped = "frame_cap = 140\nvsync = \"off\"";
        assert_eq!(said(capped, &vrr, "vsync"), is("vsync-vrr", "vsync=on"));
        // done: what is left to say is the game's own VSync, and what a cap takes the place of
        let done = "frame_cap = 157\nvsync = \"on\"";
        assert_eq!(said(done, &vrr, "frame_cap"), is("cap-held", ""));
        assert_eq!(said(done, &vrr, "vsync"), is("vsync-own", ""));
        // in Gamescope it must be on there; and its own rate can do the same
        let inside = "gamescope = true";
        assert_eq!(said(inside, &vrr, "frame_cap"), None);
        assert_eq!(
            said(inside, &vrr, "adaptive_sync"),
            is("sync-inside", "adaptive_sync=on")
        );
        let inside = "gamescope = true\nadaptive_sync = true";
        assert_eq!(said(inside, &vrr, "frame_cap"), both);
        let held = "gamescope = true\nadaptive_sync = true\nrefresh_rate = 60";
        assert_eq!(said(held, &vrr, "frame_cap"), None);
    }

    /// DXVK's own limit for games that go wrong above 60 is gone with any cap.
    #[test]
    fn a_cap_above_60_says_what_it_replaces() {
        let plain = Around::default();
        let of = |values: &str, facts: &[(&str, Value)], folder: bool| {
            let mut page = page_with(values, "", &plain, facts);
            page.about.folder = folder;
            fill(&mut page, &plain);
            on(&page, "frame_cap").map(|a| a.id)
        };
        assert_eq!(of("frame_cap = 61", &[], false), Some("cap-held"));
        assert_eq!(of("frame_cap = 60", &[], false), None);
        // DirectX 12 isn't theirs, and none has an upscaler as new as these
        let dx12 = "frame_cap = 90\ngraphics_api = \"d3d12\"";
        assert_eq!(of(dx12, &[], false), None);
        let without = [
            ("dlss", false.into()),
            ("fsr", false.into()),
            ("xess", false.into()),
        ];
        assert_eq!(of("frame_cap = 90", &without, true), Some("cap-held"));
        let fsr = [&without[..], &[("fsr", true.into())]].concat();
        assert_eq!(of("frame_cap = 90", &fsr, true), None);

        // and so does the advice to set one
        let text = |fake: &str, values: &str| {
            let page = page_with(values, "", &screen(fake), &[]);
            on(&page, "frame_cap").unwrap().text
        };
        let held = "The cap also lifts DXVK's limit of 60 for games that go wrong above it.";
        assert!(text("3440x1440@165+vrr", "").ends_with(held));
        assert!(text("3440x1440@165+vrr", "vsync = \"off\"").ends_with(held));
        assert!(!text("1920x1080@60+vrr", "").contains("DXVK"), "57");
        let dx12 = "graphics_api = \"d3d12\"";
        assert!(!text("3440x1440@165+vrr", dx12).contains("DXVK"));
    }

    /// The cap is DXVK's and vkd3d-proton's, the forced VSync too without MangoHud.
    #[test]
    fn what_only_reaches_directx_games_says_so() {
        let vrr = screen("3440x1440@165+vrr");
        let text =
            |values: &str, key: &str| on(&page_with(values, "", &vrr, &[]), key).unwrap().text;
        let dx11 = "graphics_api = \"d3d11\"";
        assert!(text("", "frame_cap").contains("keeps DirectX games under that"));
        assert!(text(dx11, "frame_cap").contains("keeps the game under that"));
        let capped = "frame_cap = 157\nvsync = \"off\"\n";
        assert!(text(capped, "vsync").starts_with("In a DirectX game with variable"));
        assert!(text(&format!("{capped}{dx11}"), "vsync").starts_with("With variable"));
        let on_ = "vsync = \"on\"\n";
        assert!(text(on_, "vsync").contains("in a DirectX game's own options"));
        let hud = format!("{on_}mangohud = true");
        assert!(text(&hud, "vsync").contains("in the game's own options"));

        // a Linux game
        let native = |values: &str, key: &str| {
            let mut page = page_with(values, "", &vrr, &[]);
            page.about.native = true;
            fill(&mut page, &vrr);
            on(&page, key).map(|a| a.id)
        };
        assert_eq!(native("", "frame_cap"), None);
        // what is set and does nothing says so, and nothing else is said of it
        assert_eq!(native(capped, "frame_cap"), Some("cap-vulkan"));
        assert_eq!(native("frame_cap = 157", "vsync"), None);
        assert_eq!(native(on_, "vsync"), Some("vsync-vulkan"));
        assert_eq!(native(&hud, "vsync"), Some("vsync-own"));
    }

    #[test]
    fn of_several_screens_it_says_which() {
        let text =
            |fake: &str| on(&page_with("", "", &screen(fake), &[]), "frame_cap").map(|a| a.text);
        let starts = |fake: &str, with: &str| text(fake).is_some_and(|t| t.starts_with(with));
        let (tv, desk) = ("3840x2160@60+no-vrr", "2560x1440@144+vrr");
        assert!(starts(desk, "Your screen has variable refresh"));
        assert!(starts(
            &format!("{tv},{desk}+primary"),
            "Your primary screen has variable refresh up to 144 FPS. A cap of 138"
        ));
        // nobody tells which is: the largest, which has none here
        assert_eq!(text(&format!("{tv},{desk}")), None);
        assert_eq!(text(&format!("{tv}+primary,{desk}")), None);
        // its rates and sizes are the choices
        let page = page_with("", "", &screen(&format!("{tv},{desk}+primary")), &[]);
        let choices = |key: &str| {
            let item = page.settings.iter().find(|i| i.def.key == key).unwrap();
            item.def.choices.clone()
        };
        assert!(
            choices("frame_cap")
                .iter()
                .any(|c| c.value.as_i64() == Some(138))
        );
        let half = choices("render_scale");
        let half = half.iter().find(|c| c.value.as_i64() == Some(50)).unwrap();
        assert_eq!(half.about.as_deref(), Some("1280 × 720"));
    }

    #[test]
    fn nothing_is_said_of_a_screen_nobody_tells_about() {
        for unknown in [Around::default(), screen("2560x1440@144")] {
            for key in ["frame_cap", "vsync"] {
                assert_eq!(said("", &unknown, key), None);
            }
            let inside = "gamescope = true\nadaptive_sync = true\nrender_scale = 75";
            assert_eq!(said(inside, &unknown, "adaptive_sync"), None);
            assert_eq!(said(inside, &unknown, "gamescope_args"), None);
        }
    }

    #[test]
    fn a_screen_that_could_do_more_is_told() {
        let slow = screen("2560x1440@60/165+vrr-off");
        assert_eq!(said("", &slow, "frame_cap"), is("screen-slow", ""));
        let text = on(&page_with("", "", &slow, &[]), "frame_cap")
            .unwrap()
            .text;
        assert!(text.starts_with("Your screen runs at 60 Hz and can do 165 Hz."));
        let off = screen("2560x1440@165/165+vrr-off,1920x1080@60");
        assert_eq!(said("", &off, "frame_cap"), is("vrr-off", ""));
        let text = on(&page_with("", "", &off, &[]), "frame_cap").unwrap().text;
        assert!(text.starts_with("Your largest screen has"), "{text}");
        assert_eq!(
            said("", &screen("1920x1080@60/60+no-vrr"), "frame_cap"),
            None
        );
    }

    #[test]
    fn a_cap_that_does_nothing_says_why() {
        let pc = screen("1920x1080@60+no-vrr");
        let over = "frame_cap = 90\nvsync = \"on\"";
        assert_eq!(said(over, &pc, "frame_cap"), is("cap-over", "frame_cap=0"));
        // Gamescope's rate is the limit then
        let inside = "gamescope = true\nrefresh_rate = 120\nframe_cap = 90\nvsync = \"on\"";
        assert_eq!(said(inside, &pc, "frame_cap"), is("cap-held", ""));
        let vulkan = "frame_cap = 60\ngraphics_api = \"vulkan\"";
        assert_eq!(said(vulkan, &pc, "frame_cap"), is("cap-vulkan", ""));
        let hud = Around {
            mangohud_cap: Some(60),
            ..Default::default()
        };
        assert_eq!(
            said("mangohud = true", &hud, "frame_cap"),
            is("cap-mangohud", "")
        );
        assert_eq!(
            said("mangohud = true\nframe_cap = 30", &hud, "frame_cap"),
            None
        );
        assert_eq!(said("", &hud, "frame_cap"), None);
    }

    #[test]
    fn forced_vsync_wants_the_games_own_off() {
        let pc = Around::default();
        assert_eq!(said("", &pc, "vsync"), None);
        for way in ["on", "off", "fast"] {
            let v = format!("vsync = \"{way}\"");
            assert_eq!(said(&v, &pc, "vsync"), is("vsync-own", ""));
        }
        let vulkan = "vsync = \"on\"\ngraphics_api = \"vulkan\"";
        assert_eq!(
            said(vulkan, &pc, "vsync"),
            is("vsync-vulkan", "mangohud=on")
        );
        let hud = format!("{vulkan}\nmangohud = true");
        assert_eq!(said(&hud, &pc, "vsync"), is("vsync-own", ""));
    }

    #[test]
    fn what_a_build_lacks_is_told() {
        let with = |low_latency, fsr4| Around {
            build: Some(Build {
                name: "GE-Proton11-19".into(),
                low_latency,
                fsr4,
            }),
            ..Default::default()
        };
        let low = "low_latency = true";
        assert_eq!(
            said(low, &with(false, true), "low_latency"),
            is("latency-build", "")
        );
        assert_eq!(said(low, &with(true, true), "low_latency"), None);
        assert_eq!(said("", &with(false, true), "low_latency"), None);
        assert_eq!(
            said(low, &Around::default(), "low_latency"),
            None,
            "not known"
        );
        let dx12 = "low_latency = true\ngraphics_api = \"d3d12\"";
        assert_eq!(
            said(dx12, &with(true, true), "low_latency"),
            is("latency-api", "")
        );

        let amd = [("fsr", true.into()), ("gpu_amd", true.into())];
        let fsr = |pc: &Around| {
            let page = page_with("fsr4_upgrade = true", "", pc, &amd);
            on(&page, "fsr4_upgrade").map(|a| a.id)
        };
        assert_eq!(fsr(&with(false, false)), Some("fsr4-build"));
        assert_eq!(fsr(&with(false, true)), Some("fsr4-game"));
    }

    #[test]
    fn a_builds_script_says_what_it_brings() {
        let d = tempfile::tempdir().unwrap();
        assert!(Build::read("Wine", d.path()).is_none(), "no Proton");
        std::fs::write(
            d.path().join("proton"),
            "#!/usr/bin/env python3\ncheck_environment(\"PROTON_DXVK_LOWLATENCY\", \"dxvkll\")\n",
        )
        .unwrap();
        let b = Build::read("DW-Proton", d.path()).unwrap();
        assert!(b.low_latency && !b.fsr4);
    }

    #[test]
    fn heavy_dlss_models_are_for_newer_cards() {
        assert!(rtx_20_or_30("10de:2504"), "RTX 3060");
        assert!(rtx_20_or_30("10de:1f08"), "RTX 2060");
        assert!(!rtx_20_or_30("10de:2684"), "RTX 4090");
        assert!(!rtx_20_or_30("10de:2182"), "GTX 1660 Ti");
        let nvidia = [("dlss", true.into()), ("gpu_nvidia", true.into())];
        let with = |preset: &str, cards: &[&str]| {
            let pc = Around {
                cards: cards.iter().map(|c| c.to_string()).collect(),
                ..Default::default()
            };
            let page = page_with(&format!("dlss_preset = \"{preset}\""), "", &pc, &nvidia);
            on(&page, "dlss_preset").map(|a| a.id)
        };
        assert_eq!(with("M", &["10de:2504", "8086:4680"]), Some("dlss-heavy"));
        assert_eq!(with("K", &["10de:2504"]), None);
        assert_eq!(with("M", &["10de:2684"]), None);
        // which of the two it runs on isn't known
        assert_eq!(with("M", &["10de:2504", "10de:2684"]), None);
    }

    #[test]
    fn gamescope_is_told_what_its_for() {
        let pc = screen("3440x1440@165+no-vrr+hdr");
        let idle = "gamescope = true";
        assert_eq!(
            said(idle, &pc, "gamescope"),
            is("gamescope-idle", "render_scale=75")
        );
        assert_eq!(
            said("gamescope = true\nrender_scale = 85", &pc, "gamescope"),
            None
        );
        assert_eq!(
            said("gamescope = true\nmouse = \"gamescope\"", &pc, "gamescope"),
            None
        );
        assert_eq!(said("", &pc, "gamescope"), None);
        let sync = "gamescope = true\nadaptive_sync = true";
        assert_eq!(
            said(sync, &pc, "adaptive_sync"),
            is("sync-inside", "adaptive_sync=off")
        );
        assert_eq!(
            said(
                "gamescope = true\ngamescope_args = \"--rt\"",
                &pc,
                "gamescope_args"
            ),
            is("hdr", "gamescope_args=--rt --hdr-enabled")
        );
        assert_eq!(
            said("mouse = \"gamescope\"", &pc, "mouse"),
            is("mouse-gamescope", "gamescope=on")
        );
    }

    #[test]
    fn a_games_own_upscaler_is_better() {
        let scaled = "gamescope = true\nrender_scale = 67";
        let with = |facts: &[(&str, Value)], folder| {
            let mut page = page_with(scaled, "", &Around::default(), facts);
            page.about.folder = folder;
            fill(&mut page, &Around::default());
            on(&page, "render_scale").map(|a| a.text)
        };
        let none = [
            ("dlss", false.into()),
            ("fsr", false.into()),
            ("xess", false.into()),
        ];
        assert_eq!(with(&none, true), None);
        let dlss = |nvidia: bool| {
            let mut f = none.to_vec();
            f[0].1 = true.into();
            f.push(("gpu_nvidia", nvidia.into()));
            f
        };
        assert!(with(&dlss(true), true).unwrap().contains("comes with DLSS"));
        assert_eq!(with(&dlss(false), true), None);
        // the facts say yes when the folder isn't known
        assert_eq!(with(&dlss(true), false), None);
    }

    #[test]
    fn what_isnt_installed_is_told_before_the_game_fails() {
        let programs = ["gamescope", "mangohud", "obs-gamecapture", "taskset"];
        let bare = Around {
            missing: programs.iter().map(|p| p.to_string()).collect(),
            mouse: Reach::No,
            ..Default::default()
        };
        assert_eq!(said("", &bare, "mangohud"), None);
        assert_eq!(
            said("mangohud = true", &bare, "mangohud"),
            is("mangohud-missing", "mangohud=off")
        );
        assert_eq!(
            said("obs_capture = true", &bare, "obs_capture").unwrap().0,
            "obs-missing"
        );
        assert_eq!(
            said("gamescope = true", &bare, "gamescope").unwrap().0,
            "gamescope-missing"
        );
        assert_eq!(
            said("mouse = \"dpi\"", &bare, "mouse").unwrap().0,
            "mouse-missing"
        );
        let front = "run_before = \"A=1 taskset -c 0-7\"";
        assert_eq!(
            said(front, &bare, "run_before"),
            is("run-before-missing", "")
        );
        assert_eq!(said(front, &Around::default(), "run_before"), None);
    }

    #[test]
    fn gamemode_is_told_once() {
        let pc = Around {
            gamemode: true,
            ..Default::default()
        };
        let front = "run_before = \"gamemoderun taskset -c 0-7\"";
        assert_eq!(
            said(front, &pc, "run_before"),
            is("gamemode-twice", "run_before=taskset -c 0-7")
        );
        assert_eq!(said(front, &Around::default(), "run_before"), None);
    }

    #[test]
    fn waved_away_it_stays_away() {
        let vrr = screen("3440x1440@60/165+vrr");
        let of = |file: &str| {
            let page = page_with("", file, &vrr, &[]);
            let i = page.settings.iter().find(|i| i.def.key == "frame_cap");
            let i = i.unwrap();
            (i.advice.as_ref().map(|a| a.id), i.advice_hidden)
        };
        assert_eq!(of(""), (Some("screen-slow"), None));
        // for this game: nothing else in its place, and it can come back
        assert_eq!(
            of("[advice]\nscreen-slow = false"),
            (None, Some("screen-slow"))
        );
        assert_eq!(
            of("[advice]\nscreen-slow = true"),
            (Some("screen-slow"), None)
        );
        // for every game: what else there is to say is said
        let mut page = page_with("", "", &vrr, &[]);
        page.about.waved_everywhere.insert("screen-slow".into());
        fill(&mut page, &vrr);
        assert_eq!(on(&page, "frame_cap").unwrap().id, "cap-vrr");
    }

    #[test]
    fn choices_fit_the_screen() {
        let page = page_with("", "", &screen("3440x1440@144/165+vrr"), &[]);
        let of = |key: &str| {
            let i = page.settings.iter().find(|i| i.def.key == key).unwrap();
            let c = i.def.choices.iter();
            c.map(|c| (c.label.clone(), c.about.clone().unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        let labels = |key| of(key).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(
            labels("frame_cap"),
            ["Off", "30 FPS", "60 FPS", "120 FPS", "138 FPS", "144 FPS"]
        );
        assert_eq!(of("frame_cap")[4].1, "Keeps to variable refresh");
        assert_eq!(labels("refresh_rate"), ["The screen’s", "165 Hz", "144 Hz"]);
        assert_eq!(of("render_scale")[2].1, "2580 × 1080");
        // a slow screen without it: no caps it can't show
        let page = page_with("", "", &screen("1920x1080@60"), &[]);
        let cap = page.settings.iter().find(|i| i.def.key == "frame_cap");
        assert_eq!(cap.unwrap().def.choices.len(), 3);
    }

    #[test]
    fn mangohuds_file_is_read_for_its_cap() {
        assert_eq!(
            mangohud_cap("fps\n# fps_limit=30\nfps_limit = 60,0 # two\n"),
            Some(60)
        );
        assert_eq!(mangohud_cap("fps_limit=0+144"), Some(0));
        assert_eq!(mangohud_cap("fps_limit_method=late\ngpu_stats"), None);
    }

    #[test]
    fn rules_are_about_settings_there_are() {
        let all = crate::schema::builtin();
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        for r in RULES {
            assert!(all.iter().any(|d| d.key == r.key), "{}: {}", r.id, r.key);
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), RULES.len(), "two rules share a name");
    }
}
