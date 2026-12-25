//! Colours and sizes, in one place. Dark or light, following the desktop (through the XDG settings
//! portal, like the accent colour), or as `LUDRIFT_THEME=dark|light` says.

use gpui_kit::{Rgba, SharedString, rgb};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

/// The desktop's interface font: whatever fontconfig gives for `sans-serif` (Noto Sans on KDE,
/// Cantarell or Adwaita Sans on GNOME…). gpui's own default (".SystemUIFont") isn't a real font on
/// Linux: text then falls back to a font without its bold weights.
pub fn ui_font() -> SharedString {
    static FONT: OnceLock<SharedString> = OnceLock::new();
    FONT.get_or_init(|| font_for("sans-serif", "Noto Sans"))
        .clone()
}

/// The desktop's monospaced font (commands, action names, values): fontconfig's `monospace`.
pub fn mono_font() -> SharedString {
    static FONT: OnceLock<SharedString> = OnceLock::new();
    FONT.get_or_init(|| font_for("monospace", "Noto Sans Mono"))
        .clone()
}

/// The font family fontconfig picks for a generic name.
fn font_for(generic: &str, fallback: &str) -> SharedString {
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", generic])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
        .into()
}

// Colours: neutral, Fluent-style greys in layers (Windows 11: ground, then islands, then cards, then
// controls), dark or light as the desktop asks, with the desktop's accent colour (mint when it has
// none). The dark set matches the desktop palette Ludrift is developed on ("Elpideus Dark"); both
// sets are the brand kit's (branding/kit/colors), checked for WCAG AA contrast there.

static LIGHT: AtomicBool = AtomicBool::new(false);
/// The desktop's accent as 0xRRGGBB, or NO_ACCENT.
static SYSTEM_ACCENT: AtomicU32 = AtomicU32::new(NO_ACCENT);
const NO_ACCENT: u32 = u32::MAX;
/// Ludrift's own accent, when the desktop has none (branding/kit/colors): mint on dark, deep mint
/// on light.
const MINT: u32 = 0x8fd9a8;
const DEEP_MINT: u32 = 0x267046;

/// Dark or light set by hand (`LUDRIFT_THEME`, tests): 0 follows the desktop, 1 dark, 2 light.
static FORCED: AtomicU8 = AtomicU8::new(0);

/// Sets dark or light by hand (`Some(true)`: light), or follows the desktop again (`None`).
pub fn force(light: Option<bool>) {
    FORCED.store(
        match light {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        },
        Ordering::Relaxed,
    );
    if let Some(light) = light {
        set_light(light);
    }
}

/// Reads `LUDRIFT_THEME` (dark, light, or anything else to follow the desktop).
pub fn force_from_env() {
    match std::env::var("LUDRIFT_THEME").as_deref() {
        Ok("dark") => force(Some(false)),
        Ok("light") => force(Some(true)),
        _ => force(None),
    }
}

/// Takes the window's appearance (the desktop's dark or light) unless it's set by hand. `true`
/// when the colours changed: then call [`apply`].
pub fn follow_window(appearance: gpui_kit::WindowAppearance) -> bool {
    if FORCED.load(Ordering::Relaxed) != 0 {
        return false;
    }
    let light = matches!(
        appearance,
        gpui_kit::WindowAppearance::Light | gpui_kit::WindowAppearance::VibrantLight
    );
    let changed = light != is_light();
    set_light(light);
    changed
}

/// Follows the desktop's accent colour through the XDG settings portal (KDE and GNOME both set it).
/// Without a portal, or an accent, Ludrift keeps mint.
pub fn follow_accent(cx: &mut gpui_kit::App) {
    use futures::StreamExt as _;
    let to_rgb = |c: ashpd::desktop::Color| -> Option<u32> {
        let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let (r, g, b) = (c.red(), c.green(), c.blue());
        // the portal sends out-of-range values for "no accent"
        if [r, g, b].iter().any(|v| !(0.0..=1.0).contains(v)) {
            return None;
        }
        Some(ch(r) << 16 | ch(g) << 8 | ch(b))
    };
    cx.spawn(async move |cx| {
        let settings = ashpd::desktop::settings::Settings::new().await.ok()?;
        if let Ok(c) = settings.accent_color().await {
            set_system_accent(to_rgb(c));
            cx.update(apply);
        }
        let mut changes = settings.receive_accent_color_changed().await.ok()?;
        while let Some(c) = changes.next().await {
            set_system_accent(to_rgb(c));
            cx.update(apply);
        }
        Some(())
    })
    .detach();
}

/// Whether the light colours are in use.
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// Picks the light or dark colours. Call [`apply`] afterwards.
pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

/// Uses the desktop's accent colour (`None`: Ludrift's mint). Call [`apply`] afterwards.
pub fn set_system_accent(rgb: Option<u32>) {
    SYSTEM_ACCENT.store(rgb.unwrap_or(NO_ACCENT), Ordering::Relaxed);
}

fn pick(dark: u32, light: u32) -> Rgba {
    rgb(if is_light() { light } else { dark })
}

/// The window's background, behind the islands (Fluent: the base layer).
pub fn ground() -> Rgba {
    pick(0x0e0e0e, 0xeeeeee)
}

/// An island: the rail, the library column, a page.
pub fn island() -> Rgba {
    pick(0x171717, 0xf6f6f6)
}

/// A card on an island: the Play bar, the bento cards.
pub fn card() -> Rgba {
    pick(0x1c1c1c, 0xfbfbfb)
}

/// Controls: the search box, buttons, inputs.
pub fn control() -> Rgba {
    pick(0x252525, 0xffffff)
}

/// The shapes that stand for what loads: seen on islands and cards alike.
pub fn bone() -> Rgba {
    pick(0x272727, 0xe6e6e6)
}

/// Hover on islands, cards and controls.
pub fn hover() -> Rgba {
    pick(0x2c2c2c, 0xefefef)
}

/// Floating panels and popups (Fluent: a flyout).
pub fn flyout() -> Rgba {
    pick(0x121212, 0xfafafa)
}

/// 1 px edges: around cards and floating panels.
pub fn edge() -> Rgba {
    pick(0x2e2e2e, 0xd4d4d4)
}

pub fn text() -> Rgba {
    pick(0xebebeb, 0x1b1b1b)
}

/// Text that is read, not looked at first: a description, a value beside a bright title.
pub fn text_soft() -> Rgba {
    pick(0xc9c9c9, 0x3a3a3a)
}

/// Secondary text: labels, hints.
pub fn text_dim() -> Rgba {
    pick(0xa0a0a0, 0x5c5c5c)
}

/// Something to watch: "Might struggle".
pub fn warning() -> Rgba {
    pick(0xe0a84a, 0x9a6200)
}

/// Something that won't work: "Won't work".
pub fn danger() -> Rgba {
    pick(0xec7a72, 0xb3261e)
}

/// Relative luminance (WCAG) of a 0xRRGGBB colour.
fn luminance(c: u32) -> f32 {
    let lin = |v: u32| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c >> 16 & 0xff) + 0.7152 * lin(c >> 8 & 0xff) + 0.0722 * lin(c & 0xff)
}

/// Mixes a colour towards another: `t` 0 keeps it, 1 gives `to`.
fn mix(c: u32, to: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let a = (c >> shift & 0xff) as f32;
        let b = (to >> shift & 0xff) as f32;
        ((a + (b - a) * t).round() as u32) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// The accent as 0xRRGGBB, made readable on the current colours: lightened on dark, darkened on
/// light, as far as needed for text in it to stand out.
fn accent_rgb() -> u32 {
    let base = match SYSTEM_ACCENT.load(Ordering::Relaxed) {
        NO_ACCENT if is_light() => DEEP_MINT,
        NO_ACCENT => MINT,
        c => c,
    };
    let mut c = base;
    for _ in 0..10 {
        let l = luminance(c);
        let ok = if is_light() { l <= 0.2 } else { l >= 0.35 };
        if ok {
            break;
        }
        c = mix(c, if is_light() { 0x000000 } else { 0xffffff }, 0.15);
    }
    c
}

/// The accent colour: the desktop's, else mint.
pub fn accent() -> Rgba {
    rgb(accent_rgb())
}

/// The accent, hovered.
pub fn accent_hover() -> Rgba {
    rgb(mix(
        accent_rgb(),
        if is_light() { 0x000000 } else { 0xffffff },
        0.12,
    ))
}

/// The accent, pressed.
pub fn accent_active() -> Rgba {
    rgb(mix(
        accent_rgb(),
        if is_light() { 0xffffff } else { 0x000000 },
        0.12,
    ))
}

/// Text on the accent colour: near-black on a light accent, white on a dark one.
pub fn on_accent() -> Rgba {
    let c = accent_rgb();
    if luminance(c) > 0.3 {
        rgb(mix(c, 0x000000, 0.85))
    } else {
        rgb(0xffffff)
    }
}

/// Selected text's background.
fn selection() -> Rgba {
    rgb(mix(
        accent_rgb(),
        if is_light() { 0xffffff } else { 0x000000 },
        0.65,
    ))
}

/// Applies Ludrift's colours and font to GPUI Kit's components (inputs, buttons, menus, lists):
/// dark mode first, then the palette above on top of it.
pub fn apply(cx: &mut gpui_kit::App) {
    use gpui_kit::component::{Theme, ThemeMode};
    let c = |rgba: Rgba| -> gpui_kit::Hsla { rgba.into() };
    Theme::change(
        if is_light() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        },
        None,
        cx,
    );
    Theme::update(cx, |t| {
        t.background = c(ground());
        t.foreground = c(text());
        t.border = c(edge());
        t.input = c(edge());
        t.primary = c(accent());
        t.primary_hover = c(accent_hover());
        t.primary_active = c(accent_active());
        t.primary_foreground = c(on_accent());
        // buttons have their own colours, apart from the ones above
        t.button_primary = c(accent());
        t.button_primary_hover = c(accent_hover());
        t.button_primary_active = c(accent_active());
        t.button_primary_foreground = c(on_accent());
        t.button = c(control());
        t.button_hover = c(hover());
        t.button_active = c(hover());
        t.button_foreground = c(text());
        t.button_secondary = c(control());
        t.button_secondary_hover = c(hover());
        t.button_secondary_active = c(hover());
        t.button_secondary_foreground = c(text());
        // a switch that's off: a plain track (on, it takes the accent)
        t.switch = c(if is_light() { rgb(0xc8c8c8) } else { hover() });
        t.switch_thumb = c(if is_light() { card() } else { text() });
        t.slider_bar = c(accent());
        t.slider_thumb = c(card());
        t.progress_bar = c(accent());
        t.link = c(accent());
        t.scrollbar_thumb = c(edge());
        t.scrollbar_thumb_hover = c(text_dim());
        t.secondary = c(control());
        t.secondary_hover = c(hover());
        t.secondary_active = c(hover());
        t.secondary_foreground = c(text());
        t.accent = c(hover());
        t.accent_foreground = c(text());
        t.muted = c(control());
        t.muted_foreground = c(text_dim());
        t.popover = c(flyout());
        t.popover_foreground = c(text());
        // `t.list` alone is the theme's list *settings*: the colour is on `colors`
        t.colors.list = c(island());
        t.list_even = c(island());
        t.list_head = c(card());
        t.list_hover = c(hover());
        t.list_active = c(control());
        t.list_active_border = c(accent());
        t.ring = c(accent());
        t.selection = c(selection());
        t.caret = c(accent());
        t.font_family = ui_font();
        t.mono_font_family = mono_font();
    });
}

/// The rail's width.
pub const RAIL_WIDTH: f32 = 84.;
/// The library column's share of the page (the window less the rail), until the user drags its edge:
/// five covers to a row in a big window, fewer in a smaller one.
pub const LIBRARY_SHARE: f32 = 0.26;
/// The narrowest it can be, in logical pixels.
pub const LIBRARY_MIN: f32 = 240.;
/// Covers and lines closer together, smaller (the Compact density).
static DENSE: AtomicBool = AtomicBool::new(false);

/// Uses the compact density, or the comfortable one.
pub fn set_dense(dense: bool) {
    DENSE.store(dense, Ordering::Relaxed);
}

pub fn is_dense() -> bool {
    DENSE.load(Ordering::Relaxed)
}

/// About how wide a cover in the library column is: a row's covers grow or shrink a little from it,
/// to fill the row ([`cover_width`]).
fn cover_w() -> f32 {
    if is_dense() { 72. } else { 92. }
}

/// The space between covers.
pub fn cover_gap() -> f32 {
    if is_dense() { 8. } else { 12. }
}

/// How many covers a row of this width holds (at least one).
pub fn covers_per_row(width: f32) -> usize {
    (((width + cover_gap()) / (cover_w() + cover_gap())).round() as usize).max(1)
}

/// How wide each of a row's `count` covers is, so they fill its `width`. Their height is half as
/// much again (2:3, Steam's capsule shape).
pub fn cover_width(width: f32, count: usize) -> f32 {
    let gaps = cover_gap() * count.saturating_sub(1) as f32;
    ((width - gaps) / count.max(1) as f32).floor().max(1.)
}
