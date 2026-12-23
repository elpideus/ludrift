//! Every setting Ludrift knows: its name, how it is shown and edited, its default and when it applies.
//! The window builds its pages from this; profiles add choices and game-specific settings to it.

use crate::profile::Profile;
use crate::runner::Runner;
use crate::value::Value;
use crate::when::When;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Toggle,
    Choice,
    Number,
    Text,
    Resolution,
}

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

/// What a game-specific setting from a profile does while it is on.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Effect {
    pub env: BTreeMap<String, String>,
    pub args: Vec<String>,
    pub fix: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SettingDef {
    pub key: String,
    pub label: String,
    pub help: String,
    pub group: String,
    /// the heading it's under in its group (settings of one section follow each other)
    pub section: String,
    /// it only does something on this maker's cards: nvidia or amd
    pub maker: Option<&'static str>,
    pub kind: Kind,
    pub default: Value,
    pub choices: Vec<Choice>,
    /// a choice that also takes values not in the list
    pub editable: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub placeholder: Option<String>,
    /// shown in a monospaced font (commands, variables)
    pub mono: bool,
    pub when: Option<String>,
    /// why the setting doesn't apply, when `when` doesn't hold
    pub off: Option<String>,
    /// profiles may suggest a value for it (never for settings that run commands)
    pub suggestable: bool,
    /// a community preset may set it though profiles don't suggest it: a game's whole setup
    /// (its Proton build, variables, arguments), checked by `profile::preset_value`
    pub in_presets: bool,
    /// hidden by the game's profile, or replaced by another setting (shown only while it has a value
    /// other than the default)
    pub hidden: bool,
    /// added by the game's profile
    pub from_profile: bool,
    #[serde(skip)]
    pub effect: Effect,
}

#[derive(Clone, Debug, Serialize)]
pub struct Group {
    pub id: &'static str,
    pub title: &'static str,
}

/// The groups, in order. Few and full: a group is a tab of the window, and a setting is looked for by
/// what it's about.
pub const GROUPS: &[Group] = &[
    Group {
        id: "compat",
        title: "Compatibility",
    },
    Group {
        id: "graphics",
        title: "Graphics",
    },
    Group {
        id: "display",
        title: "Display and input",
    },
];

/// The section of the settings a runner needs, and of those a profile adds.
const HOW_IT_STARTS: &str = "How it starts";
const THIS_GAME: &str = "Made for this game";

/// Where a setting is: its group, and its section there.
type Place = (&'static str, &'static str);

struct B(SettingDef);

impl B {
    fn new(key: &str, place: Place, label: &str, kind: Kind, default: impl Into<Value>) -> B {
        B(SettingDef {
            key: key.into(),
            label: label.into(),
            help: String::new(),
            group: place.0.into(),
            section: place.1.into(),
            maker: None,
            kind,
            default: default.into(),
            choices: Vec::new(),
            editable: false,
            min: None,
            max: None,
            step: None,
            unit: None,
            placeholder: None,
            mono: false,
            when: None,
            off: None,
            suggestable: true,
            in_presets: false,
            hidden: false,
            from_profile: false,
            effect: Effect::default(),
        })
    }
    fn help(mut self, h: &str) -> B {
        self.0.help = h.into();
        self
    }
    fn when(mut self, w: &str, off: &str) -> B {
        self.0.when = Some(w.into());
        self.0.off = Some(off.into());
        self
    }
    fn choices(mut self, c: &[(&str, &str)]) -> B {
        self.0.choices = c
            .iter()
            .map(|(v, l)| Choice {
                value: Value::str(*v),
                label: (*l).into(),
            })
            .collect();
        self
    }
    fn number_choices(mut self, c: &[(i64, &str)]) -> B {
        self.0.choices = c
            .iter()
            .map(|(v, l)| Choice {
                value: Value::Int(*v),
                label: (*l).into(),
            })
            .collect();
        self
    }
    fn range(mut self, min: f64, max: f64, step: f64, unit: &str) -> B {
        self.0.min = Some(min);
        self.0.max = Some(max);
        self.0.step = Some(step);
        self.0.unit = (!unit.is_empty()).then(|| unit.into());
        self
    }
    fn editable(mut self) -> B {
        self.0.editable = true;
        self
    }
    fn placeholder(mut self, p: &str) -> B {
        self.0.placeholder = Some(p.into());
        self
    }
    fn mono(mut self) -> B {
        self.0.mono = true;
        self
    }
    /// The unit of its numbers.
    fn unit(mut self, u: &str) -> B {
        self.0.unit = Some(u.into());
        self
    }
    /// Only does something on this maker's cards.
    fn only_on(mut self, maker: &'static str) -> B {
        self.0.maker = Some(maker);
        self
    }
    /// Another setting does this better: shown only where it still has a value.
    fn retired(mut self) -> B {
        self.0.hidden = true;
        self
    }
    fn local_only(mut self) -> B {
        self.0.suggestable = false;
        self
    }
    fn in_presets(mut self) -> B {
        self.0.in_presets = true;
        self
    }
}

/// Ludrift's own settings. Their defaults change nothing about how a game starts, but for the
/// descriptor heap (on, as vkd3d-proton itself has it since 3.2). Each says what it does.
pub fn builtin() -> Vec<SettingDef> {
    use Kind::*;
    let gs = "Needs Gamescope";
    const START: Place = ("compat", "Proton and launch options");
    const FRAMES: Place = ("graphics", "Frame rate");
    const DIRECTX: Place = ("graphics", "DirectX");
    const CARD: Place = ("graphics", "Graphics card");
    const SCREEN: Place = ("display", "Screen");
    const INGAME: Place = ("display", "Overlay and mouse");
    vec![
        // its choices are filled when a page is shown (the builds on this PC)
        B::new("runtime", START, "Proton / Wine", Choice, "")
            .choices(&[("", "Default")])
            .help("The build a Windows game runs with. Default: the one in Ludrift's Settings → Proton and Wine.")
            .local_only()
            .in_presets(),
        B::new("game_args", START, "Game arguments", Text, "")
            .help("Words added after the game's own command, read by the game itself. Players' reports often name some.")
            .placeholder("-skipintro")
            .mono()
            .local_only()
            .in_presets(),
        B::new("env", START, "Environment", Text, "")
            .help("Variables for the game, as VAR=value words. They win over the ones these settings set. In a report's launch options: what comes before %command%.")
            .placeholder("PROTON_ENABLE_NVAPI=1")
            .mono()
            .local_only()
            .in_presets(),
        B::new("run_before", START, "Run before", Text, "")
            .help("Commands in front of the game, such as taskset or gamemoderun. VAR=value words set variables.")
            .placeholder("taskset -c 0-7")
            .mono()
            .local_only(),
        B::new("strip_wrappers", START, "Drop the launcher’s own wrappers", Toggle, false)
            .help("Removes MangoHud and GameMode that Heroic or Lutris put in front of the game, so these settings alone decide."),
        // graphics: the frame rate
        B::new("vsync", FRAMES, "VSync", Choice, "game")
            .choices(&[("game", "Game"), ("off", "Off"), ("on", "On"), ("fast", "Fast")])
            .help("Forced underneath the game. On: no tearing, and no more frames than the screen shows. Off: the least delay, may tear. Fast: no tearing, no cap. Game: as set in the game."),
        B::new("frame_cap", FRAMES, "Frame cap", Choice, 0)
            .number_choices(&[(0, "Off"), (30, "30 FPS"), (60, "60 FPS"), (120, "120 FPS"), (141, "141 FPS"), (160, "160 FPS")])
            .unit("FPS")
            .editable()
            .help("The most frames per second a DirectX game draws. A few below the screen's rate keeps adaptive sync working."),
        B::new("low_latency", FRAMES, "Low latency", Toggle, false)
            .help("A shorter queue of frames: the game answers the mouse sooner. Needs a build with the low-latency DXVK (DW-Proton, Proton-CachyOS); others ignore it."),
        // graphics: DirectX
        B::new("graphics_api", DIRECTX, "Graphics API", Choice, "steam")
            .choices(&[("steam", "Game"), ("d3d11", "DX11"), ("d3d12", "DX12"), ("vulkan", "Vulkan")])
            .help("What the game draws with. Try another when it crashes or stutters. Game: as it starts by itself, or as picked in Steam's launch dialog.")
            .when("engine=unity|unreal", "This game picks its own"),
        B::new("descriptor_heap", DIRECTX, "Descriptor heap", Toggle, true)
            .help("DirectX 12 games reach their textures through the card's own descriptor heaps: less work for the processor, and some newer games need it. Turn it off when a DirectX 12 game shows glitches or loses the graphics card, mostly on older drivers. Needs vkd3d-proton 3.1 or newer; older builds ignore it."),
        B::new("vkd3d_config", DIRECTX, "vkd3d-proton options", Choice, "")
            .choices(&[
                ("", "None"),
                ("nodxr", "No ray tracing"),
                ("single_queue", "One queue"),
                ("no_upload_hvv", "Keep uploads out of video memory"),
            ])
            .editable()
            .mono()
            .placeholder("nodxr,single_queue")
            .help("Workarounds in vkd3d-proton, which runs DirectX 12 games on Vulkan. No ray tracing: the game sees a card without it. One queue: all work in one line, for hangs. Keep uploads out of video memory: frees some on a full card, a little slower. Custom: names from vkd3d-proton's own list, with commas between them."),
        // graphics: the card. Its choices are filled when a page is shown (the cards in this PC)
        B::new("gpu", CARD, "Graphics card", Choice, "")
            .choices(&[("", "Default")])
            .help("The card this game runs on. Default: the game and the system choose.")
            .when("gpus>1", "Needs a second graphics card")
            .local_only(),
        B::new("nvidia_only", CARD, "NVIDIA card only", Toggle, false)
            .help("DXVK and vkd3d-proton never fall back to another card. “Graphics card” does this for any card.")
            .when("gpu_nvidia, gpus>1", "Only with an NVIDIA card and another one")
            .only_on("nvidia")
            .retired(),
        B::new("dlss_preset", CARD, "DLSS preset", Choice, "game")
            .choices(&[("game", "Game"), ("K", "K"), ("J", "J"), ("E", "E")])
            .help("The model DLSS draws the picture with, while DLSS is on in the game. K and J: the newer models, sharper and steadier, a little slower. E: the one before them.")
            .when("dlss, gpu_nvidia", "Needs DLSS in the game and an NVIDIA card")
            .only_on("nvidia"),
        B::new("fsr4_upgrade", CARD, "FSR 4 in place of FSR 3.1", Toggle, false)
            .help("The game's FSR 3.1 becomes FSR 4: a better picture. FSR must be on in the game. Needs a card that runs FSR 4, and a build that brings it (GE-Proton, DW-Proton, Proton-CachyOS, Proton-EM).")
            .when("fsr, gpu_amd", "Needs FSR in the game and an AMD card")
            .only_on("amd"),
        B::new("gpu_check", CARD, "Check the card first", Toggle, false)
            .help("A quick Vulkan test before the game starts. If the driver refuses it, a notification says so in place of a crash."),
        B::new("vram_warn", CARD, "Warn below this much free video memory", Number, 3000)
            .range(0.0, 49152.0, 250.0, "MiB")
            .help("Checked with the card, before the game starts. 0: no warning.")
            .when("gpu_check", "Needs the card check"),
        // display: the screen
        B::new("game_resolution", SCREEN, "Game resolution", Resolution, "")
            .help("The resolution the game starts at, through Unity’s or Unreal’s launch arguments. Empty: the game's own.")
            .placeholder("2560x1440")
            .when("engine=unity|unreal", "Only for Unity and Unreal games"),
        B::new("gamescope", SCREEN, "Gamescope", Toggle, false)
            .help("Runs the game in its own compositor, to render below the screen’s resolution and upscale."),
        B::new("gamescope_output", SCREEN, "Output", Resolution, "native")
            .help("The size of Gamescope’s window. native: the size of the screen the game starts on.")
            .placeholder("native")
            .when("gamescope", gs),
        B::new("render_scale", SCREEN, "Render scale", Choice, 100)
            .number_choices(&[(100, "100%"), (85, "85%"), (75, "75%"), (67, "67%"), (50, "50%")])
            .unit("%")
            .editable()
            .help("How much of the output's width and height the game draws; Gamescope enlarges the rest. Less: more frames, a softer picture.")
            .when("gamescope", gs),
        B::new("gamescope_render", SCREEN, "Render size", Resolution, "")
            .help("A fixed size the game renders at, upscaled to the output, for a game with one resolution (an old 800x600 one). Empty: the render scale decides.")
            .placeholder("800x600")
            .when("gamescope", gs),
        B::new("upscaler", SCREEN, "Upscaler", Choice, "fsr")
            .choices(&[("fsr", "FSR 1"), ("nis", "NIS"), ("linear", "Linear"), ("integer", "Integer")])
            .help("How the picture is enlarged to the output. All four work on every card. FSR 1: sharp edges. NIS: sharper all over. Linear: soft. Integer: whole pixels, for old games.")
            .when("gamescope", gs),
        B::new("refresh_rate", SCREEN, "Refresh rate", Choice, 0)
            .number_choices(&[(0, "The screen’s"), (240, "240 Hz"), (165, "165 Hz"), (160, "160 Hz"), (144, "144 Hz"), (120, "120 Hz"), (60, "60 Hz")])
            .unit("Hz")
            .editable()
            .help("The rate the game believes the screen has, and the most frames Gamescope shows.")
            .when("gamescope", "Needs Gamescope; otherwise the screen’s own"),
        B::new("adaptive_sync", SCREEN, "Adaptive sync", Toggle, false)
            .help("The screen waits for each frame (VRR, FreeSync, G-Sync), inside Gamescope. The screen must have it.")
            .when("gamescope", gs),
        B::new("fullscreen", SCREEN, "Fullscreen", Toggle, true)
            .help("Gamescope fills the screen. Off: a window.")
            .when("gamescope", gs),
        B::new("clipboard", SCREEN, "Paste from the desktop", Toggle, false)
            .help("Hands the game the text you copy on the desktop (Gamescope only passes the clipboard out of the game).")
            .when("gamescope", gs),
        B::new("gamescope_args", SCREEN, "More Gamescope options", Text, "")
            .help("Added to Gamescope's command as they are. gamescope --help lists them.")
            .placeholder("--hdr-enabled")
            .mono()
            .local_only()
            .when("gamescope", gs),
        // display: over the game, and the mouse
        B::new("mangohud", INGAME, "MangoHud", Toggle, false)
            .help("Shows FPS, frame times and temperatures over the game."),
        B::new("mangohud_hidden", INGAME, "Start hidden", Toggle, true)
            .help("Right Shift + F12 shows it.")
            .when("mangohud", "Needs MangoHud"),
        B::new("obs_capture", INGAME, "OBS game capture", Toggle, false)
            .help("Lets OBS record the game directly (obs-vkcapture)."),
        B::new("mouse", INGAME, "Slow the mouse", Choice, "off")
            .choices(&[("dpi", "DPI"), ("gamescope", "Gamescope"), ("off", "Off")])
            .help("Only while the game is focused. DPI: the mouse itself goes slower. Gamescope: its movement is multiplied (Gamescope must be on)."),
        B::new("mouse_dpi", INGAME, "DPI in game", Number, 1800)
            .range(100.0, 30000.0, 100.0, "DPI")
            .help("The mouse goes back to its own DPI when the game isn't focused.")
            .when("mouse=dpi", "Only with DPI"),
        B::new("gamescope_mouse", INGAME, "Gamescope mouse multiplier", Number, 0.2)
            .range(0.05, 1.0, 0.05, "×")
            .help("Mouse movement × this value. Slow moves can get lost.")
            .when("mouse=gamescope, gamescope", "Only with Gamescope"),
    ]
    .into_iter()
    .map(|b| b.0)
    .collect()
}

/// The settings of a runner of its own (see runner.rs): what Ludrift needs to start the game itself.
pub fn runner_settings(runner: Runner) -> Vec<SettingDef> {
    use Kind::*;
    const START: Place = ("compat", HOW_IT_STARTS);
    let list = match runner {
        Runner::Command | Runner::Sober => Vec::new(),
        Runner::Umu => vec![
            B::new("umu_program", START, "Program", Text, "")
                .help("The game’s .exe, or its launcher’s, inside the prefix.")
                .placeholder("/games/Game/prefix/drive_c/Game/Launcher.exe")
                .mono()
                .local_only(),
            B::new("wine_prefix", START, "Wine prefix", Text, "")
                .help("The folder that is the game's Windows: its drive C, its registry, often its saves.")
                .placeholder("/games/Game/prefix")
                .mono()
                .local_only(),
            B::new("proton", START, "Proton", Text, "")
                .help("A Proton folder. ProtonPlus’s “Latest” folders follow new releases.")
                .placeholder("~/.local/share/Steam/compatibilitytools.d/GE-Proton Latest")
                .mono()
                .local_only(),
            B::new("umu_game_id", START, "umu game id", Text, "umu-default")
                .help("Picks the game’s fixes from umu’s database, such as umu-nikke.")
                .mono()
                .local_only(),
        ],
        Runner::Twintail => vec![
            B::new("twintail_install", START, "Install id", Text, "")
                .help("The --install id in Twintail’s own Steam shortcut for the game.")
                .mono()
                .local_only(),
            B::new("tt_update_check", START, "Check for game updates first", Toggle, true)
                .help("When a new version is out, TwintailLauncher’s window opens instead, so you can update and press Play there."),
            B::new("tt_runtime_update", START, "Update Steam Runtime 4 before launching", Toggle, true)
                .help("Otherwise Twintail updates it while the game is starting, and the launch fails. A broken runtime is always reinstalled."),
            B::new("tt_mangohud_hidden", START, "Start MangoHud hidden", Toggle, true)
                .help("Right Shift + F12 shows it. MangoHud itself is turned on in TwintailLauncher’s window."),
            B::new("tt_game_wait", START, "Show Twintail if the game hasn’t started after", Number, 180)
                .range(30.0, 900.0, 10.0, "s")
                .help("Its window then says what it waits for."),
            B::new("tt_exit_grace", START, "Quit Twintail when the game has been closed for", Number, 8)
                .range(3.0, 120.0, 1.0, "s")
                .help("Long enough for a game that restarts itself."),
            B::new("tt_short_run", START, "Keep Twintail open if the game closes within", Number, 60)
                .range(0.0, 600.0, 10.0, "s")
                .help("A crash, or the game asking for an update or a repair."),
        ],
    };
    list.into_iter().map(|b| b.0).collect()
}

/// The settings of one game: Ludrift's own, with what its profile hides and adds.
#[derive(Clone, Debug, Serialize)]
pub struct Schema {
    pub settings: Vec<SettingDef>,
}

impl Schema {
    /// A game started from Steam's (or a launcher's) command.
    pub fn for_game(profile: Option<&Profile>) -> Schema {
        Schema::of(profile, Runner::Command)
    }

    /// A game's settings: its runner's own first, then Ludrift's that reach it, then its profile's.
    pub fn of(profile: Option<&Profile>, runner: Runner) -> Schema {
        let excluded = runner.excluded();
        let mut settings = runner_settings(runner);
        settings.extend(builtin().into_iter().filter(|d| !excluded.contains(&d.key)));
        // the Proton build before how it starts
        if let Some(i) = settings.iter().position(|d| d.key == "runtime") {
            let build = settings.remove(i);
            settings.insert(0, build);
        }
        if let Some(p) = profile {
            for def in &mut settings {
                // the descriptor heap was one of vkd3d-proton's options: hidden with them
                let was = match def.key.as_str() {
                    "descriptor_heap" => "vkd3d_config",
                    key => key,
                };
                if p.hide.iter().any(|h| *h == def.key || h == was) {
                    def.hidden = true;
                }
                if let Some(extra) = p.options.get(&def.key) {
                    for c in extra {
                        if !def.choices.iter().any(|have| have.value.same(&c.value)) {
                            def.choices.push(crate::schema::Choice {
                                value: c.value.clone(),
                                label: c.label.clone(),
                            });
                        }
                    }
                }
            }
            for (key, s) in &p.settings {
                // Ludrift has one of that name now: its own does it
                if settings.iter().any(|d| &d.key == key) {
                    continue;
                }
                let mut def = B::new(key, ("compat", THIS_GAME), &s.label, Kind::Toggle, false)
                    .help(&s.help)
                    .0;
                def.when = s.when.clone();
                def.off = s.off.clone();
                def.from_profile = true;
                def.effect = Effect {
                    env: s.env.clone(),
                    args: s.args.clone(),
                    fix: s.fix.clone(),
                };
                settings.push(def);
            }
        }
        Schema { settings }
    }

    pub fn get(&self, key: &str) -> Option<&SettingDef> {
        self.settings.iter().find(|d| d.key == key)
    }

    pub fn defaults(&self) -> BTreeMap<String, Value> {
        self.settings
            .iter()
            .map(|d| (d.key.clone(), d.default.clone()))
            .collect()
    }

    /// Whether a setting applies, given the other values.
    pub fn applies(&self, key: &str, values: &BTreeMap<String, Value>) -> bool {
        match self.get(key).and_then(|d| d.when.as_deref()) {
            Some(w) => When::parse(w).map(|w| w.holds(values)).unwrap_or(true),
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_settings_are_consistent() {
        let mut all = builtin();
        for r in [Runner::Sober, Runner::Umu, Runner::Twintail] {
            all.extend(runner_settings(r));
        }
        let mut keys: Vec<_> = all.iter().map(|d| d.key.as_str()).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(n, keys.len(), "two settings share a key");
        for d in &all {
            assert!(
                GROUPS.iter().any(|g| g.id == d.group),
                "{} has an unknown group",
                d.key
            );
            assert!(!d.section.is_empty(), "{} has no section", d.key);
            assert!(d.help.len() > 10, "{} isn't explained", d.key);
            if let Some(w) = &d.when {
                let parsed = When::parse(w).unwrap_or_else(|e| panic!("{}: {e}", d.key));
                for k in parsed.keys() {
                    assert!(
                        k == "engine"
                            || crate::facts::KEYS.contains(&k)
                            || all.iter().any(|o| o.key == k),
                        "{} depends on unknown {k}",
                        d.key
                    );
                }
            }
            if d.kind == Kind::Choice && !d.editable {
                assert!(
                    d.choices.iter().any(|c| c.value.same(&d.default)),
                    "{}: default isn't a choice",
                    d.key
                );
            }
        }
    }

    #[test]
    fn a_profile_that_hides_vkd3d_protons_options_hides_the_descriptor_heap() {
        let profile = Profile {
            hide: vec!["vkd3d_config".into()],
            ..Default::default()
        };
        let schema = Schema::for_game(Some(&profile));
        let hidden = |key: &str| schema.settings.iter().any(|d| d.key == key && d.hidden);
        assert!(hidden("vkd3d_config") && hidden("descriptor_heap"));
        assert!(!hidden("low_latency"));
    }

    #[test]
    fn groups_are_full_and_sections_are_whole() {
        let all = builtin();
        for g in GROUPS {
            let n = all.iter().filter(|d| d.group == g.id && !d.hidden).count();
            assert!(n >= 5, "{} holds only {n} settings", g.title);
        }
        // a section's settings follow each other: each heading shows once
        let mut seen: Vec<&str> = Vec::new();
        for d in &all {
            if seen.last() != Some(&d.section.as_str()) {
                assert!(!seen.contains(&d.section.as_str()), "{}", d.section);
                seen.push(&d.section);
            }
        }
        // what only works on one maker's cards says so, and needs that card
        for d in all.iter().filter(|d| d.maker.is_some()) {
            let maker = d.maker.unwrap();
            assert!(
                d.when.as_ref().is_some_and(|w| w.contains(maker)),
                "{}",
                d.key
            );
        }
    }
}
