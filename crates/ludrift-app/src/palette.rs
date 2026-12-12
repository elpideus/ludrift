//! The command palette (Ctrl+K): one search box over the window's commands and every game.

use crate::data::Library;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, IconName};

gpui_kit::actions!(ludrift, [TogglePalette]);

/// What a palette entry does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Refresh,
    Play(i64),
    GameSettings,
    Settings,
    InstalledOnly,
    FavoritesOnly,
    /// Fold the library column away, or bring it back.
    ToggleColumn,
    /// Select a game.
    Game(i64),
}

pub struct Entry {
    pub cmd: Cmd,
    pub label: String,
    pub icon: Icon,
    pub checked: bool,
    /// More words the search matches.
    pub keywords: Vec<String>,
}

fn entry(cmd: Cmd, label: impl Into<String>, icon: impl Into<Icon>) -> Entry {
    Entry {
        cmd,
        label: label.into(),
        icon: icon.into(),
        checked: false,
        keywords: Vec::new(),
    }
}

/// The commands that make sense now, then every game.
pub fn entries(library: &Library) -> (Vec<Entry>, Vec<Entry>) {
    let mut commands = Vec::new();
    if let Some(g) = library.selected_game() {
        if g.installed {
            let mut play = entry(Cmd::Play(g.id), format!("Play {}", g.name), IconName::Play);
            play.keywords = vec!["launch".into(), "start".into()];
            commands.push(play);
        }
        commands.push(entry(
            Cmd::GameSettings,
            format!("{} settings", g.name),
            IconName::Settings2,
        ));
    }
    let mut refresh = entry(Cmd::Refresh, "Refresh library", IconName::RefreshCw);
    refresh.keywords = vec!["reload".into(), "scan".into()];
    commands.push(refresh);
    let mut installed = entry(Cmd::InstalledOnly, "Installed only", Lucide::HardDrive);
    installed.checked = library.installed_only;
    installed.keywords = vec!["filter".into()];
    commands.push(installed);
    let mut favorites = entry(Cmd::FavoritesOnly, "Favourites only", IconName::Star);
    favorites.checked = library.favorites_only;
    favorites.keywords = vec!["filter".into()];
    commands.push(favorites);
    let column = entry(
        Cmd::ToggleColumn,
        if library.folded {
            "Show library"
        } else {
            "Hide library"
        },
        if library.folded {
            IconName::PanelLeftOpen
        } else {
            IconName::PanelLeftClose
        },
    );
    commands.push(column);
    let mut settings = entry(Cmd::Settings, "Settings", IconName::Settings);
    settings.keywords = vec!["ai".into(), "preferences".into()];
    commands.push(settings);

    let mut games: Vec<Entry> = library
        .games
        .iter()
        .map(|g| entry(Cmd::Game(g.id), g.name.clone(), Lucide::Gamepad2))
        .collect();
    games.sort_by_key(|e| e.label.to_lowercase());
    (commands, games)
}
