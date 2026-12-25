//! The command palette (Ctrl+K): one search box over the window's commands and every game.

use crate::data::Library;
use crate::finding::Filter;
use crate::i18n::{t, tf};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, IconName};

gpui_kit::actions!(ludrift, [TogglePalette]);

/// What a palette entry does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Refresh,
    Play(i64),
    /// The game's settings, at one of their tabs.
    GameSettings(&'static str),
    /// Add your own game.
    AddGame,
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

/// More words the search matches, from a message that lists them with spaces between.
fn keywords(words: &str) -> Vec<String> {
    words.split_whitespace().map(str::to_string).collect()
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
            let mut play = entry(
                Cmd::Play(g.id),
                tf("palette-play", &[("game", g.name.as_str().into())]),
                IconName::Play,
            );
            play.keywords = keywords(t("palette-play-keywords"));
            commands.push(play);
        }
        // its settings, and the tabs that aren't about how it runs
        let game = || [("game", g.name.as_str().into())];
        let mut settings = entry(
            Cmd::GameSettings("general"),
            tf("palette-game-settings", &game()),
            IconName::Settings2,
        );
        settings.keywords = keywords(t("palette-game-settings-keywords"));
        commands.push(settings);
        let mut pictures = entry(
            Cmd::GameSettings("pictures"),
            tf("palette-game-pictures", &game()),
            Lucide::Image,
        );
        pictures.keywords = keywords(t("palette-game-pictures-keywords"));
        commands.push(pictures);
        if g.installed {
            let mut files = entry(
                Cmd::GameSettings("files"),
                tf("palette-game-files", &game()),
                Lucide::HardDrive,
            );
            files.keywords = keywords(t("palette-game-files-keywords"));
            commands.push(files);
        }
    }
    let mut add = entry(Cmd::AddGame, t("palette-add-game"), IconName::Plus);
    add.keywords = keywords(t("palette-add-game-keywords"));
    commands.push(add);
    let mut refresh = entry(Cmd::Refresh, t("palette-refresh"), IconName::RefreshCw);
    refresh.keywords = keywords(t("palette-refresh-keywords"));
    commands.push(refresh);
    let mut installed = entry(
        Cmd::InstalledOnly,
        t("palette-installed-only"),
        Lucide::HardDrive,
    );
    installed.checked = library.filters.has(&Filter::Installed);
    installed.keywords = keywords(t("palette-filter-keywords"));
    commands.push(installed);
    let mut favorites = entry(
        Cmd::FavoritesOnly,
        t("palette-favourites-only"),
        IconName::Star,
    );
    favorites.checked = library.filters.has(&Filter::Favourite);
    favorites.keywords = keywords(t("palette-filter-keywords"));
    commands.push(favorites);
    let column = entry(
        Cmd::ToggleColumn,
        if library.folded {
            t("palette-show-library")
        } else {
            t("palette-hide-library")
        },
        if library.folded {
            IconName::PanelLeftOpen
        } else {
            IconName::PanelLeftClose
        },
    );
    commands.push(column);
    let mut settings = entry(Cmd::Settings, t("palette-settings"), IconName::Settings);
    settings.keywords = keywords(t("palette-settings-keywords"));
    commands.push(settings);

    let mut games: Vec<Entry> = library
        .games
        .iter()
        .chain(&library.hidden)
        .map(|g| entry(Cmd::Game(g.id), g.name.clone(), Lucide::Gamepad2))
        .collect();
    games.sort_by_key(|e| e.label.to_lowercase());
    (commands, games)
}
