//! The window's own preferences, apart from the engine's: how much it moves, and its language.
//! `~/.config/ludrift/window.toml`, editable by hand.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// How much the window moves: dialogs and menus that slide in, loading shimmers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// As the desktop asks (its "reduce animations" setting, through the XDG settings portal).
    #[default]
    Desktop,
    /// Things appear at once.
    Less,
    /// Always moving, whatever the desktop asks.
    Full,
}

/// The window's preferences file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub motion: Motion,
    /// Covers and lines closer together, smaller.
    pub compact: bool,
    /// How the library column shows games.
    pub library: LibraryView,
    /// The pictures shown to choose from: still or animated, and the kinds left out from the start.
    pub pictures: crate::picture_filters::Tastes,
    /// Where the windows over the page (Settings, Downloads…) were put, and their sizes.
    pub windows: std::collections::BTreeMap<String, crate::float::Place>,
}

/// How the library column shows games: kept between starts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryView {
    pub group: crate::data::Group,
    pub sort: crate::data::Sort,
    /// Which way it's sorted; none: the way that order starts in.
    pub way: Option<crate::sift::Way>,
    pub layout: crate::data::Layout,
    /// Names under the covers.
    pub names: bool,
    /// The column's share of the page's width (the window less the rail), dragged by its edge.
    pub share: f64,
}

impl Default for LibraryView {
    fn default() -> Self {
        LibraryView {
            group: crate::data::Group::Installed,
            sort: crate::data::Sort::Name,
            way: None,
            layout: crate::data::Layout::Covers,
            names: true,
            share: LibraryView::rounded(crate::theme::LIBRARY_SHARE),
        }
    }
}

impl LibraryView {
    pub fn way(&self) -> crate::sift::Way {
        self.way.unwrap_or(self.sort.natural())
    }

    /// The column's share, when the file's makes sense (it's editable by hand).
    pub fn share(&self) -> f32 {
        match self.share {
            s if (0.05..=0.95).contains(&s) => s as f32,
            _ => crate::theme::LIBRARY_SHARE,
        }
    }

    /// A share as the file keeps it: a few digits are enough.
    pub fn rounded(share: f32) -> f64 {
        (f64::from(share) * 10_000.).round() / 10_000.
    }
}

fn path() -> PathBuf {
    ludrift_core::dirs::config().join("window.toml")
}

impl Looks {
    /// The saved preferences; a missing or broken file gives the defaults.
    pub fn load() -> Looks {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let file = path();
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// The desktop asks for less motion.
static DESKTOP_LESS: AtomicBool = AtomicBool::new(false);
/// The choice in use: 0 desktop, 1 less, 2 full.
static CHOSEN: AtomicU8 = AtomicU8::new(0);

/// Whether the window moves less, for this choice and what the desktop asks.
pub fn less(motion: Motion, desktop_less: bool) -> bool {
    match motion {
        Motion::Desktop => desktop_less,
        Motion::Less => true,
        Motion::Full => false,
    }
}

/// The choice in use.
pub fn motion() -> Motion {
    match CHOSEN.load(Ordering::Relaxed) {
        1 => Motion::Less,
        2 => Motion::Full,
        _ => Motion::Desktop,
    }
}

/// Uses a choice (and saves it with `save`), for every window of the program.
pub fn set_motion(motion: Motion, save: bool, cx: &mut gpui_kit::App) -> Result<(), String> {
    CHOSEN.store(motion as u8, Ordering::Relaxed);
    cx.set_reduce_motion(less(motion, DESKTOP_LESS.load(Ordering::Relaxed)));
    if save {
        let mut looks = Looks::load();
        looks.motion = motion;
        looks.save()?;
    }
    Ok(())
}

/// Uses the compact density (or the comfortable one) and saves it.
pub fn set_compact(compact: bool, cx: &mut gpui_kit::App) -> Result<(), String> {
    crate::theme::set_dense(compact);
    cx.refresh_windows();
    let mut looks = Looks::load();
    looks.compact = compact;
    looks.save()
}

/// Takes the saved choice, and follows the desktop's setting through the XDG settings portal (KDE
/// and GNOME both tell it). Without a portal, the desktop asks for nothing.
pub fn follow(cx: &mut gpui_kit::App) {
    use futures::StreamExt as _;
    let looks = Looks::load();
    crate::theme::set_dense(looks.compact);
    let _ = set_motion(looks.motion, false, cx);
    let take = |m: ashpd::desktop::settings::ReducedMotion, cx: &mut gpui_kit::App| {
        let less = m == ashpd::desktop::settings::ReducedMotion::ReducedMotion;
        DESKTOP_LESS.store(less, Ordering::Relaxed);
        let _ = set_motion(motion(), false, cx);
    };
    cx.spawn(async move |cx| {
        let settings = ashpd::desktop::settings::Settings::new().await.ok()?;
        if let Ok(m) = settings.reduced_motion().await {
            cx.update(|cx| take(m, cx));
        }
        let mut changes = settings.receive_reduced_motion_changed().await.ok()?;
        while let Some(m) = changes.next().await {
            cx.update(|cx| take(m, cx));
        }
        Some(())
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_decides_unless_the_user_did() {
        assert!(less(Motion::Desktop, true));
        assert!(!less(Motion::Desktop, false));
        assert!(less(Motion::Less, false));
        assert!(!less(Motion::Full, true));
        let text = toml::to_string(&Looks {
            motion: Motion::Less,
            compact: false,
            library: LibraryView::default(),
            pictures: Default::default(),
            windows: Default::default(),
        })
        .unwrap();
        assert!(
            text.starts_with("motion = \"less\"\ncompact = false\n"),
            "{text}"
        );
        assert!(text.contains("group = \"installed\""), "{text}");
        let back: Looks = toml::from_str(&text).unwrap();
        assert_eq!(back.library, LibraryView::default());
        assert_eq!(toml::from_str::<Looks>("").unwrap(), Looks::default());
        assert!(text.contains("[pictures]\nmoving = \"still\""), "{text}");
        // a file from before the order had a way: the one it starts in
        let view = |t: &str| toml::from_str::<Looks>(t).unwrap().library;
        let old = view("[library]\nsort = \"playtime\"");
        assert_eq!(old.way(), crate::sift::Way::Down);
        let turned = view("[library]\nsort = \"playtime\"\nway = \"up\"");
        assert_eq!(turned.way(), crate::sift::Way::Up);
        // the column's share, as dragged; one edited to nonsense is the usual one
        assert!(text.contains("share = 0.26\n"), "{text}");
        assert_eq!(LibraryView::rounded(0.333_333_34), 0.3333);
        let share = |t: &str| toml::from_str::<Looks>(t).unwrap().library.share();
        // a window's place comes back; what's left out is as the first time
        let kept = "[windows.settings]\nwidth = 900.0\nheight = 600.0\nx = -0.5\n";
        let kept: Looks = toml::from_str(kept).unwrap();
        assert_eq!(kept.windows["settings"].x, -0.5);
        assert!(!kept.windows["settings"].maximized);
        let again = toml::to_string(&kept).unwrap();
        assert_eq!(toml::from_str::<Looks>(&again).unwrap(), kept);
        assert_eq!(share("[library]\nshare = 0.4"), 0.4);
        assert_eq!(share("[library]\nshare = 7.0"), crate::theme::LIBRARY_SHARE);
        assert_eq!(
            share("[library]\nnames = false"),
            crate::theme::LIBRARY_SHARE
        );
        assert_eq!(
            toml::from_str::<Looks>("motion = \"full\"\nother = 1")
                .unwrap()
                .motion,
            Motion::Full
        );
    }
}
