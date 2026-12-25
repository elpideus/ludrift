//! The command palette (Ctrl+K): one search box over the window's commands, pages, settings and
//! every game.

use crate::data::Library;
use crate::finding::Filter;
use crate::i18n::{t, tf};
use crate::keys;
use crate::prefs_panel::Tab;
use crate::shell::{Kind, RailItem};
use gpui_kit::Action;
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
    Redeem,
    /// A page or a panel of the rail.
    Open(RailItem),
    /// Ludrift's settings, at one of their tabs.
    SettingsTab(Tab),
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
    /// The key that does the same: shown beside it, and what confirming it runs.
    pub key: Option<Box<dyn Action>>,
}

/// What the palette lists, a group each.
pub struct Entries {
    /// What can be done now.
    pub commands: Vec<Entry>,
    /// The rail's pages and panels.
    pub places: Vec<Entry>,
    pub games: Vec<Entry>,
    /// The tabs of Ludrift's settings: far down, for a search to find.
    pub settings: Vec<Entry>,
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
        key: None,
    }
}

/// The rail's pages and panels that are built: what's dimmed in the rail isn't listed.
fn places() -> Vec<Entry> {
    RailItem::all()
        .filter(|i| i.kind() != Kind::Unavailable)
        .map(|item| {
            let mut e = entry(Cmd::Open(item), item.label(), item.icon());
            let (words, key): (_, Option<Box<dyn Action>>) = match item {
                RailItem::Library => (
                    "palette-library-keywords",
                    Some(Box::new(keys::ShowLibrary)),
                ),
                RailItem::Store => ("palette-store-keywords", Some(Box::new(keys::ShowStore))),
                RailItem::Stats => ("palette-stats-keywords", None),
                RailItem::Notifications => ("palette-alerts-keywords", None),
                RailItem::Downloads => (
                    "palette-downloads-keywords",
                    Some(Box::new(keys::ShowDownloads)),
                ),
                RailItem::Settings => (
                    "palette-settings-keywords",
                    Some(Box::new(keys::ShowSettings)),
                ),
                // not listed while they aren't built
                RailItem::Clips | RailItem::BigPicture => ("palette-go-keywords", None),
            };
            e.keywords = keywords(t(words));
            e.key = key;
            e
        })
        .collect()
}

/// The tabs of Ludrift's settings, found by the words their settings are.
fn settings_tabs() -> Vec<Entry> {
    Tab::ALL
        .into_iter()
        .map(|tab| {
            let label = tf("palette-settings-tab", &[("tab", tab.label().into())]);
            let mut e = entry(Cmd::SettingsTab(tab), label, tab.icon());
            e.keywords = tab
                .find_words()
                .iter()
                .flat_map(|w| keywords(t(w)))
                .collect();
            e
        })
        .collect()
}

/// The commands that make sense now, the places to go, every game and the settings' tabs.
pub fn entries(library: &Library) -> Entries {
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
    let mut redeem = entry(Cmd::Redeem, t("redeem-title"), Lucide::KeyRound);
    redeem.keywords = keywords(t("palette-redeem-keywords"));
    commands.push(redeem);
    let mut refresh = entry(Cmd::Refresh, t("palette-refresh"), IconName::RefreshCw);
    refresh.keywords = keywords(t("palette-refresh-keywords"));
    refresh.key = Some(Box::new(keys::Reload));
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

    let mut games: Vec<Entry> = library
        .games
        .iter()
        .chain(&library.hidden)
        .map(|g| entry(Cmd::Game(g.id), g.name.clone(), Lucide::Gamepad2))
        .collect();
    games.sort_by_key(|e| e.label.to_lowercase());
    Entries {
        commands,
        places: places(),
        games,
        settings: settings_tabs(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_isnt_built_cant_be_gone_to() {
        let places: Vec<Cmd> = places().iter().map(|e| e.cmd).collect();
        for item in RailItem::all() {
            let listed = places.contains(&Cmd::Open(item));
            assert_eq!(listed, item.kind() != Kind::Unavailable, "{item:?}");
        }
        assert!(!places.contains(&Cmd::Open(RailItem::Clips)));
        assert!(!places.contains(&Cmd::Open(RailItem::BigPicture)));
    }
}
