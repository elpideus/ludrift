//! A game's pictures: where the logo sits, none shown, other sources.

use crate::support::headless::View;
use crate::{draw, scratch};
use image::{Rgba, RgbaImage};

const SKY: [u8; 4] = [20, 40, 120, 255];
const INK: [u8; 4] = [255, 0, 0, 255];
/// Wide enough for the game's page to have a banner to speak of.
const SIZE: (f32, f32) = (1500., 940.);

/// A background and a logo, painted: a sky, and a red bar four times as wide as it's tall.
fn painted() -> (&'static str, &'static str) {
    static FILES: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    let (sky, bar) = FILES.get_or_init(|| {
        let at = |name: &str, picture: RgbaImage| {
            let file = scratch().join(name);
            picture.save(&file).expect("a painted picture");
            file.display().to_string()
        };
        (
            at("sky.png", RgbaImage::from_pixel(1920, 620, Rgba(SKY))),
            at("bar.png", RgbaImage::from_pixel(400, 100, Rgba(INK))),
        )
    });
    (sky, bar)
}

/// The game's page, with its logo somewhere and its name beside it or not.
fn drawn(place: Option<&'static str>, named: bool, size: (f32, f32)) -> Option<RgbaImage> {
    draw(View {
        empty: true,
        pretend: true,
        hero: Some(painted()),
        logo: place,
        named,
        size,
        ..View::default()
    })
    .inspect_err(|e| eprintln!("skipped: no headless renderer here ({e})"))
    .ok()
}

/// Where the logo is drawn (left, top, right, bottom: logical pixels), if it is.
fn logo(place: Option<&'static str>, size: (f32, f32)) -> Option<Option<[f32; 4]>> {
    Some(bar(&drawn(place, false, size)?, size))
}

/// Where the red bar is.
fn bar(image: &RgbaImage, size: (f32, f32)) -> Option<[f32; 4]> {
    let scale = image.width() as f32 / size.0;
    // (the page's colour lies over its lower end)
    let red = |p: &Rgba<u8>| p.0[0] > 60 && p.0[0] / 2 > p.0[1].max(p.0[2]);
    let mut seen: Option<[u32; 4]> = None;
    for (x, y, _) in image.enumerate_pixels().filter(|(_, _, p)| red(p)) {
        let [left, top, right, bottom] = seen.unwrap_or([x, y, x, y]);
        seen = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
    }
    seen.map(|s| s.map(|v| v as f32 / scale))
}

/// The game's page in a window `wide`: its left edge, and its banner's middle.
fn page(wide: f32) -> (f32, f32) {
    let shared = ludrift_app::layout::beside_rail(wide);
    let list = ludrift_app::layout::list_width(ludrift_app::theme::LIBRARY_SHARE, shared);
    let left = wide - 8. - (shared - list - 8.);
    (left, (left + wide - 8.) / 2.)
}

#[test]
fn a_logo_sits_where_it_was_said_to() {
    for size in [SIZE, (1000., 700.)] {
        let Some(Some(corner)) = logo(Some("bottom-left"), size) else {
            return;
        };
        let (left, middle) = page(size.0);
        assert!((corner[0] - left - 24.).abs() < 3., "{corner:?} {left}");
        let Some(Some(center)) = logo(Some("center"), size) else {
            panic!("no logo in the middle");
        };
        let at = (center[0] + center[2]) / 2.;
        assert!((at - middle).abs() < 3., "{center:?} {middle}");
        assert!(center[1] < corner[1], "{center:?} {corner:?}");
        for drawn in [corner, center] {
            // it keeps its shape, and stays on the page
            let ratio = (drawn[2] - drawn[0]) / (drawn[3] - drawn[1]);
            assert!((ratio - 4.).abs() < 0.2, "{drawn:?}");
            assert!(drawn[2] < size.0 - 30.);
        }
        // no maker's place is known of it: the corner
        assert_eq!(logo(Some("maker"), size), Some(Some(corner)));
        assert_eq!(logo(None, size), Some(Some(corner)));
    }
}

#[test]
fn a_cleared_logo_leaves_the_art_alone() {
    let Some(seen) = logo(Some("none"), SIZE) else {
        return;
    };
    assert_eq!(seen, None);
}

#[test]
fn the_name_stands_beside_a_logo_in_the_middle_only() {
    for size in [SIZE, (1000., 700.)] {
        // what the name changes on the page (left, top, right, bottom)
        let named = |place| {
            let (without, with) = (drawn(place, false, size)?, drawn(place, true, size)?);
            let scale = with.width() as f32 / size.0;
            let mut seen: Option<[u32; 4]> = None;
            for (x, y, p) in with.enumerate_pixels() {
                if p != without.get_pixel(x, y) {
                    let [left, top, right, bottom] = seen.unwrap_or([x, y, x, y]);
                    seen = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
                }
            }
            let logo = bar(&with, size);
            Some((seen.map(|s| s.map(|v| v as f32 / scale)), logo))
        };
        let Some((name, logo)) = named(Some("center")) else {
            return;
        };
        let (name, logo) = (name.expect("the name"), logo.expect("the logo"));
        let (left, middle) = page(size.0);
        assert!((name[0] - left - 24.).abs() < 4., "{name:?} {left}");
        assert!(name[2] < middle, "{name:?} {middle}");
        assert!(name[1] > logo[3], "{name:?} is under {logo:?}");
        // a logo that sits elsewhere stands alone
        assert_eq!(named(Some("bottom-left")).unwrap().0, None);
        assert_eq!(named(Some("maker")).unwrap().0, None);
        // with the logo cleared, the name stays where it is
        assert_eq!(named(Some("none-center")).unwrap(), (Some(name), None));
    }
}
