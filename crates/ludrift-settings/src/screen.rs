//! The screens that are on and their current modes, asked from the Wayland compositor (KDE, GNOME,
//! Hyprland, Sway, … all answer the same way). It takes a few milliseconds, and nothing keeps running.
//! Used for what depends on the screen: Gamescope's output size and refresh rate ("the screen's").
//! Of several, that's the desktop's primary one where it tells (KDE, GNOME), else the largest.
//!
//! [`look`] also finds out what each screen can do (a variable refresh rate, HDR, its other rates) and
//! what the desktop uses of it, for a game's settings page. Each desktop tells in its own way, no
//! program is started for it, and what nobody tells stays unknown: None is never "no".
//!
//! - KDE: `kde_output_device_v2` ([`wayland`])
//! - Sway, Hyprland and others made with wlroots' protocols: `zwlr_output_manager_v1` ([`wayland`]);
//!   Hyprland's own socket for the setting that protocol doesn't tell ([`hyprland`])
//! - GNOME: Mutter's DisplayConfig, over D-Bus ([`gnome`])
//! - any of them: the kernel's `vrr_capable`, which every driver sets, NVIDIA's too ([`kernel`])
//!
//! LUDRIFT_SCREENS="3440x1440@165,1920x1080@60" replaces the answer (tests, trying things out). After a
//! size and rate: `/240` for the highest rate it has, then `+vrr` (`+vrr-off`: the desktop has it off,
//! `+no-vrr`: it has none) and `+hdr` (`+hdr-off`, `+no-hdr`) alike, and `+primary`.

use serde::Serialize;
use std::time::Duration;

mod gnome;
mod hyprland;
mod kernel;
mod wayland;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Screen {
    pub name: String,
    pub description: String,
    pub width: u32,
    pub height: u32,
    /// Hz, rounded
    pub refresh: u32,
    /// the desktop's primary screen, of several (none is where the desktop doesn't tell)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
    /// the rates it has at this size, highest first (empty: not known, as all below unless `look`ed at)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rates: Vec<u32>,
    /// it can wait for each frame (G-Sync, G-Sync Compatible, FreeSync, Adaptive-Sync)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vrr: Option<bool>,
    /// the desktop lets it, for a game that fills the screen at least
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vrr_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr_on: Option<bool>,
}

impl Screen {
    pub fn mode(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }
}

/// The screen a game is taken to fill: the desktop's primary one, else the largest.
pub fn main(screens: &[Screen]) -> Option<&Screen> {
    screens
        .iter()
        .max_by_key(|s| (s.primary, u64::from(s.width) * u64::from(s.height)))
}

/// The screens, or none when no compositor answers within half a second.
pub fn screens() -> Vec<Screen> {
    if let Ok(fake) = std::env::var("LUDRIFT_SCREENS") {
        return parse_fake(&fake);
    }
    in_time(|| ask().0)
}

/// The screens, with what each can do and what the desktop uses of it.
pub fn look() -> Vec<Screen> {
    if let Ok(fake) = std::env::var("LUDRIFT_SCREENS") {
        return parse_fake(&fake);
    }
    in_time(|| {
        let (mut screens, told) = ask();
        for s in &mut screens {
            if let Some(more) = told.iter().find(|m| m.name == s.name) {
                more.fill(s);
            }
            // off, says the protocol: also where the desktop turns it on for a game that fills the
            // screen (Hyprland, niri, COSMIC). Only Sway has no such setting.
            if !["kde", "gnome", "sway"].into_iter().any(desktop) && s.vrr_on == Some(false) {
                s.vrr_on = hyprland::vrr().then_some(true);
            }
            if s.vrr.is_none() {
                s.vrr = kernel::vrr_capable(&s.name);
            }
            // a screen without it can't have it on
            if s.vrr == Some(false) {
                s.vrr_on = Some(false);
            }
        }
        screens
    })
}

/// The desktop is this one, by its name in lower case.
fn desktop(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains(name))
}

/// The screens, the primary one marked, and what the desktop tells of each.
fn ask() -> (Vec<Screen>, Vec<More>) {
    let (mut screens, mut told) = wayland::ask().unwrap_or_default();
    // GNOME answers none of Wayland's; nothing else has its service
    if told.is_empty() && desktop("gnome") {
        told = gnome::ask().unwrap_or_default();
    }
    mark_primary(&mut screens, &told);
    (screens, told)
}

/// Of several screens that are on, the first in the desktop's order is its primary one.
fn mark_primary(screens: &mut [Screen], told: &[More]) {
    if screens.len() < 2 {
        return;
    }
    let order = |s: &Screen| told.iter().find(|m| m.name == s.name)?.order;
    let first = screens.iter().filter_map(order).min();
    if let Some(s) = screens
        .iter_mut()
        .find(|s| first.is_some() && order(s) == first)
    {
        s.primary = true;
    }
}

/// What `ask` finds, or nothing when it takes longer than half a second.
fn in_time(ask: impl FnOnce() -> Vec<Screen> + Send + 'static) -> Vec<Screen> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ask());
    });
    rx.recv_timeout(Duration::from_millis(500))
        .unwrap_or_default()
}

/// What a desktop tells of one screen, besides what every one does.
#[derive(Clone, Debug, Default, PartialEq)]
struct More {
    name: String,
    /// width, height, thousandths of a Hz
    modes: Vec<(i32, i32, i32)>,
    /// where it comes among the desktop's screens, its primary one first (the numbers can start
    /// anywhere, and a screen that is off has one too)
    order: Option<u32>,
    vrr: Option<bool>,
    vrr_on: Option<bool>,
    hdr: Option<bool>,
    hdr_on: Option<bool>,
}

impl More {
    fn fill(&self, s: &mut Screen) {
        s.rates = self
            .modes
            .iter()
            .filter(|(w, h, _)| (*w as u32, *h as u32) == (s.width, s.height))
            .map(|(_, _, mhz)| hz(*mhz))
            .collect();
        s.rates.sort_unstable_by(|a, b| b.cmp(a));
        s.rates.dedup();
        (s.vrr, s.vrr_on) = (self.vrr, self.vrr_on);
        (s.hdr, s.hdr_on) = (self.hdr, self.hdr_on);
    }
}

fn hz(thousandths: i32) -> u32 {
    ((thousandths + 500) / 1000).max(0) as u32
}

pub(crate) fn parse_fake(text: &str) -> Vec<Screen> {
    text.split(',')
        .filter_map(|s| {
            let mut parts = s.trim().split('+');
            let mode = parts.next()?;
            let (size, rates) = mode.split_once('@').unwrap_or((mode, "60"));
            let (w, h) = crate::plan::parse_size(size)?;
            let (now, best) = rates.split_once('/').unwrap_or((rates, ""));
            let refresh = now.parse().unwrap_or(60);
            let mut screen = Screen {
                name: "test".into(),
                width: w,
                height: h,
                refresh,
                rates: best.parse().map(|b| vec![b, refresh]).unwrap_or_default(),
                ..Default::default()
            };
            for word in parts {
                let (can, on) = match word {
                    w if w.starts_with("no-") => (Some(false), Some(false)),
                    w if w.ends_with("-off") => (Some(true), Some(false)),
                    _ => (Some(true), Some(true)),
                };
                if word == "primary" {
                    screen.primary = true;
                } else if word.contains("vrr") {
                    (screen.vrr, screen.vrr_on) = (can, on);
                } else if word.contains("hdr") {
                    (screen.hdr, screen.hdr_on) = (can, on);
                }
            }
            Some(screen)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_screens() {
        let s = parse_fake("3440x1440@165, 1920x1080");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].mode(), "3440x1440");
        assert_eq!(s[0].refresh, 165);
        assert_eq!((s[0].vrr, s[0].hdr_on), (None, None), "nobody told");
        assert_eq!(s[1].refresh, 60);
        let s = parse_fake("2560x1440@60/165+vrr-off+hdr,1920x1080@60+no-vrr");
        assert_eq!((s[0].refresh, &s[0].rates[..]), (60, &[165, 60][..]));
        assert_eq!((s[0].vrr, s[0].vrr_on), (Some(true), Some(false)));
        assert_eq!((s[0].hdr, s[0].hdr_on), (Some(true), Some(true)));
        assert_eq!((s[1].vrr, s[1].vrr_on), (Some(false), Some(false)));
        assert_eq!(main(&s).unwrap().refresh, 60);
    }

    #[test]
    fn the_primary_screen_comes_before_the_largest() {
        let told = |name: &str, order| More {
            name: name.into(),
            order,
            ..Default::default()
        };
        let two = || {
            let mut s = parse_fake("3840x2160@60,2560x1440@165");
            (s[0].name, s[1].name) = ("HDMI-1".into(), "DP-1".into());
            s
        };
        // the one that is off has the first number: it isn't among the screens
        let kde = [
            told("DP-3", Some(1)),
            told("HDMI-1", Some(3)),
            told("DP-1", Some(2)),
        ];
        let mut s = two();
        mark_primary(&mut s, &kde);
        assert_eq!(main(&s).unwrap().name, "DP-1");
        assert!(!s[0].primary);
        // a desktop that doesn't tell: the largest
        let mut s = two();
        mark_primary(&mut s, &[told("HDMI-1", None), told("DP-1", None)]);
        assert_eq!(main(&s).unwrap().name, "HDMI-1");
        assert!(!s.iter().any(|s| s.primary));
        let s = parse_fake("3840x2160@60,2560x1440@165+vrr+primary");
        assert_eq!(main(&s).unwrap().refresh, 165);
    }

    #[test]
    fn a_screens_rates_are_those_at_its_size() {
        let more = More {
            modes: vec![
                (3440, 1440, 59970),
                (3440, 1440, 164999),
                (1920, 1080, 239760),
                (3440, 1440, 60000),
            ],
            vrr: Some(true),
            ..Default::default()
        };
        let mut s = Screen {
            width: 3440,
            height: 1440,
            ..Default::default()
        };
        more.fill(&mut s);
        assert_eq!(s.rates, [165, 60]);
        assert_eq!((s.vrr, s.vrr_on), (Some(true), None));
    }
}
