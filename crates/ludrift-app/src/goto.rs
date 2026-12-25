//! One click to what a message asks for: "Give a SteamGridDB key in Settings first." comes with a
//! button that opens Settings on that setting (shown, and lit for a moment). Anything in the window
//! can ask ([`open`]); the shell does it.

use crate::controls;
use crate::i18n::t;
use crate::prefs_panel::Tab;
use crate::shell::Shell;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{App, Global, WeakEntity, Window};

/// A place in Settings, or the launcher setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goto {
    /// Settings → Library → Pictures: the SteamGridDB key.
    SteamGridDb,
    /// Settings → Stores: the launchers and their sign-ins.
    Stores,
    /// The launcher setup (install, sign in, move games in).
    Setup,
    /// Settings → Compatibility: the Proton builds.
    Compatibility,
    /// Settings → Downloads: the speed, the hours, the folder.
    Downloads,
    /// Settings → AI.
    Ai,
}

impl Goto {
    /// Its tab and the heading of its group of settings (`None`: the setup, not Settings).
    pub fn place(self) -> Option<(Tab, &'static str)> {
        Some(match self {
            Goto::SteamGridDb => (Tab::Library, "more-settings-pictures-title"),
            Goto::Stores => (Tab::Stores, "prefs-panel-launchers"),
            Goto::Compatibility => (Tab::Compatibility, "prefs-panel-compatibility"),
            Goto::Downloads => (Tab::Downloads, "prefs-panel-downloads"),
            Goto::Ai => (Tab::Ai, "prefs-panel-ai"),
            Goto::Setup => return None,
        })
    }

    pub fn icon(self) -> Icon {
        use gpui_kit::assets::IconName;
        Icon::new(match self {
            Goto::Stores => IconName::LogIn,
            _ => IconName::Settings,
        })
    }

    /// The button's words.
    pub fn label(self) -> &'static str {
        t(match self {
            Goto::SteamGridDb => "goto-steamgriddb",
            Goto::Stores => "goto-stores",
            Goto::Setup => "goto-setup",
            Goto::Compatibility => "goto-compatibility",
            Goto::Downloads => "goto-downloads",
            Goto::Ai => "goto-ai",
        })
    }
}

/// The place a message from the engine asks to go, when it asks for a setting or a sign-in.
pub fn fix_for(message: &str) -> Option<Goto> {
    let m = message.to_lowercase();
    if m.contains("steamgriddb key") {
        Some(Goto::SteamGridDb)
    } else if m.contains("isn't set up") {
        Some(Goto::Setup)
    } else if m.contains("sign-in needed")
        || m.contains("not signed in")
        || m.contains("sign in to")
    {
        Some(Goto::Stores)
    } else if m.contains("no proton build") {
        Some(Goto::Compatibility)
    } else if m.contains("ai access") {
        Some(Goto::Ai)
    } else {
        None
    }
}

/// The window's shell, which opens Settings.
struct Opener(WeakEntity<Shell>);
impl Global for Opener {}

/// Lets [`open`] reach the shell (once, as it starts).
pub fn init(shell: WeakEntity<Shell>, cx: &mut App) {
    cx.set_global(Opener(shell));
}

/// The window's shell, for anything that opens something over it.
pub fn shell(cx: &App) -> Option<WeakEntity<Shell>> {
    cx.try_global::<Opener>().map(|o| o.0.clone())
}

/// Opens Settings on a place (closing a dialog that asked).
pub fn open(to: Goto, window: &mut Window, cx: &mut App) {
    let Some(shell) = cx.try_global::<Opener>().map(|o| o.0.clone()) else {
        return;
    };
    shell
        .update(cx, |s, cx| s.open_setting(to, window, cx))
        .ok();
}

/// A small button that goes there.
pub fn button(id: impl Into<gpui_kit::ElementId>, to: Goto) -> Button {
    controls::button(id)
        .small()
        .outline()
        .icon(to.icon())
        .label(to.label())
        .on_click(move |_, window, cx| open(to, window, cx))
}

/// The button a message asks for, when it asks for a setting.
pub fn fix_button(id: impl Into<gpui_kit::ElementId>, message: &str) -> Option<Button> {
    fix_for(message).map(|to| button(id, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_lead_to_their_settings() {
        assert_eq!(
            fix_for("Give a SteamGridDB key in Settings first."),
            Some(Goto::SteamGridDb)
        );
        assert_eq!(fix_for("Epic Games sign-in needed"), Some(Goto::Stores));
        assert_eq!(fix_for("Not signed in to Steam."), Some(Goto::Stores));
        assert_eq!(
            fix_for("Ludrift's Steam isn't set up: install it and sign in (setup)"),
            Some(Goto::Setup)
        );
        assert_eq!(
            fix_for("There's no Proton build yet."),
            Some(Goto::Compatibility)
        );
        assert_eq!(fix_for("The disk is full."), None);
    }
}
