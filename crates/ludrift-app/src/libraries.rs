//! Ludrift's libraries in the window: the question which one a game goes to. It's asked when a game
//! is moved, and when one is installed while there's more than one library to choose from.

use crate::controls;
use crate::data::{self, Library};
use crate::i18n::{t, tf};
use crate::shell::Shell;
use crate::theme;
use crate::voices::{self, Voice};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, IntoElement, SharedString, div, prelude::*, px,
};
use serde::Deserialize;
use std::path::Path;

/// One library (`libraries.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Place {
    pub folder: String,
    /// The main Ludrift folder.
    pub main: bool,
    /// Its drive is there now.
    pub there: bool,
    pub free: u64,
    pub games: usize,
    /// Offered first when a game is installed.
    pub preferred: bool,
}

impl Place {
    /// Its folder as people write it: `~/Games/Ludrift`.
    pub fn name(&self) -> String {
        shown(&self.folder)
    }

    fn holds(&self, folder: &str) -> bool {
        Path::new(folder).starts_with(&self.folder)
    }
}

/// A folder as people write it: `~/Games/Ludrift`.
pub fn shown(folder: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) => short(folder, &home),
        Err(_) => folder.to_string(),
    }
}

fn short(folder: &str, home: &str) -> String {
    match Path::new(folder).strip_prefix(home) {
        Ok(rest) if !home.is_empty() && home != "/" => format!("~/{}", rest.display()),
        _ => folder.to_string(),
    }
}

/// The open question: which library a game goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub game: i64,
    /// Moves an installed game (else: installs it).
    pub moving: bool,
    pub places: Vec<Place>,
    /// The folder of the one picked.
    pub picked: String,
    /// The size of the game being moved.
    pub size: Option<u64>,
    /// The voice languages to choose from, for one that's installed.
    pub voices: Vec<Voice>,
}

/// The libraries a game can go to: those whose drive is there, but the one it's in (`now`).
fn choices(places: &[Place], now: Option<&str>) -> Vec<Place> {
    places
        .iter()
        .filter(|p| p.there && !now.is_some_and(|dir| p.holds(dir)))
        .cloned()
        .collect()
}

impl Library {
    /// Whether a game could be moved: there's another library to move it to.
    pub fn can_move(&self) -> bool {
        self.places.iter().filter(|p| p.there).count() > 1
    }

    /// Installs a game: where, is asked only when there's a choice.
    pub fn install(&mut self, id: i64, cx: &mut Context<Self>) {
        self.choose(id, false, false, cx);
    }

    /// Asks where to install a game, also when there's one library: Get in the Store shouldn't begin a
    /// long download by itself.
    pub fn ask_install(&mut self, id: i64, cx: &mut Context<Self>) {
        self.choose(id, false, true, cx);
    }

    /// Asks where to move an installed game.
    pub fn ask_move(&mut self, id: i64, cx: &mut Context<Self>) {
        self.choose(id, true, true, cx);
    }

    /// Reads the libraries again (how much room there is changes), then asks which, or goes ahead
    /// with the only one (`ask`: not without a yes).
    fn choose(&mut self, id: i64, moving: bool, ask: bool, cx: &mut Context<Self>) {
        self.notice = None;
        let engine = self.engine().clone();
        data::call(
            &engine,
            "libraries.list",
            serde_json::Value::Null,
            cx,
            move |this: &mut Library, r: Result<Vec<Place>, String>, cx| {
                let places = r.unwrap_or_default();
                let copy = this
                    .about(id)
                    .filter(|_| moving)
                    .and_then(|i| i.copies.iter().find(|c| c.installed));
                let now = copy.and_then(|c| c.install_dir.as_deref());
                let offered = choices(&places, now);
                let size = copy.and_then(|c| c.size_bytes);
                this.places = places;
                let first = offered.iter().find(|p| p.preferred).or(offered.first());
                match first.map(|p| p.folder.clone()) {
                    Some(picked) => {
                        let choice = Choice {
                            game: id,
                            moving,
                            places: offered,
                            picked,
                            size,
                            voices: Vec::new(),
                        };
                        match moving {
                            true => this.choice = Some(choice),
                            false => this.ask_voices(choice, ask, cx),
                        }
                    }
                    None if moving => this.notice = Some(t("libraries-none-other").into()),
                    None => this.install_to(id, None, cx),
                }
            },
        );
    }

    /// Asks which voices there are to choose from, then the question, when there's one to ask.
    fn ask_voices(&mut self, mut choice: Choice, ask: bool, cx: &mut Context<Self>) {
        let engine = self.engine().clone();
        data::call(
            &engine,
            "game.voices",
            serde_json::json!({ "game": data::reference(choice.game) }),
            cx,
            move |this: &mut Library, r: Result<voices::Answer, String>, cx| {
                // installing says why they couldn't be read
                choice.voices = r.unwrap_or_default().voices;
                match ask || choice.places.len() > 1 || !choice.voices.is_empty() {
                    true => this.choice = Some(choice),
                    false => this.install_to(choice.game, None, cx),
                }
            },
        );
    }

    /// Installs a game with these voices.
    fn install_with(&mut self, c: Choice, cx: &mut Context<Self>) {
        if c.voices.is_empty() {
            return self.install_to(c.game, Some(c.picked), cx);
        }
        let engine = self.engine().clone();
        let voices = voices::ticked(&c.voices);
        data::call(
            &engine,
            "game.choose-voices",
            serde_json::json!({ "game": data::reference(c.game), "voices": voices }),
            cx,
            move |this: &mut Library, r: Result<voices::Answer, String>, cx| match r {
                Ok(_) => this.install_to(c.game, Some(c.picked), cx),
                Err(e) => this.notice = Some(e),
            },
        );
    }

    /// The question is answered, or closed.
    fn chosen(&mut self, go: bool, cx: &mut Context<Self>) {
        let Some(c) = self.choice.take() else { return };
        match (go, c.moving) {
            (true, true) => self.move_to(c.game, c.picked, cx),
            (true, false) => self.install_with(c, cx),
            _ => {}
        }
        cx.notify();
    }
}

/// The question, over everything.
pub fn question(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let library = shell.library.read(cx);
    let choice = library.choice.clone()?;
    let name = library
        .games
        .iter()
        .find(|g| g.id == choice.game)
        .map(|g| g.name.clone())
        .unwrap_or_else(|| t("libraries-this-game").into());
    let (title, verb) = if choice.moving {
        (
            tf("libraries-move-title", &[("game", name.into())]),
            t("libraries-move"),
        )
    } else {
        (
            tf("libraries-install-title", &[("game", name.into())]),
            t("libraries-install"),
        )
    };
    let text = match choice.size {
        Some(size) if choice.moving => {
            tf("libraries-move-text", &[("size", data::size(size).into())])
        }
        _ => t("libraries-which").to_string(),
    };
    // with one library, only the voices are asked, when there are any
    let which = choice.moving || choice.places.len() > 1 || choice.voices.is_empty();
    let rows: Vec<_> = choice
        .places
        .iter()
        .map(|p| {
            let on = p.folder == choice.picked;
            let full = choice.size.is_some_and(|s| p.free < s);
            let folder = p.folder.clone();
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "library-{}",
                    p.folder
                ))))
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .border_1()
                .border_color(if on { theme::accent() } else { theme::edge() })
                .when(on, |d| d.bg(theme::card()))
                .hover(|s| s.bg(theme::hover()))
                .child(crate::panels::radio(on))
                .child(controls::line("folder", p.name()).path().flex_1().text_sm())
                .child(
                    div()
                        .text_xs()
                        .text_color(if full {
                            theme::danger()
                        } else {
                            theme::text_dim()
                        })
                        .child(tf(
                            match full {
                                true => "libraries-too-little",
                                false => "libraries-free",
                            },
                            &[("size", data::size(p.free).into())],
                        )),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library.update(cx, |l, cx| {
                        if let Some(c) = &mut l.choice {
                            c.picked = folder.clone();
                        }
                        cx.notify();
                    });
                }))
        })
        .collect();
    let voices: Vec<_> = choice
        .voices
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let turn = cx.listener(move |this: &mut Shell, on: &bool, _, cx| {
                let on = *on;
                this.library.update(cx, |l, cx| {
                    if let Some(v) = l.choice.as_mut().and_then(|c| c.voices.get_mut(n)) {
                        v.wanted = on;
                    }
                    cx.notify();
                });
            });
            voices::line(v, false, turn)
        })
        .collect();
    let soft = |text: String| div().text_sm().text_color(theme::text_soft()).child(text);
    let answer = |go: bool| {
        cx.listener(move |this: &mut Shell, _, _, cx| {
            this.library.update(cx, |l, cx| l.chosen(go, cx));
        })
    };
    Some(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgba(0x000000aa))
            .occlude()
            .child(
                div()
                    .w(px(460.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg()
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child(title))
                    .when(which, |d| {
                        d.child(soft(text))
                            .child(div().flex().flex_col().gap_2().children(rows))
                    })
                    .when(!voices.is_empty(), |d| {
                        d.child(soft(t("libraries-voices").into()))
                            .child(div().flex().flex_col().gap_2().px_3().children(voices))
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                controls::button("choice-cancel")
                                    .ghost()
                                    .label(t("libraries-cancel"))
                                    .on_click(answer(false)),
                            )
                            .child(
                                controls::button("choice-ok")
                                    .primary()
                                    .label(verb)
                                    .on_click(answer(true)),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_can_go_where_it_isnt_yet() {
        let place = |folder: &str, there: bool| Place {
            folder: folder.into(),
            there,
            ..Place::default()
        };
        let all = [
            place("/a/Ludrift", true),
            place("/b/Ludrift", true),
            place("/unplugged/Ludrift", false),
        ];
        let folders =
            |now| -> Vec<String> { choices(&all, now).into_iter().map(|p| p.folder).collect() };
        assert_eq!(folders(None), ["/a/Ludrift", "/b/Ludrift"]);
        assert_eq!(
            folders(Some("/a/Ludrift/PC_Games/GOG/Syberia")),
            ["/b/Ludrift"]
        );
    }

    #[test]
    fn folders_in_the_home_are_short() {
        assert_eq!(short("/home/x/Games/Ludrift", "/home/x"), "~/Games/Ludrift");
        assert_eq!(short("/home/xy/Ludrift", "/home/x"), "/home/xy/Ludrift");
        assert_eq!(short("/mnt/D/Ludrift", "/home/x"), "/mnt/D/Ludrift");
    }
}
