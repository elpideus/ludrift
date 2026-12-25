//! The top of a game's page: its wide art fading into the page, with its logo (or its name) on it.
//!
//! Where the logo sits is its maker's to say (Steam tells it, with a size), or yours: Settings →
//! Pictures for every game, a game's own settings or a right click here for one. Moved from its
//! maker's place, a logo gets a size of Ludrift's: the maker's was measured for the place it had
//! (Arknights: Endfield's is the whole art). At the bottom, where the art has faded into the page, one
//! as dark as the page is drawn in a light ink ([`crate::tint::logo_on`]).

use crate::controls;
use crate::data::{Game, Library};
use crate::fade;
use crate::menus;
use crate::pictures;
use crate::remote;
use crate::shell::Shell;
use crate::theme;
use gpui_kit::{
    AnyElement, App, Entity, FontWeight, IntoElement, Rgba, Role, WeakEntity, div,
    linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use ludrift_core::LogoSpot;
use ludrift_core::prefs::LogoPlace;

/// What stands at the top of a game's page.
#[derive(Default)]
pub(crate) struct Hero<'a> {
    pub name: &'a str,
    pub art: Option<&'a str>,
    /// Without one, the name stands in its place.
    pub logo: Option<&'a str>,
    /// No logo is to show: the art alone, when there's some.
    pub bare: bool,
    pub place: LogoPlace,
    /// The name stands at the bottom left, whatever is in the middle.
    pub named: bool,
    /// Where its maker put the logo.
    pub spot: Option<&'a LogoSpot>,
    /// That's still being asked for: the logo waits, rather than move.
    pub coming: bool,
}

/// The top of a library game's page, with its right-click menu.
pub(crate) fn of_game(
    game: &Game,
    spot: (Option<&LogoSpot>, bool),
    (ground, width): (Rgba, f32),
    library: &Entity<Library>,
    shell: WeakEntity<Shell>,
    cx: &mut App,
) -> AnyElement {
    let hero = Hero {
        name: &game.name,
        art: game.art.hero.as_deref(),
        logo: game.art.logo.as_deref(),
        bare: game.cleared.iter().any(|k| k == "logo"),
        place: library.read(cx).logo_place_of(game),
        named: library.read(cx).name_with_logo_of(game),
        spot: spot.0,
        coming: spot.1,
    };
    let (id, weak) = (game.id, library.downgrade());
    menus::context(
        draw(hero, ground, width, library, cx).id("game-hero"),
        move |menu, window, cx| pictures::picture_items(menu, id, &weak, &shell, window, cx),
    )
    .into_any_element()
}

/// The shape of Steam's wide library art (3840×1240), which logo spots are measured on.
const ART_RATIO: f32 = 3840. / 1240.;
/// From the page's edges to a logo.
const EDGE: f32 = 24.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    BottomLeft,
    Bottom,
    Center,
    Top,
}

/// Where a logo sits, and how large it gets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seat {
    at: At,
    /// The most it takes.
    wide: f32,
    high: f32,
    /// How much of the art it covers: a wide logo and a tall one weigh the same.
    area: Option<f32>,
}

impl Seat {
    /// The seat on art `width` wide.
    fn of(place: LogoPlace, spot: Option<&LogoSpot>, width: f32) -> Seat {
        let banner = crate::layout::hero_height(width);
        let spot = spot.filter(|s| s.width_pct > 0. && s.height_pct > 0.);
        match (place, spot) {
            // a share of the art's width and height. The art fills the page's width, cut top and
            // bottom to the banner's height
            (LogoPlace::Maker, Some(s)) => {
                let art = (width / ART_RATIO).max(banner);
                Seat {
                    at: match s.pinned.as_str() {
                        "CenterCenter" => At::Center,
                        "UpperCenter" => At::Top,
                        "BottomCenter" => At::Bottom,
                        _ => At::BottomLeft,
                    },
                    wide: (s.width_pct / 100. * width).clamp(120., (width * 0.7).max(120.)),
                    high: (s.height_pct / 100. * art).clamp(48., banner * 0.62),
                    area: None,
                }
            }
            (LogoPlace::Center, _) => Seat {
                at: At::Center,
                wide: width * 0.62,
                high: banner * 0.58,
                area: Some(banner * banner * 0.7),
            },
            _ => Seat {
                at: At::BottomLeft,
                wide: width * 0.55,
                high: banner * 0.5,
                area: Some(banner * banner * 0.5),
            },
        }
    }

    /// How large a logo of its own size `own` is drawn here (width, height).
    fn size(&self, own: (f32, f32)) -> (f32, f32) {
        let ratio = match own {
            (w, h) if w > 0. && h > 0. => w / h,
            _ => 1.,
        };
        let even = self.area.map_or(self.high, |a| (a / ratio).sqrt());
        let high = even.min(self.high).min(self.wide / ratio);
        (high * ratio, high)
    }
}

/// The file of a logo that sits at the bottom, in an ink that reads on the page. `None`: it isn't
/// known yet.
fn ink(logo: &str, library: &Entity<Library>, cx: &mut App) -> Option<String> {
    let file = match logo.starts_with("http") {
        true => match remote::fetch(logo, cx) {
            remote::Stage::Coming => return None,
            // (its name shows)
            remote::Stage::Failed => return Some(logo.into()),
            remote::Stage::Here(p) => p.path,
        },
        false => logo.to_string(),
    };
    let key = (file, !theme::is_light());
    let known = library.read(cx).inks.get(&key).cloned();
    known.unwrap_or_else(|| {
        library.update(cx, |l, cx| l.want_ink(key.0, key.1, cx));
        None
    })
}

/// Draws it `width` wide, into a page whose colour is `ground`.
pub(crate) fn draw(
    hero: Hero<'_>,
    ground: Rgba,
    width: f32,
    library: &Entity<Library>,
    cx: &mut App,
) -> gpui_kit::Div {
    let background = match hero.art {
        Some(path) => fade::picture("hero", Some(path.to_string()))
            .absolute()
            .inset_0()
            .rounded_t_2xl()
            .into_any_element(),
        None => div()
            .absolute()
            .inset_0()
            .rounded_t_2xl()
            .bg(linear_gradient(
                180.,
                linear_color_stop(theme::card(), 0.),
                linear_color_stop(theme::island(), 1.),
            ))
            .into_any_element(),
    };
    let seat = Seat::of(hero.place, hero.spot, width);
    // (at the bottom left already, it isn't said twice)
    let words = match hero.named {
        true => div(),
        false => div()
            .text_3xl()
            .font_weight(FontWeight::BOLD)
            .line_height(relative(1.25))
            .line_clamp(2)
            .when(seat.at != At::BottomLeft, |d| d.text_center())
            .child(hero.name.to_string()),
    };
    // one line: it stays clear of the logo above it
    let below = hero.named.then(|| {
        div()
            .absolute()
            .left(px(EDGE))
            .right(px(EDGE))
            .bottom(px(12.))
            .flex()
            .child(
                controls::line("hero-name", hero.name.to_string())
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .line_height(relative(1.25)),
            )
    });
    let waits = hero.coming && hero.spot.is_none() && hero.place == LogoPlace::Maker;
    let title = match hero.logo {
        // the art alone (a page with neither would be blank)
        _ if hero.bare && hero.art.is_some() => None,
        _ if hero.bare => Some(words.into_any_element()),
        Some(_) if waits => None,
        Some(path) => {
            let file = match seat.at {
                At::BottomLeft | At::Bottom => ink(path, library, cx),
                At::Center | At::Top => Some(path.to_string()),
            };
            file.map(|file| {
                fade::loose("logo", file, words, move |i, own| {
                    let (w, h) = seat.size(own);
                    i.w(px(w)).h(px(h))
                })
                .into_any_element()
            })
        }
        None => Some(words.into_any_element()),
    };
    // (whoever listens to the page hears the name, whatever is drawn)
    let place = div()
        .id("hero-title")
        .role(Role::Heading)
        .aria_label(hero.name.to_string())
        .absolute()
        .inset_0()
        .flex()
        .px(px(EDGE))
        .children(title);
    let place = match seat.at {
        At::Center => place.items_center().justify_center().pb(px(12.)),
        At::Top => place.items_start().justify_center().pt(px(EDGE)),
        At::Bottom => place.items_end().justify_center().pb(px(12.)),
        At::BottomLeft => place.items_end().justify_start().pb(px(12.)),
    };
    div()
        .relative()
        .w_full()
        .h(px(crate::layout::hero_height(width)))
        .flex_none()
        .overflow_hidden()
        .child(background)
        // into the page, its colour
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_t_2xl()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(Rgba { a: 0., ..ground }, 0.35),
                    linear_color_stop(ground, 1.),
                )),
        )
        .child(place)
        .children(below)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(pinned: &str, width_pct: f32, height_pct: f32) -> LogoSpot {
        LogoSpot {
            pinned: pinned.into(),
            width_pct,
            height_pct,
        }
    }

    #[test]
    fn a_logo_sits_where_it_was_said() {
        let endfield = spot("CenterCenter", 100., 99.);
        let at = |place, spot| Seat::of(place, spot, 1100.).at;
        assert_eq!(at(LogoPlace::Maker, Some(&endfield)), At::Center);
        assert_eq!(at(LogoPlace::BottomLeft, Some(&endfield)), At::BottomLeft);
        assert_eq!(at(LogoPlace::Center, None), At::Center);
        assert_eq!(at(LogoPlace::Maker, None), At::BottomLeft);
        let cuphead = spot("UpperCenter", 42., 47.);
        assert_eq!(at(LogoPlace::Maker, Some(&cuphead)), At::Top);
        // a maker who said nothing of its size said nothing
        let empty = spot("CenterCenter", 0., 0.);
        assert_eq!(at(LogoPlace::Maker, Some(&empty)), At::BottomLeft);
    }

    #[test]
    fn any_logo_fits_and_keeps_its_shape() {
        let whole = spot("CenterCenter", 100., 100.);
        let logos = [(1280., 720.), (3000., 200.), (300., 1200.), (64., 64.)];
        for width in [420., 1100., 2600.] {
            let banner = crate::layout::hero_height(width);
            for place in [LogoPlace::Maker, LogoPlace::BottomLeft, LogoPlace::Center] {
                for own in logos {
                    let (w, h) = Seat::of(place, Some(&whole), width).size(own);
                    assert!((w / h - own.0 / own.1).abs() < 0.01 * (own.0 / own.1));
                    assert!(w <= width - 2. * EDGE, "{place:?} {own:?} at {width}: {w}");
                    assert!(h <= banner * 0.63, "{place:?} {own:?} at {width}: {h}");
                }
            }
        }
        // moved, a wide logo and a square one weigh about the same
        let seat = Seat::of(LogoPlace::BottomLeft, None, 1100.);
        let area = |own| {
            let (w, h) = seat.size(own);
            w * h
        };
        let (wide, square) = (area((600., 100.)), area((200., 200.)));
        assert!(wide / square < 2.1, "{wide} {square}");
    }
}
