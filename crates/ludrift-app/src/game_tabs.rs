//! The tabs of a game's settings that aren't the engine's groups of settings: General, Pictures,
//! Versions and Files. What a tab shows is made when it's first needed, and only those the game has
//! something in are there.

use crate::game_about::{About, Part};
use crate::game_files::Files;
use crate::game_general::General;
use crate::help;
use crate::i18n::t;
use crate::pictures::Pictures;
use crate::versions::Versions;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Entity, IntoElement, ParentElement, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Pictures,
    Versions,
    Files,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::General, Tab::Pictures, Tab::Versions, Tab::Files];

    /// As [`crate::shell::Shell::game_settings_at`] takes it.
    pub fn id(self) -> &'static str {
        match self {
            Tab::General => "general",
            Tab::Pictures => "pictures",
            Tab::Versions => "versions",
            Tab::Files => "files",
        }
    }

    pub fn of(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == id)
    }

    pub fn title(self) -> &'static str {
        t(match self {
            Tab::General => "game-tabs-general",
            Tab::Pictures => "game-tabs-pictures",
            Tab::Versions => "game-tabs-versions",
            Tab::Files => "game-tabs-files",
        })
    }

    pub fn icon(self) -> Lucide {
        match self {
            Tab::General => Lucide::Gamepad2,
            Tab::Pictures => Lucide::Image,
            Tab::Versions => Lucide::Package,
            Tab::Files => Lucide::HardDrive,
        }
    }

    /// What a search finds the tab itself by, when it's one view: what's in it is its own.
    pub fn words(self) -> Option<&'static str> {
        match self {
            Tab::Pictures => Some(t("game-tabs-pictures-find")),
            Tab::Versions => Some(t("game-tabs-versions-find")),
            Tab::General | Tab::Files => None,
        }
    }
}

/// The tabs' views, as far as they're made.
pub struct Tabs {
    about: Entity<About>,
    general: Option<General>,
    pictures: Option<Entity<Pictures>>,
    versions: Option<Entity<Versions>>,
    files: Option<Files>,
}

impl Tabs {
    pub fn new(about: Entity<About>) -> Tabs {
        Tabs {
            about,
            general: None,
            pictures: None,
            versions: None,
            files: None,
        }
    }

    /// The tabs the game has, in order.
    pub fn there(&mut self, window: &mut Window, cx: &mut App) -> Vec<Tab> {
        let about = self.about.read(cx);
        let info = about.info.as_ref();
        let installed = info.is_some_and(|i| i.game.installed);
        // Ludrift gets these stores' games, so it can get another version
        let versions = info.is_some_and(|i| i.cared_for());
        // one that isn't installed may have left something: only looking tells
        if info.is_some() && !installed {
            self.make(Tab::Files, window, cx);
        }
        let files = installed || self.files_there(cx);
        let there = |tab: &Tab| match tab {
            Tab::General | Tab::Pictures => true,
            Tab::Versions => versions,
            Tab::Files => files,
        };
        Tab::ALL.into_iter().filter(there).collect()
    }

    /// What a game that isn't installed left is worth a tab: a row or two, or only taking it away, go
    /// under General.
    fn files_there(&self, cx: &App) -> bool {
        let info = self.about.read(cx).info.as_ref();
        let parts = self.files.as_ref().map(|f| f.parts(info, cx));
        let rows = |p: &Part| if p.apart { 0 } else { p.rows };
        parts.iter().flatten().map(rows).sum::<usize>() > 2
    }

    /// Makes a tab's view.
    pub fn make(&mut self, tab: Tab, window: &mut Window, cx: &mut App) {
        let about = &self.about;
        let of = |cx: &App| {
            let a = about.read(cx);
            (a.engine.clone(), a.id, a.name.clone())
        };
        match tab {
            Tab::General if self.general.is_none() => {
                self.general = Some(General::new(about, window, cx))
            }
            Tab::Files if self.files.is_none() => self.files = Some(Files::new(about, cx)),
            Tab::Pictures if self.pictures.is_none() => {
                let (engine, id, name) = of(cx);
                self.pictures = Some(cx.new(|cx| Pictures::embedded(engine, id, name, cx)));
            }
            Tab::Versions if self.versions.is_none() => {
                let (engine, id, _) = of(cx);
                self.versions = Some(cx.new(|cx| Versions::new(engine, id, cx)));
            }
            _ => {}
        }
    }

    /// The parts of a tab that has several, once it's made.
    pub fn parts(&self, tab: Tab, cx: &App) -> Vec<Part> {
        let info = self.about.read(cx).info.as_ref();
        let files = || {
            let files = self.files.as_ref();
            files.map(|f| f.parts(info, cx)).unwrap_or_default()
        };
        match tab {
            Tab::General => {
                let general = self.general.as_ref();
                let mut parts = general.map(|g| g.parts(info, cx)).unwrap_or_default();
                if info.is_some_and(|i| !i.game.installed) && !self.files_there(cx) {
                    parts.extend(files());
                }
                parts
            }
            Tab::Files => files(),
            Tab::Pictures | Tab::Versions => Vec::new(),
        }
    }

    /// A tab that is one view.
    fn view(&self, tab: Tab) -> Option<AnyView> {
        match tab {
            Tab::Pictures => self.pictures.clone().map(AnyView::from),
            Tab::Versions => self.versions.clone().map(AnyView::from),
            Tab::General | Tab::Files => None,
        }
    }

    /// What a tab shows, in `width`.
    pub fn body(&self, tab: Tab, width: f32, cx: &App) -> Vec<AnyElement> {
        match self.view(tab) {
            // (it may lay something over itself)
            Some(view) => vec![
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(320.))
                    .child(view)
                    .into_any_element(),
            ],
            None => lay(self.parts(tab, cx), width),
        }
    }
}

/// Parts under each other or in two columns, the one that takes the game away under them all.
pub fn lay(parts: Vec<Part>, width: f32) -> Vec<AnyElement> {
    let (apart, parts): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|p| p.apart);
    let groups = |parts: Vec<Part>| -> Vec<(usize, AnyElement)> {
        parts
            .into_iter()
            .map(|p| (p.rows, p.view.into_any_element()))
            .collect()
    };
    // under the first of two columns, as wide as it
    let two = parts.len() > 1;
    let mut body = Vec::new();
    if !parts.is_empty() {
        // (as tall as its parts: the last one stands right under them, not at the window's end)
        body.push(
            div()
                .flex_none()
                .child(help::flow(groups(parts), width))
                .into_any_element(),
        );
    }
    if !apart.is_empty() {
        let last = help::flow(groups(apart), width);
        body.push(
            div()
                .flex_none()
                .mt_4()
                .when(two, |d| d.max_w(px(help::column(width))))
                .child(last)
                .into_any_element(),
        );
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_is_found_by_its_id() {
        for tab in Tab::ALL {
            assert_eq!(Tab::of(tab.id()), Some(tab));
        }
        assert_eq!(Tab::of("graphics"), None);
    }
}
