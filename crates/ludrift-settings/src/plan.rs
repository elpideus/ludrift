//! Turning a game's values and Steam's command into the command that starts the game.
//!
//! The order of the wrappers, from the outside in: commands from "Run before", Gamescope, the
//! clipboard helper, MangoHud, the OBS capture hook, then Steam's own command (with the game's
//! arguments added at its end).

use crate::config::GameInfo;
use crate::resolve::Resolved;
use crate::runner::{Runner, SOBER_APP, TwintailRun, twintail};
use crate::schema::Schema;
use crate::screen::Screen;
use crate::value::Value;
use serde::Serialize;
use std::path::PathBuf;

/// Arguments that pick a graphics API, dropped when Ludrift picks one.
const API_ARGS: &[&str] = &[
    "-force-d3d11",
    "-force-d3d12",
    "-force-vulkan",
    "-force-glcore",
    "-dx11",
    "-dx12",
    "-d3d11",
    "-d3d12",
    "-vulkan",
];

impl Host {
    /// What's installed and set up here.
    pub fn detect(paths: &crate::paths::Paths) -> Host {
        let exec = |p: &std::path::Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        };
        let helper = paths.home.join(".local/bin/gamescope-clipboard");
        let in_path = |name: &str| {
            std::env::var_os("PATH").and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join(name))
                    .find(|f| exec(f))
            })
        };
        Host {
            home: paths.home.clone(),
            wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
            mangohud_config: std::env::var("MANGOHUD_CONFIG").ok(),
            clipboard_helper: if exec(&helper) {
                Some(helper)
            } else {
                in_path("gamescope-clipboard")
            },
            game_mouse: paths.home.join(".config/game-mouse.conf").is_file(),
            cards: crate::facts::cards(std::path::Path::new("/")),
        }
    }
}

/// What the computer offers at launch time.
#[derive(Clone, Debug, Default)]
pub struct Host {
    /// your home folder, for ~ in paths you typed
    pub home: PathBuf,
    pub wayland_display: Option<String>,
    /// MANGOHUD_CONFIG as Ludrift was started with it
    pub mangohud_config: Option<String>,
    /// gamescope-clipboard, when installed
    pub clipboard_helper: Option<PathBuf>,
    /// game-mouse is set up (its config exists)
    pub game_mouse: bool,
    /// the graphics cards, as the "Graphics card" setting names them
    pub cards: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MouseAction {
    /// the game's section in game-mouse.conf
    pub section: String,
    /// game-mouse leaves this game alone (Gamescope slows the mouse instead, or nothing does)
    pub skip: bool,
    /// start game-mouse.service, which lowers the DPI while the game is focused
    pub start_service: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Plan {
    pub argv: Vec<String>,
    /// variables to set, in order (a later one wins)
    pub env: Vec<(String, String)>,
    /// check the graphics card first; warn below this many MiB of free video memory
    pub gpu_check: Option<i64>,
    pub mouse: Option<MouseAction>,
    /// built-in fixes to run first
    pub fixes: Vec<String>,
    /// settings that couldn't be used, and why
    pub notes: Vec<String>,
    /// the folder the game starts in (umu: the program's)
    pub cwd: Option<String>,
    /// started from Steam: go back to the desktop's environment first, so Steam's runtime PATH
    /// and libraries don't reach flatpak or umu-run
    pub desktop_env: bool,
    /// and drop Steam's ids (SteamAppId and the like): some launchers lock features when they see
    /// Steam, and DW-Proton's fixes expect them gone
    pub drop_steam_ids: bool,
    /// TwintailLauncher starts the game: the launcher waits for it instead of becoming it
    pub twintail: Option<TwintailRun>,
}

impl Plan {
    pub fn env_value(&self, key: &str) -> Option<&str> {
        self.env
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// "3440x1440" (also "3440×1440").
pub fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.trim().split_once(['x', 'X', '×'])?;
    let (w, h) = (w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

/// Gamescope's render size for a render scale: even numbers, as the import found them.
pub fn render_size(w: u32, h: u32, scale: f64) -> (u32, u32) {
    let f = scale / 100.0;
    let even = |x: u32| ((f64::from(x) * f / 2.0).round() as u32) * 2;
    (even(w), even(h))
}

/// Splits text the way a shell splits words, without expanding anything.
pub fn words(text: &str) -> Result<Vec<String>, String> {
    shell_words::split(text).map_err(|e| format!("“{text}”: {e}"))
}

fn is_assignment(w: &str) -> bool {
    w.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty()
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !k.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// vkd3d-proton's options: the descriptor heap's switch, then those picked or typed, each once. A
/// typed `descriptor_heap` or `no_descriptor_heap` wins over the switch. vkd3d-proton skips the
/// names it doesn't know, so an older one isn't bothered.
fn vkd3d_config(descriptor_heap: bool, options: &str) -> String {
    let typed = options
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|o| !o.is_empty());
    let mut all: Vec<&str> = Vec::new();
    for o in typed {
        if !all.contains(&o) {
            all.push(o);
        }
    }
    if !all.iter().any(|o| o.ends_with("descriptor_heap")) {
        all.insert(
            0,
            if descriptor_heap {
                "descriptor_heap"
            } else {
                "no_descriptor_heap"
            },
        );
    }
    all.join(",")
}

pub fn build(
    schema: &Schema,
    r: &Resolved,
    info: &GameInfo,
    incoming: &[String],
    screens: &[Screen],
    host: &Host,
) -> Plan {
    let mut plan = Plan::default();
    let runner = Runner::of(info);
    // a game Ludrift starts itself gets only what's meant for it from Steam's command
    let mut args: Vec<String> = runner.game_args(incoming);
    let engine = r.text("engine");
    let gamescope = r.on("gamescope");

    // a launcher's own MangoHud and GameMode (Heroic puts them first), so these settings alone decide
    if r.on("strip_wrappers") {
        loop {
            match args.first().map(String::as_str) {
                Some(a) if a == "mangohud" || a.ends_with("/mangohud") => {
                    args.remove(0);
                    if args.first().is_some_and(|a| a == "--dlsym") {
                        args.remove(0);
                    }
                }
                Some(a) if a == "gamemoderun" || a.ends_with("/gamemoderun") => {
                    args.remove(0);
                }
                _ => break,
            }
        }
    }

    // graphics API: replaces the one Steam's launch dialog passed
    let api = r.text("graphics_api");
    if !api.is_empty() && api != "steam" {
        let arg = match (engine.as_str(), api.as_str()) {
            ("unity", "d3d11" | "d3d12" | "vulkan") => Some(format!("-force-{api}")),
            ("unreal", "d3d11" | "d3d12") => Some(format!("-{api}")),
            ("unreal", "vulkan") => Some("-vulkan".into()),
            _ => None,
        };
        match arg {
            Some(a) => {
                args.retain(|x| !API_ARGS.contains(&x.as_str()));
                args.push(a);
            }
            None => plan.notes.push(format!(
                "graphics API {api}: Ludrift doesn't know how to pass it to this game (engine: {})",
                or_unknown(&engine)
            )),
        }
    }

    // the resolution the game starts at
    let res = r.text("game_resolution");
    if !res.is_empty() {
        match (parse_size(&res), engine.as_str()) {
            (Some((w, h)), "unity") => args.extend([
                "-screen-width".into(),
                w.to_string(),
                "-screen-height".into(),
                h.to_string(),
                "-screen-fullscreen".into(),
                "1".into(),
            ]),
            (Some((w, h)), "unreal") => args.extend([
                format!("-ResX={w}"),
                format!("-ResY={h}"),
                "-FULLSCREEN".into(),
            ]),
            (Some(_), _) => plan.notes.push(format!(
                "game resolution {res}: this game takes no resolution argument"
            )),
            (None, _) => plan
                .notes
                .push(format!("game resolution “{res}”: expected WIDTHxHEIGHT")),
        }
    }

    match words(&r.text("game_args")) {
        Ok(w) => args.extend(w),
        Err(e) => plan.notes.push(format!("game arguments: {e}")),
    }

    // variables
    let mut env: Vec<(String, String)> = Vec::new();
    let mut set = |k: &str, v: String| env.push((k.to_string(), v));
    // the card chosen for the game: the only one Vulkan shows it (Mesa's device selection, which
    // every driver goes through), and the one OpenGL uses
    let card = r.text("gpu");
    if !card.is_empty() && !host.cards.contains(&card) {
        plan.notes
            .push("the graphics card chosen for it isn't in this PC: the system's choice".into());
    } else if let Some((vendor, _)) = card.split_once(':') {
        set("MESA_VK_DEVICE_SELECT", format!("{card}!"));
        if vendor == "10de" {
            set("__NV_PRIME_RENDER_OFFLOAD", "1".into());
            set("__VK_LAYER_NV_optimus", "NVIDIA_only".into());
            set("__GLX_VENDOR_LIBRARY_NAME", "nvidia".into());
        } else {
            set("DRI_PRIME", card.clone());
            set("__GLX_VENDOR_LIBRARY_NAME", "mesa".into());
        }
    }
    if r.on("nvidia_only") {
        set("DXVK_FILTER_DEVICE_NAME", "NVIDIA".into());
        set("VKD3D_FILTER_DEVICE_NAME", "NVIDIA".into());
    }
    if schema.get("descriptor_heap").is_some() {
        set(
            "VKD3D_CONFIG",
            vkd3d_config(r.on("descriptor_heap"), &r.text("vkd3d_config")),
        );
    }
    let dlss = r.text("dlss_preset");
    if !dlss.is_empty() && dlss != "game" {
        set("PROTON_ENABLE_NVAPI", "1".into());
        set("DXVK_NVAPI_DRS_NGX_DLSS_SR_OVERRIDE", "on".into());
        set(
            "DXVK_NVAPI_DRS_NGX_DLSS_SR_OVERRIDE_RENDER_PRESET_SELECTION",
            format!("render_preset_{}", dlss.to_ascii_lowercase()),
        );
    }
    if r.on("fsr4_upgrade") {
        set("PROTON_FSR4_UPGRADE", "1".into());
    }
    if r.on("low_latency") {
        set("PROTON_DXVK_LOWLATENCY", "1".into());
    }
    let cap = r.num("frame_cap");
    if cap > 0.0 {
        set("DXVK_FRAME_RATE", format!("{}", cap as i64));
        set("VKD3D_FRAME_RATE", format!("{}", cap as i64));
    }
    // the game's own settings from its profile
    for def in schema
        .settings
        .iter()
        .filter(|d| d.from_profile && r.on(&d.key) && schema.applies(&d.key, &r.values))
    {
        for (k, v) in &def.effect.env {
            set(k, v.clone());
        }
        // a switch the command already has isn't added twice (Steam's own launch options may carry it)
        for a in &def.effect.args {
            if !args.contains(a) {
                args.push(a.clone());
            }
        }
        if let Some(f) = &def.effect.fix {
            plan.fixes.push(f.clone());
        }
    }
    // your own variables come last, so they win
    match words(&r.text("env")) {
        Ok(ws) => {
            for w in ws {
                match w.split_once('=') {
                    Some((k, v)) if is_assignment(&w) => set(k, v.into()),
                    _ => plan
                        .notes
                        .push(format!("environment: “{w}” isn't VAR=value")),
                }
            }
        }
        Err(e) => plan.notes.push(format!("environment: {e}")),
    }

    // VSync, forced underneath the game: by MangoHud when it's loaded, else by DXVK
    let mangohud = r.on("mangohud");
    let vsync = r.text("vsync");
    let mut mh_extra: Vec<String> = Vec::new();
    match vsync.as_str() {
        "off" | "on" | "fast" if mangohud => {
            mh_extra.push(format!(
                "vsync={}",
                match vsync.as_str() {
                    "off" => 1,
                    "on" => 3,
                    _ => 2,
                }
            ));
            if vsync != "fast" {
                mh_extra.push(format!("gl_vsync={}", if vsync == "on" { 1 } else { 0 }));
            }
        }
        "off" | "on" | "fast" => {
            let opt = match vsync.as_str() {
                "off" => "dxgi.syncInterval=0",
                "on" => "dxgi.syncInterval=1",
                _ => "dxgi.syncInterval=0;dxgi.tearFree=True",
            };
            let joined = match env.iter().rev().find(|(k, _)| k == "DXVK_CONFIG") {
                Some((_, old)) if !old.is_empty() => format!("{old};{opt}"),
                _ => opt.to_string(),
            };
            env.push(("DXVK_CONFIG".into(), joined));
        }
        _ => {}
    }
    // MangoHud hidden (Right Shift+F12 shows it). read_cfg keeps ~/.config/MangoHud/MangoHud.conf,
    // and a MANGOHUD_CONFIG of yours stays in front.
    if mangohud && (r.on("mangohud_hidden") || !mh_extra.is_empty()) {
        let existing = env
            .iter()
            .rev()
            .find(|(k, _)| k == "MANGOHUD_CONFIG")
            .map(|(_, v)| v.clone())
            .or_else(|| host.mangohud_config.clone());
        let mut parts: Vec<String> = existing.into_iter().filter(|s| !s.is_empty()).collect();
        parts.push("read_cfg".into());
        if r.on("mangohud_hidden") {
            parts.push("no_display".into());
        }
        parts.extend(mh_extra);
        env.push(("MANGOHUD_CONFIG".into(), parts.join(",")));
    }

    // the mouse: game-mouse lowers the DPI while the game is focused, or Gamescope multiplies it
    let mut mouse = r.text("mouse");
    if mouse == "gamescope" && !gamescope {
        plan.notes.push(
            "slowing the mouse through Gamescope needs Gamescope on: leaving the mouse alone"
                .into(),
        );
        mouse = "off".into();
    }
    if host.game_mouse
        && let Some(section) = info.mouse_section.clone()
    {
        plan.mouse = Some(MouseAction {
            section,
            skip: mouse != "dpi",
            start_service: mouse == "dpi",
        });
    } else if mouse == "dpi" {
        plan.notes.push(if host.game_mouse {
            "the DPI switch needs the game's game-mouse section".into()
        } else {
            "the DPI switch needs game-mouse".into()
        });
    }

    // the game's own command: Steam's, or the one its runner makes
    let mut argv = match runner {
        Runner::Command => args,
        Runner::Umu => {
            let program = expand(&host.home, &r.text("umu_program"));
            let prefix = expand(&host.home, &r.text("wine_prefix"));
            let proton = expand(&host.home, &r.text("proton"));
            if program.is_empty() {
                plan.notes
                    .push("umu-run: the game’s program isn’t set (How it starts → Program)".into());
            }
            for (k, v) in [
                ("GAMEID", r.text("umu_game_id")),
                ("PROTONPATH", proton),
                ("WINEPREFIX", prefix),
            ] {
                if !v.is_empty() {
                    env.push((k.into(), v));
                }
            }
            plan.cwd = std::path::Path::new(&program)
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| d.display().to_string());
            plan.desktop_env = true;
            plan.drop_steam_ids = true;
            let mut a = vec!["umu-run".to_string(), program];
            a.extend(args);
            a
        }
        Runner::Sober => {
            // the variables become flatpak's --env, added at the end, once they're all known
            plan.desktop_env = true;
            let mut a: Vec<String> = [
                "flatpak",
                "run",
                "--branch=stable",
                "--arch=x86_64",
                "--command=sober",
                "--file-forwarding",
                SOBER_APP,
                "--",
                "@@u",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            a.extend(args);
            a.push("@@".into());
            a
        }
        Runner::Twintail => {
            let mut install = r.text("twintail_install");
            let mut rest = Vec::new();
            let mut it = args.into_iter();
            while let Some(a) = it.next() {
                if let Some(id) = a.strip_prefix("--install=") {
                    if install.is_empty() {
                        install = id.to_string();
                    }
                } else if a == "--install" {
                    if let Some(id) = it.next()
                        && install.is_empty()
                    {
                        install = id;
                    }
                } else {
                    rest.push(a);
                }
            }
            // one of the library's: its id there is the install's
            if install.is_empty() && info.store.as_deref() == Some("twintail") {
                install = info.store_id.clone().unwrap_or_default();
            }
            if install.is_empty() {
                plan.notes.push(
                    "TwintailLauncher: the install id isn’t set (How it starts → Install id)"
                        .into(),
                );
            }
            let secs = |k: &str| r.num(k).max(0.0) as u64;
            plan.twintail = Some(TwintailRun {
                install: install.clone(),
                update_check: r.on("tt_update_check"),
                runtime_update: r.on("tt_runtime_update"),
                mangohud_hidden: r.on("tt_mangohud_hidden"),
                game_wait: secs("tt_game_wait"),
                exit_grace: secs("tt_exit_grace"),
                short_run: secs("tt_short_run"),
            });
            let mut a = vec![twintail(), format!("--install={install}")];
            a.extend(rest);
            a
        }
    };
    // the wrappers, from the inside out (Sober's sandbox gets MangoHud and the OBS hook as layers)
    if runner.host_wrappers() {
        if r.on("obs_capture") {
            argv.insert(0, "obs-gamecapture".into());
        }
        if mangohud {
            argv.insert(0, "mangohud".into());
        }
    }
    if gamescope {
        if r.on("clipboard") {
            match &host.clipboard_helper {
                Some(helper) => {
                    // Gamescope unsets WAYLAND_DISPLAY inside; the helper gets the desktop's this way
                    env.push((
                        "GAMESCOPE_CLIPBOARD_HOST".into(),
                        host.wayland_display.clone().unwrap_or_default(),
                    ));
                    argv.splice(0..0, [helper.display().to_string(), "--".into()]);
                }
                None => plan
                    .notes
                    .push("paste from the desktop needs gamescope-clipboard".into()),
            }
        }
        let mut g = vec!["gamescope".to_string()];
        let screen = screens
            .iter()
            .max_by_key(|s| u64::from(s.width) * u64::from(s.height));
        let out = r.text("gamescope_output");
        let size = if out.is_empty() || out == "native" {
            screen.map(|s| (s.width, s.height))
        } else {
            parse_size(&out)
        };
        // a game with one fixed size (an old 800x600 one) is rendered at that size and upscaled
        let fixed_render = parse_size(&r.text("gamescope_render"));
        let scale = r.num("render_scale");
        let scaled = scale > 0.0 && scale < 100.0;
        match size {
            Some((w, h)) => {
                g.extend(["-W".into(), w.to_string(), "-H".into(), h.to_string()]);
                if let Some((rw, rh)) = fixed_render {
                    g.extend(["-w".into(), rw.to_string(), "-h".into(), rh.to_string()]);
                } else if scaled {
                    let (rw, rh) = render_size(w, h, r.num("render_scale"));
                    g.extend(["-w".into(), rw.to_string(), "-h".into(), rh.to_string()]);
                }
            }
            None => plan.notes.push(
                "Gamescope's output: the screen's size isn't known, Gamescope picks its own".into(),
            ),
        }
        let hz = r.num("refresh_rate");
        let hz = if hz > 0.0 {
            Some(hz as u32)
        } else {
            screen.map(|s| s.refresh).filter(|r| *r > 0)
        };
        if let Some(hz) = hz {
            g.extend(["-r".into(), hz.to_string()]);
        }
        if r.on("fullscreen") {
            g.push("-f".into());
        }
        if size.is_some() && (fixed_render.is_some() || scaled) {
            match r.text("upscaler").as_str() {
                "integer" => g.extend(["-S".into(), "integer".into()]),
                "" => {}
                f => g.extend(["-F".into(), f.into()]),
            }
        }
        if r.on("adaptive_sync") {
            g.push("--adaptive-sync".into());
        }
        match words(&r.text("gamescope_args")) {
            Ok(w) => g.extend(w),
            Err(e) => plan.notes.push(format!("Gamescope options: {e}")),
        }
        if mouse == "gamescope" {
            g.extend(["-s".into(), fmt_num(r.num("gamescope_mouse"))]);
        }
        g.push("--".into());
        argv.splice(0..0, g);
    }
    // Run before: VAR=value words set variables, the rest runs in front of everything
    match words(&r.text("run_before")) {
        Ok(ws) => {
            let split = ws
                .iter()
                .position(|w| !is_assignment(w))
                .unwrap_or(ws.len());
            for w in &ws[..split] {
                let (k, v) = w.split_once('=').expect("an assignment");
                env.push((k.into(), v.into()));
            }
            argv.splice(0..0, ws[split..].iter().cloned());
        }
        Err(e) => plan.notes.push(format!("run before: {e}")),
    }

    if r.on("gpu_check") {
        plan.gpu_check = Some(
            r.values
                .get("vram_warn")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        );
    }
    plan.argv = argv;
    // one entry per variable: a later one (yours, say) replaces an earlier one where it stood
    let mut merged: Vec<(String, String)> = Vec::new();
    for (k, v) in env {
        match merged.iter_mut().find(|(m, _)| *m == k) {
            Some(slot) => slot.1 = v,
            None => merged.push((k, v)),
        }
    }
    plan.env = merged;
    // Sober: every variable goes into its sandbox through flatpak's --env, after the layers' own
    if runner == Runner::Sober
        && let Some(at) = plan.argv.iter().position(|a| a == SOBER_APP)
    {
        let mut flags = Vec::new();
        if r.on("obs_capture") {
            flags.push("--env=OBS_VKCAPTURE=1".to_string());
        }
        if mangohud {
            // the sandbox doesn't see ~/.config: this lets MangoHud read MangoHud.conf (read_cfg)
            flags.push("--env=MANGOHUD=1".into());
            flags.push("--filesystem=xdg-config/MangoHud:ro".into());
        }
        flags.extend(plan.env.drain(..).map(|(k, v)| format!("--env={k}={v}")));
        plan.argv.splice(at..at, flags);
    }
    plan
}

/// ~ and $HOME at the start of a path you typed.
fn expand(home: &std::path::Path, p: &str) -> String {
    let p = p.trim();
    if home.as_os_str().is_empty() {
        return p.to_string();
    }
    for prefix in ["~/", "$HOME/", "${HOME}/"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            return home.join(rest).display().to_string();
        }
    }
    p.to_string()
}

fn or_unknown(s: &str) -> &str {
    if s.is_empty() { "not known" } else { s }
}

fn fmt_num(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// A command as you'd type it in a shell.
pub fn quote(argv: &[String]) -> String {
    shell_words::join(argv)
}

/// The launch log hides one-time login codes (Epic's, passed by legendary).
pub fn redact(arg: &str) -> String {
    let lower = arg.to_ascii_lowercase();
    for key in ["-auth_password=", "-auth_code=", "--auth-code="] {
        if lower.starts_with(key) {
            return format!("{}…", &arg[..key.len()]);
        }
    }
    arg.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, GameConfig};
    use crate::paths::Paths;

    fn cmd() -> Vec<String> {
        [
            "/s/reaper",
            "SteamLaunch",
            "AppId=4508340",
            "--",
            "/p/proton",
            "waitforexitandrun",
            "/g/NTE.exe",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn plan_for(values: &[(&str, Value)], engine: &str, host: &Host) -> Plan {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let app = AppConfig::load(&paths).unwrap();
        let info = GameInfo {
            name: "NTE".into(),
            engine: Some(engine.into()),
            mouse_section: Some("NTE".into()),
            ..Default::default()
        };
        let mut game = GameConfig::new(&paths, "nte", info.clone());
        for (k, v) in values {
            game.set(k, Some(v.clone()));
        }
        let schema = Schema::for_game(None);
        let r = crate::resolve::resolve(&schema, &app, &game, None, None);
        build(&schema, &r, &info, &cmd(), &[], host)
    }

    /// NTE as nte-launch starts it: the same command, the same variables.
    #[test]
    fn nte_like_nte_launch() {
        let host = Host {
            game_mouse: true,
            ..Default::default()
        };
        let p = plan_for(
            &[
                ("gamescope", true.into()),
                ("gamescope_output", "3440x1440".into()),
                ("render_scale", Value::Int(75)),
                ("refresh_rate", Value::Int(160)),
                ("adaptive_sync", true.into()),
                ("upscaler", "fsr".into()),
                ("mangohud", true.into()),
                ("obs_capture", true.into()),
                ("mouse", "dpi".into()),
                ("graphics_api", "d3d11".into()),
                ("dlss_preset", "K".into()),
                ("low_latency", true.into()),
                ("frame_cap", Value::Int(60)),
                ("run_before", "taskset -c 0-15 gamemoderun".into()),
            ],
            "unreal",
            &host,
        );
        let expect = "taskset -c 0-15 gamemoderun gamescope -W 3440 -H 1440 -w 2580 -h 1080 -r 160 -f -F fsr --adaptive-sync -- mangohud obs-gamecapture /s/reaper SteamLaunch AppId=4508340 -- /p/proton waitforexitandrun /g/NTE.exe -d3d11";
        assert_eq!(p.argv.join(" "), expect);
        assert_eq!(p.env_value("MANGOHUD_CONFIG"), Some("read_cfg,no_display"));
        assert_eq!(
            p.env_value("DXVK_NVAPI_DRS_NGX_DLSS_SR_OVERRIDE_RENDER_PRESET_SELECTION"),
            Some("render_preset_k")
        );
        assert_eq!(p.env_value("DXVK_FRAME_RATE"), Some("60"));
        assert_eq!(
            p.mouse,
            Some(MouseAction {
                section: "NTE".into(),
                skip: false,
                start_service: true
            })
        );
        assert!(p.notes.is_empty(), "{:?}", p.notes);
    }

    #[test]
    fn api_replaces_steams_and_vsync_goes_through_mangohud_or_dxvk() {
        let mut c = cmd();
        c.push("-force-d3d11".into());
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let app = AppConfig::load(&paths).unwrap();
        let info = GameInfo {
            engine: Some("unity".into()),
            ..Default::default()
        };
        let mut game = GameConfig::new(&paths, "x", info.clone());
        game.set("graphics_api", Some("vulkan".into()));
        game.set("vsync", Some("off".into()));
        let schema = Schema::for_game(None);
        let r = crate::resolve::resolve(&schema, &app, &game, None, None);
        let p = build(&schema, &r, &info, &c, &[], &Host::default());
        assert!(!p.argv.contains(&"-force-d3d11".to_string()));
        assert_eq!(p.argv.last().map(String::as_str), Some("-force-vulkan"));
        assert_eq!(p.env_value("DXVK_CONFIG"), Some("dxgi.syncInterval=0"));

        let p = plan_for(
            &[
                ("mangohud", true.into()),
                ("mangohud_hidden", false.into()),
                ("vsync", "on".into()),
            ],
            "unreal",
            &Host::default(),
        );
        assert_eq!(
            p.env_value("MANGOHUD_CONFIG"),
            Some("read_cfg,vsync=3,gl_vsync=1")
        );
    }

    #[test]
    fn defaults_change_nothing() {
        let p = plan_for(&[], "unreal", &Host::default());
        assert_eq!(p.argv, cmd());
        assert_eq!(others(&p), [] as [&str; 0]);
        assert!(p.gpu_check.is_none() && p.fixes.is_empty() && p.mouse.is_none());
    }

    #[test]
    fn native_output_and_refresh_follow_the_screen() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let app = AppConfig::load(&paths).unwrap();
        let info = GameInfo::default();
        let mut game = GameConfig::new(&paths, "x", info.clone());
        game.set("gamescope", Some(true.into()));
        game.set("render_scale", Some(Value::Int(50)));
        game.set("upscaler", Some("integer".into()));
        game.set("mouse", Some("gamescope".into()));
        let schema = Schema::for_game(None);
        let r = crate::resolve::resolve(&schema, &app, &game, None, None);
        let screens = [Screen {
            name: "DP-2".into(),
            description: String::new(),
            width: 1920,
            height: 1080,
            refresh: 60,
        }];
        let p = build(
            &schema,
            &r,
            &info,
            &["/game".to_string()],
            &screens,
            &Host::default(),
        );
        assert_eq!(
            p.argv.join(" "),
            "gamescope -W 1920 -H 1080 -w 960 -h 540 -r 60 -f -S integer -s 0.2 -- /game"
        );
    }

    #[test]
    fn fixed_render_size_is_upscaled() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let app = AppConfig::load(&paths).unwrap();
        let info = GameInfo::default();
        let mut game = GameConfig::new(&paths, "x", info.clone());
        game.set("gamescope", Some(true.into()));
        game.set("gamescope_render", Some("800x600".into()));
        let schema = Schema::for_game(None);
        let r = crate::resolve::resolve(&schema, &app, &game, None, None);
        let screens = [Screen {
            name: "DP-2".into(),
            description: String::new(),
            width: 3440,
            height: 1440,
            refresh: 165,
        }];
        let p = build(
            &schema,
            &r,
            &info,
            &["/game".to_string()],
            &screens,
            &Host::default(),
        );
        let line = p.argv.join(" ");
        assert!(
            line.starts_with("gamescope -W 3440 -H 1440 -w 800 -h 600 -r 165 -f -F fsr"),
            "{line}"
        );
    }

    #[test]
    fn heroic_wrappers_and_run_before_variables() {
        let p = {
            let d = tempfile::tempdir().unwrap();
            let paths = Paths {
                config: d.path().join("c"),
                data: d.path().join("d"),
                state: d.path().join("s"),
                home: d.path().into(),
            };
            let app = AppConfig::load(&paths).unwrap();
            let info = GameInfo::default();
            let mut game = GameConfig::new(&paths, "rl", info.clone());
            game.set("strip_wrappers", Some(true.into()));
            game.set(
                "run_before",
                Some("PULSE_LATENCY_MSEC=60 gamemoderun".into()),
            );
            game.set("dlss_preset", Some("K".into()));
            game.set(
                "env",
                Some("A=1 'B=two words' DXVK_NVAPI_DRS_NGX_DLSS_SR_OVERRIDE=off".into()),
            );
            let schema = Schema::for_game(None);
            let r = crate::resolve::resolve(&schema, &app, &game, None, None);
            let incoming: Vec<String> = [
                "mangohud",
                "--dlsym",
                "gamemoderun",
                "umu-run",
                "Launcher.exe",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            build(&schema, &r, &info, &incoming, &[], &Host::default())
        };
        assert_eq!(p.argv.join(" "), "gamemoderun umu-run Launcher.exe");
        assert_eq!(p.env_value("PULSE_LATENCY_MSEC"), Some("60"));
        assert_eq!(p.env_value("B"), Some("two words"));
        let dlss: Vec<_> = p
            .env
            .iter()
            .filter(|(k, _)| k == "DXVK_NVAPI_DRS_NGX_DLSS_SR_OVERRIDE")
            .collect();
        assert_eq!(dlss.len(), 1, "one entry per variable: {:?}", p.env);
        assert_eq!(dlss[0].1, "off", "yours wins");
        assert_eq!(redact("-AUTH_PASSWORD=abc123"), "-AUTH_PASSWORD=…");
    }

    fn runner_plan(runner: &str, values: &[(&str, Value)], incoming: &[&str], host: &Host) -> Plan {
        let info = GameInfo {
            name: "G".into(),
            mouse_section: Some("G".into()),
            runner: Some(runner.into()),
            ..Default::default()
        };
        plan_of(info, values, incoming, host)
    }

    fn plan_of(info: GameInfo, values: &[(&str, Value)], incoming: &[&str], host: &Host) -> Plan {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        // your defaults for every game: what a runner can't use must not reach it
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(
            paths.config.join("settings.toml"),
            "[defaults]\ngamescope = true\nnvidia_only = true\nrun_before = \"gamemoderun\"\nmangohud = true\n",
        )
        .unwrap();
        let app = AppConfig::load(&paths).unwrap();
        let mut game = GameConfig::new(&paths, "g", info.clone());
        for (k, v) in values {
            game.set(k, Some(v.clone()));
        }
        let schema = Schema::of(None, Runner::of(&info));
        let r = crate::resolve::resolve(&schema, &app, &game, None, None);
        let incoming: Vec<String> = incoming.iter().map(|s| s.to_string()).collect();
        build(&schema, &r, &info, &incoming, &[], host)
    }

    #[test]
    fn a_game_runs_on_the_card_chosen_for_it() {
        let host = Host {
            cards: vec!["10de:2504".into(), "8086:4680".into()],
            ..Default::default()
        };
        let p = plan_for(&[("gpu", "8086:4680".into())], "", &host);
        assert_eq!(p.env_value("MESA_VK_DEVICE_SELECT"), Some("8086:4680!"));
        assert_eq!(p.env_value("DRI_PRIME"), Some("8086:4680"));
        assert_eq!(p.env_value("__GLX_VENDOR_LIBRARY_NAME"), Some("mesa"));
        let p = plan_for(&[("gpu", "10de:2504".into())], "", &host);
        assert_eq!(p.env_value("__GLX_VENDOR_LIBRARY_NAME"), Some("nvidia"));
        assert_eq!(p.env_value("DRI_PRIME"), None);
        // not chosen, or taken out of the PC: nothing is set
        assert!(others(&plan_for(&[], "", &host)).is_empty());
        let p = plan_for(&[("gpu", "1002:73df".into())], "", &host);
        assert!(others(&p).is_empty() && p.notes.len() == 1);
    }

    /// The variables set, without the one every Windows game gets.
    fn others(p: &Plan) -> Vec<&str> {
        p.env
            .iter()
            .filter(|(k, v)| (k.as_str(), v.as_str()) != ("VKD3D_CONFIG", "descriptor_heap"))
            .map(|(k, _)| k.as_str())
            .collect()
    }

    #[test]
    fn the_descriptor_heap_and_vkd3ds_options_are_one_variable() {
        assert_eq!(vkd3d_config(true, ""), "descriptor_heap");
        assert_eq!(vkd3d_config(false, ""), "no_descriptor_heap");
        assert_eq!(
            vkd3d_config(true, "nodxr, single_queue;nodxr"),
            "descriptor_heap,nodxr,single_queue"
        );
        assert_eq!(
            vkd3d_config(true, "no_descriptor_heap,nodxr"),
            "no_descriptor_heap,nodxr"
        );
        let of = |values: &[(&str, Value)]| {
            plan_for(values, "", &Host::default())
                .env_value("VKD3D_CONFIG")
                .map(str::to_string)
        };
        assert_eq!(
            of(&[("descriptor_heap", false.into())]).as_deref(),
            Some("no_descriptor_heap")
        );
        // your own variable wins
        assert_eq!(
            of(&[("env", "VKD3D_CONFIG=nodxr".into())]).as_deref(),
            Some("nodxr")
        );
    }

    /// Roblox as roblox-launch starts it.
    #[test]
    fn sober_like_roblox_launch() {
        let p = runner_plan(
            "sober",
            &[
                ("mangohud_hidden", true.into()),
                ("obs_capture", true.into()),
                ("mouse", "dpi".into()),
                ("env", "A=1".into()),
                ("run_before", "".into()),
            ],
            &["/bin/sh"],
            &Host {
                game_mouse: true,
                ..Host::default()
            },
        );
        assert_eq!(
            p.argv.join(" "),
            "flatpak run --branch=stable --arch=x86_64 --command=sober --file-forwarding \
             --env=OBS_VKCAPTURE=1 --env=MANGOHUD=1 --filesystem=xdg-config/MangoHud:ro \
             --env=A=1 --env=MANGOHUD_CONFIG=read_cfg,no_display org.vinegarhq.Sober -- @@u @@"
        );
        assert!(p.env.is_empty(), "all inside the sandbox: {:?}", p.env);
        assert!(p.desktop_env && !p.drop_steam_ids);
        assert!(p.mouse.is_some_and(|m| m.start_service));
        // a link Steam passes still reaches Sober
        let p = runner_plan("sober", &[], &["roblox://placeId=1"], &Host::default());
        assert!(p.argv.join(" ").ends_with("-- @@u roblox://placeId=1 @@"));
    }

    /// NIKKE as nikke-launch starts it.
    #[test]
    fn umu_like_nikke_launch() {
        let home = std::path::PathBuf::from("/home/u");
        let p = runner_plan(
            "umu",
            &[
                (
                    "umu_program",
                    "/g/prefix/drive_c/NIKKE/Launcher/nikke_launcher.exe".into(),
                ),
                ("wine_prefix", "/g/prefix".into()),
                (
                    "proton",
                    "~/.local/share/Steam/compatibilitytools.d/DW-Proton Latest".into(),
                ),
                ("umu_game_id", "umu-nikke".into()),
                ("gamescope", false.into()),
                ("mangohud_hidden", true.into()),
                ("obs_capture", true.into()),
                ("run_before", "".into()),
            ],
            &[],
            &Host {
                home: home.clone(),
                ..Host::default()
            },
        );
        assert_eq!(
            p.argv.join(" "),
            "mangohud obs-gamecapture umu-run /g/prefix/drive_c/NIKKE/Launcher/nikke_launcher.exe"
        );
        assert_eq!(p.env_value("GAMEID"), Some("umu-nikke"));
        assert_eq!(p.env_value("WINEPREFIX"), Some("/g/prefix"));
        assert_eq!(
            p.env_value("PROTONPATH"),
            Some("/home/u/.local/share/Steam/compatibilitytools.d/DW-Proton Latest")
        );
        assert_eq!(p.env_value("DXVK_FILTER_DEVICE_NAME"), Some("NVIDIA"));
        assert_eq!(p.cwd.as_deref(), Some("/g/prefix/drive_c/NIKKE/Launcher"));
        assert!(p.desktop_env && p.drop_steam_ids);
    }

    /// Genshin through TwintailLauncher: only the mouse and the GPU check are Ludrift's.
    #[test]
    fn twintail_takes_the_install_and_nothing_else() {
        let p = runner_plan(
            "twintail",
            &[("tt_exit_grace", Value::Int(12)), ("mouse", "dpi".into())],
            &["--install=01a1-ff"],
            &Host {
                game_mouse: true,
                ..Host::default()
            },
        );
        assert_eq!(
            p.argv.join(" "),
            format!("{} --install=01a1-ff", crate::runner::twintail())
        );
        assert!(p.env.is_empty(), "{:?}", p.env);
        let t = p.twintail.expect("Twintail runs it");
        assert_eq!(t.install, "01a1-ff");
        assert_eq!((t.exit_grace, t.game_wait, t.short_run), (12, 180, 60));
        assert!(t.update_check && t.runtime_update && t.mangohud_hidden);
        assert!(p.mouse.is_some());
    }

    /// One of the library's, sent to Twintail for its update: the install is the one it has there.
    #[test]
    fn twintails_own_game_brings_its_install() {
        let install = |store: &str| {
            let info = GameInfo {
                name: "G".into(),
                runner: Some("twintail".into()),
                store: Some(store.into()),
                store_id: Some("01a1-ff".into()),
                ..Default::default()
            };
            // a program is all the command has: Twintail's own
            let p = plan_of(info, &[], &["/bin/sh"], &Host::default());
            p.twintail.unwrap().install
        };
        assert_eq!(install("twintail"), "01a1-ff");

        // started by Twintail itself, it's waited for as the runner's defaults say
        let of = |store: &str, args: &[&str]| {
            let info = GameInfo {
                store: Some(store.into()),
                ..Default::default()
            };
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            TwintailRun::of_library(&info, &args)
        };
        let command = ["/l/app/usr/bin/twintaillauncher", "--install=01a1-ff"];
        let usual = runner_plan("twintail", &[], &command[1..], &Host::default());
        let usual = usual.twintail.unwrap();
        let t = of("twintail", &command).unwrap();
        assert_eq!(t.install, usual.install);
        assert_eq!(
            (t.game_wait, t.exit_grace, t.short_run, t.runtime_update),
            (
                usual.game_wait,
                usual.exit_grace,
                usual.short_run,
                usual.runtime_update
            )
        );
        assert_eq!(of("epic", &command), None);
        assert_eq!(of("twintail", &command[..1]), None);
        assert_eq!(of("twintail", &["/g/GenshinImpact.exe"]), None);
        assert_eq!(install("epic"), "");
    }

    #[test]
    fn render_sizes() {
        assert_eq!(render_size(3440, 1440, 75.0), (2580, 1080));
        assert_eq!(render_size(3440, 1440, 85.0), (2924, 1224));
        assert_eq!(parse_size("3440×1440"), Some((3440, 1440)));
        assert_eq!(parse_size("wide"), None);
    }
}
