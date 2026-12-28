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
    /// what it does, in a few words, under its name in the menu
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

impl Choice {
    pub fn new(value: impl Into<Value>, label: impl Into<String>) -> Choice {
        Choice {
            value: value.into(),
            label: label.into(),
            about: None,
        }
    }

    pub fn about(mut self, about: impl Into<String>) -> Choice {
        self.about = Some(about.into()).filter(|a| !a.is_empty());
        self
    }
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
    /// what it does; then, each on a line of its own, when to use it and what it costs or needs
    pub help: String,
    /// what people type when they look for it, besides the words above
    #[serde(skip_serializing_if = "str::is_empty")]
    pub words: &'static str,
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

/// Why a setting of Proton's doesn't apply.
const FOR_PROTON: &str = "Only for games that run through Proton";

/// Where a setting is: its group, and its section there.
type Place = (&'static str, &'static str);

struct B(SettingDef);

impl B {
    fn new(key: &str, place: Place, label: &str, kind: Kind, default: impl Into<Value>) -> B {
        B(SettingDef {
            key: key.into(),
            label: label.into(),
            help: String::new(),
            words: "",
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
    /// What people type when they look for it.
    fn words(mut self, w: &'static str) -> B {
        self.0.words = w;
        self
    }
    fn when(mut self, w: &str, off: &str) -> B {
        self.0.when = Some(w.into());
        self.0.off = Some(off.into());
        self
    }
    /// Its choices: value, name, and what each does (empty: its name says it).
    fn choices<V: Into<Value> + Copy>(mut self, c: &[(V, &str, &str)]) -> B {
        self.0.choices = c
            .iter()
            .map(|(v, label, about)| Choice::new(*v, *label).about(*about))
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
            .choices(&[("", "Default", "")])
            .help(
                "The build that runs this Windows game on Linux.\n\
                 Try another when the game won't start, crashes or shows black videos. Players' reports name the one that worked.\n\
                 Default: the one in Ludrift's Settings → Proton and Wine. Latest: a source's newest build, kept up to date by Ludrift.",
            )
            .words("compatibility layer runner version latest newest update ge-proton umu won't start crash black video")
            .local_only()
            .in_presets(),
        B::new("game_args", START, "Game arguments", Text, "")
            .help(
                "Words given to the game itself when it starts, after its own command.\n\
                 Players' reports often name some. What each does is up to the game.",
            )
            .words("launch options parameters command line skip intro")
            .placeholder("e.g. -skipintro")
            .mono()
            .local_only()
            .in_presets(),
        B::new("env", START, "Environment variables", Text, "")
            .help(
                "Switches for the game, Proton and the graphics driver, as VAR=value words.\n\
                 In a report's launch options, they stand before %command%.\n\
                 They win over the ones these settings set.",
            )
            .words("launch options envvar %command% dxvk_config proton_")
            .placeholder("e.g. PROTON_ENABLE_NVAPI=1")
            .mono()
            .local_only()
            .in_presets(),
        B::new("run_before", START, "Commands in front", Text, "")
            .help(
                "Programs that start the game, in front of its own command.\n\
                 For a tool that has to wrap it, such as taskset. VAR=value words set variables.\n\
                 If one of them isn't installed, the game doesn't start.",
            )
            .words("launch options run before wrapper prefix gamemode gamemoderun taskset cores")
            .placeholder("e.g. taskset -c 0-7")
            .mono()
            .local_only(),
        B::new(
            "strip_wrappers",
            START,
            "Remove the launcher’s MangoHud and GameMode",
            Toggle,
            false,
        )
        .help(
            "Takes away the MangoHud and GameMode that Heroic or Lutris put in front of the game.\n\
             Turn it on when the overlay shows though it's off here. These settings alone decide then.",
        )
        .words("drop wrappers heroic lutris overlay twice"),
        // graphics: the frame rate
        B::new("vsync", FRAMES, "VSync", Choice, "game")
            .choices(&[
                ("game", "Game", "As set in the game"),
                ("off", "Off", "The least delay; may tear"),
                ("on", "On", "No tearing; no more frames than the screen shows"),
                ("fast", "Fast", "The newest finished frame: no tearing, no limit"),
            ])
            .help(
                "Shows each frame in step with the screen, so none is torn across the middle.\n\
                 On when the picture tears; Off for the least delay. A desktop on Wayland may keep frames whole with Off too.\n\
                 Forced underneath DirectX games, in place of the game's own. With MangoHud on, Vulkan and OpenGL games too.",
            )
            .words("tearing torn vertical sync input lag delay mailbox immediate triple buffering"),
        // its choices are joined by the screen's own when a page is shown (advice.rs)
        B::new("frame_cap", FRAMES, "Frame cap", Choice, 0)
            .choices(&[
                (0_i64, "Off", ""),
                (30, "30 FPS", ""),
                (60, "60 FPS", ""),
                (120, "120 FPS", ""),
            ])
            .unit("FPS")
            .editable()
            .help(
                "The most frames a second the game draws.\n\
                 For steadier frames, a cooler and quieter card, or to stay below the rate of a screen with variable refresh (G-Sync, FreeSync).\n\
                 For DirectX games, and Linux ones with MangoHud on; Gamescope's Refresh rate holds any game. Some games go wrong above 60: DXVK holds those at 60, and a cap here replaces that.",
            )
            .words("fps limit limiter framerate max noise heat stutter gsync freesync vrr"),
        B::new("low_latency", FRAMES, "Low latency", Toggle, false)
            .help(
                "Fewer frames wait in line, so the game answers the mouse and keys sooner.\n\
                 For fast games, mostly where the graphics card is what limits the frame rate.\n\
                 For DirectX 8 to 11, and a Proton build with the low-latency DXVK: DW-Proton or Proton-CachyOS.",
            )
            .words("input lag delay reflex anti-lag responsive mouse")
            .when("!native", FOR_PROTON),
        // graphics: DirectX
        B::new("graphics_api", DIRECTX, "Graphics API", Choice, "steam")
            .choices(&[
                ("steam", "Game", "As it starts by itself, or as picked in Steam's launch dialog"),
                ("d3d11", "DX11", ""),
                ("d3d12", "DX12", "Ray tracing usually needs it"),
                ("vulkan", "Vulkan", ""),
            ])
            .help(
                "What the game draws with.\n\
                 Try another when it crashes, stutters or shows glitches.\n\
                 A game that doesn't have the one picked may not start.",
            )
            .words("directx dx11 dx12 d3d11 d3d12 renderer crash stutter glitches")
            .when("engine=unity|unreal", "This game picks its own"),
        B::new("descriptor_heap", DIRECTX, "Descriptor heap", Toggle, true)
            .help(
                "A lighter way for DirectX 12 games to reach their textures. Some newer games need it.\n\
                 Leave it on. Off when a DirectX 12 game shows glitches or loses the graphics card, mostly on older drivers.\n\
                 For vkd3d-proton 3.1 and newer; older builds ignore it.",
            )
            .words("dx12 directx 12 vkd3d glitches textures device lost crash")
            .when("!native", FOR_PROTON),
        B::new("vkd3d_config", DIRECTX, "DirectX 12 workarounds", Choice, "")
            .choices(&[
                ("", "None", ""),
                ("nodxr", "No ray tracing", "The game sees a card without it"),
                ("single_queue", "One queue", "All work in one line, against hangs"),
                (
                    "no_upload_hvv",
                    "Keep uploads out of video memory",
                    "Frees some on a full card; a little slower",
                ),
            ])
            .editable()
            .mono()
            .placeholder("e.g. nodxr,single_queue")
            .help(
                "Options of vkd3d-proton, which runs DirectX 12 games on Vulkan.\n\
                 Only when a DirectX 12 game hangs or crashes, or a player's report names one.\n\
                 Custom: names from vkd3d-proton's own list, with commas between them.",
            )
            .words("vkd3d-proton options vkd3d_config dx12 ray tracing dxr rtx hang freeze vram")
            .when("!native", FOR_PROTON),
        // graphics: the card. Its choices are filled when a page is shown (the cards in this PC)
        B::new("gpu", CARD, "Graphics card", Choice, "")
            .choices(&[("", "Default", "")])
            .help(
                "The card this game runs on.\n\
                 Pick the stronger one when a game starts on the processor's own graphics.",
            )
            .words("gpu integrated dedicated prime offload hybrid laptop")
            .when("gpus>1", "Needs a second graphics card")
            .local_only(),
        B::new("nvidia_only", CARD, "NVIDIA card only", Toggle, false)
            .help("DXVK and vkd3d-proton never fall back to another card. “Graphics card” does this for any card.")
            .when("gpu_nvidia, gpus>1, !native", "Only with an NVIDIA card and another one")
            .only_on("nvidia")
            .retired(),
        B::new("dlss_preset", CARD, "DLSS preset", Choice, "game")
            .choices(&[
                ("game", "Game", "The one the game comes with"),
                ("K", "K", "Sharp and steady, for most games"),
                ("J", "J", "Close to K: less ghosting, more flicker"),
                ("M", "M", "Newer, for Performance mode: RTX 40 and 50"),
                ("L", "L", "Newer, for Ultra Performance: the heaviest"),
                ("E", "E", "The older kind: the lightest, softer"),
            ])
            .help(
                "The model DLSS draws the picture with, while DLSS is on in the game.\n\
                 Try K when the picture shimmers or smears.\n\
                 Newer models look better and cost more frames, most on RTX 20 and 30 cards.",
            )
            .words("upscaling upscaler nvidia super resolution transformer model ghosting blurry")
            .when("dlss, gpu_nvidia, !native", "Needs DLSS in a Windows game and an NVIDIA card")
            .only_on("nvidia"),
        B::new("fsr4_upgrade", CARD, "FSR 4 in place of FSR 3.1", Toggle, false)
            .help(
                "The game's FSR 3.1 becomes FSR 4: a better picture.\n\
                 Turn FSR 3.1 on in the game as well.\n\
                 Needs a card that runs FSR 4, and a build that brings it: GE-Proton, DW-Proton, Proton-CachyOS or Proton-EM.",
            )
            .words("upscaling upscaler amd radeon fidelityfx redstone blurry")
            .when("fsr, gpu_amd, !native", "Needs FSR in a Windows game and an AMD card")
            .only_on("amd"),
        B::new("gpu_check", CARD, "Test the card before the game", Toggle, false)
            .help(
                "A quick Vulkan test before the game starts.\n\
                 For a card or driver that sometimes hangs: if the driver refuses the test, a notification says so in place of a crash.",
            )
            .words("check gpu driver vulkan hang crash"),
        B::new("vram_warn", CARD, "Warn when free video memory is under", Number, 3000)
            .range(0.0, 49152.0, 250.0, "MiB")
            .help(
                "Checked with the card, before the game starts.\n\
                 A full card stutters: a browser or a recording may hold some of it.\n\
                 0: no warning.",
            )
            .words("vram memory full stutter")
            .when("gpu_check", "Needs the card test"),
        // display: the screen
        B::new("game_resolution", SCREEN, "Game resolution", Resolution, "")
            .help(
                "The resolution the game starts at, through its launch arguments.\n\
                 For a game that starts at the wrong size, or can't be set to the right one.\n\
                 Empty: the game's own.",
            )
            .words("size ultrawide 4k 1440p 1080p window")
            .placeholder("e.g. 2560x1440")
            .when("engine=unity|unreal", "Only for Unity and Unreal games"),
        B::new("gamescope", SCREEN, "Gamescope", Toggle, false)
            .help(
                "Runs the game in a screen of its own, which is then fitted to yours.\n\
                 To draw at a lower resolution for more frames, or for a game that handles its window, resolution or mouse badly.\n\
                 Without need it only adds a step. Its options show once it's on.",
            )
            .words("upscaling fsr fullscreen borderless window hdr alt tab resolution scale compositor"),
        B::new("gamescope_output", SCREEN, "Output size", Resolution, "native")
            .help(
                "The size of Gamescope’s picture on your screen.\n\
                 native: the screen's own size. Or type one.",
            )
            .words("resolution window size")
            .placeholder("native")
            .when("gamescope", gs),
        B::new("render_scale", SCREEN, "Render scale", Choice, 100)
            .choices(&[
                (100_i64, "100%", ""),
                (85, "85%", ""),
                (75, "75%", ""),
                (67, "67%", ""),
                (50, "50%", ""),
            ])
            .unit("%")
            .editable()
            .help(
                "How much of the output's width and height the game draws; Gamescope enlarges it to fit.\n\
                 Lower it for more frames when the graphics card is at its limit.\n\
                 The picture gets softer. DLSS, FSR or XeSS in the game itself look better.",
            )
            .words("upscaling resolution fps performance lower")
            .when("gamescope", gs),
        B::new("gamescope_render", SCREEN, "Fixed render size", Resolution, "")
            .help(
                "One exact size the game draws, enlarged to the output.\n\
                 For a game with a single resolution, such as an old 800x600 one.\n\
                 Empty: the render scale decides.",
            )
            .words("resolution old game 4:3 upscaling")
            .placeholder("e.g. 800x600")
            .when("gamescope", gs),
        B::new("upscaler", SCREEN, "Upscaler", Choice, "fsr")
            .choices(&[
                ("fsr", "FSR 1", "Sharp edges"),
                ("nis", "NIS", "Sharper all over"),
                ("linear", "Linear", "Soft"),
                ("integer", "Integer", "Whole pixels, for old games"),
            ])
            .help(
                "How Gamescope enlarges the picture to the output.\n\
                 It only works while the game draws less than the output. All four run on every card.",
            )
            .words("upscaling filter sharpness pixel art nvidia image scaling")
            .when("gamescope", gs),
        // its choices are the screen's own when a page is shown (advice.rs)
        B::new("refresh_rate", SCREEN, "Refresh rate", Choice, 0)
            .choices(&[
                (0_i64, "The screen’s", ""),
                (240, "240 Hz", ""),
                (165, "165 Hz", ""),
                (144, "144 Hz", ""),
                (120, "120 Hz", ""),
                (60, "60 Hz", ""),
            ])
            .unit("Hz")
            .editable()
            .help(
                "The rate the game believes the screen has, and the most frames Gamescope shows.\n\
                 Lower it for a game that misbehaves on a fast screen, or to hold it at a steady rate.",
            )
            .words("hz hertz fps limit")
            .when("gamescope", "Needs Gamescope; otherwise the screen’s own"),
        B::new("adaptive_sync", SCREEN, "Adaptive sync", Toggle, false)
            .help(
                "The screen waits for each frame (variable refresh, G-Sync, FreeSync), inside Gamescope too.\n\
                 On when your screen has it and the desktop uses it: no tearing, and next to no delay.",
            )
            .words("vrr gsync g-sync freesync variable refresh rate tearing")
            .when("gamescope", gs),
        B::new("fullscreen", SCREEN, "Fullscreen", Toggle, true)
            .help(
                "Gamescope fills the screen.\n\
                 Off: a window, with the desktop in reach.",
            )
            .words("windowed borderless")
            .when("gamescope", gs),
        B::new("clipboard", SCREEN, "Paste from the desktop", Toggle, false)
            .help(
                "Text you copy on the desktop can be pasted in the game.\n\
                 Gamescope by itself only passes text the other way, out of the game.",
            )
            .words("clipboard copy text")
            .when("gamescope", gs),
        B::new("gamescope_args", SCREEN, "More Gamescope options", Text, "")
            .help(
                "Added to Gamescope's command as they are.\n\
                 --hdr-enabled lets a game show HDR on a screen that does. gamescope --help lists the rest.",
            )
            .words("hdr arguments flags")
            .placeholder("e.g. --hdr-enabled")
            .mono()
            .local_only()
            .when("gamescope", gs),
        // display: over the game, and the mouse
        B::new("mangohud", INGAME, "MangoHud", Toggle, false)
            .help(
                "Shows FPS, frame times, load and temperatures over the game.\n\
                 To see what holds a game back: the graphics card or the processor.\n\
                 MangoHud's own settings file decides what it shows.",
            )
            .words("fps counter overlay hud frametime performance monitor temperature stutter"),
        B::new("mangohud_hidden", INGAME, "Start MangoHud hidden", Toggle, true)
            .help(
                "The overlay waits out of sight.\n\
                 Right Shift + F12 shows it, and hides it again.",
            )
            .words("overlay fps shortcut key")
            .when("mangohud", "Needs MangoHud"),
        B::new("obs_capture", INGAME, "OBS game capture", Toggle, false)
            .help(
                "OBS records the game itself, without the rest of the screen.\n\
                 In OBS, add a Game Capture source.\n\
                 Needs obs-vkcapture, for the game and for OBS.",
            )
            .words("stream streaming record recording vkcapture twitch youtube"),
        B::new("mouse", INGAME, "Slower mouse in the game", Choice, "off")
            .choices(&[
                ("dpi", "DPI", "The mouse itself goes slower"),
                (
                    "gamescope",
                    "Gamescope",
                    "Its movement is multiplied; Gamescope must be on",
                ),
                ("off", "Off", ""),
            ])
            .help(
                "Slows the mouse while the game is focused.\n\
                 For a game whose own sensitivity doesn't go low enough.\n\
                 DPI is for Razer mice, with OpenRazer's driver.",
            )
            .words("sensitivity dpi speed pointer cursor fast"),
        B::new("mouse_dpi", INGAME, "Mouse DPI in the game", Number, 1800)
            .range(100.0, 30000.0, 100.0, "DPI")
            .help(
                "Less is slower.\n\
                 The mouse goes back to its own DPI when the game isn't focused.",
            )
            .words("sensitivity speed")
            .when("mouse=dpi", "Only with DPI"),
        B::new("gamescope_mouse", INGAME, "Mouse speed in Gamescope", Number, 0.2)
            .range(0.05, 1.0, 0.05, "×")
            .help(
                "Mouse movement times this value: 0.5 is half as fast.\n\
                 At low values, very slow moves can get lost.",
            )
            .words("sensitivity multiplier")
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
                .help(
                    "The game’s .exe inside the prefix, or its launcher’s.\n\
                     The game starts in that file's folder.",
                )
                .words("exe executable path file")
                .placeholder("e.g. /games/Game/prefix/drive_c/Game/Launcher.exe")
                .mono()
                .local_only(),
            B::new("wine_prefix", START, "Wine prefix", Text, "")
                .help(
                    "The folder that is the game's Windows: its drive C, its registry, often its saves.\n\
                     Change it only when the folder moved: in another one the game starts as new.",
                )
                .words("folder drive_c saves registry")
                .placeholder("e.g. /games/Game/prefix")
                .mono()
                .local_only(),
            B::new("proton", START, "Proton", Text, "")
                .help(
                    "The folder of the Proton build that runs it.\n\
                     ProtonPlus’s “Latest” folders follow new releases.",
                )
                .words("compatibility layer version ge-proton")
                .placeholder("e.g. ~/.local/share/Steam/compatibilitytools.d/GE-Proton Latest")
                .mono()
                .local_only(),
            B::new("umu_game_id", START, "umu game id", Text, "umu-default")
                .help(
                    "Picks the game’s fixes from umu’s database, such as umu-nikke.\n\
                     umu-default: none.",
                )
                .words("protonfixes fixes gameid")
                .mono()
                .local_only(),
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
                            def.choices
                                .push(crate::schema::Choice::new(c.value.clone(), &c.label));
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
        for r in [Runner::Sober, Runner::Umu] {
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
            // what it does, then when to use it or what it needs; short enough for a tip
            let lines = d.help.lines().count();
            assert!(d.help.len() > 10 && lines <= 3, "{}: its help", d.key);
            assert!(lines > 1 || d.hidden, "{} only says what it does", d.key);
            assert!(!d.help.lines().any(|l| l.trim() != l), "{}: spaces", d.key);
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
