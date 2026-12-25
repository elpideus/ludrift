//! The Store: menus, filters, sorting.

use crate::support::headless::View;
use crate::{DARK_FLYOUT, draw, hex, scratch};
use image::RgbaImage;
use ludrift_app::shell::Page;

/// A small window: less to draw.
const SIZE: (f32, f32) = (1000., 700.);
/// The search box, at the right of the Store's header.
const SEARCH_BOX: ((f32, f32), (f32, f32)) = ((800., 40.), (800., 40.));
/// The featured game's banner.
const BANNER: (f32, f32) = (600., 250.);

/// A shop window in the scratch cache, so the Store has games to draw without asking Steam: its
/// front page, and what a search for "spyro" finds. Pictures stay away (LUDRIFT_OFFLINE).
fn seeded() {
    static SEEDED: std::sync::Once = std::sync::Once::new();
    SEEDED.call_once(|| {
        let dir = scratch().join("CACHE/steam/storefront");
        std::fs::create_dir_all(&dir).expect("the storefront's cache");
        let put = |file: &str, text: &str| std::fs::write(dir.join(file), text).expect(file);
        let query = include_str!("../../../ludrift-store-steam/samples/storefront/query.json");
        put("region.json", r#"{"country":"IT","currency":"EUR"}"#);
        put(
            "featured.json",
            include_str!("../../../ludrift-store-steam/samples/storefront/featured.json"),
        );
        put(
            "featured-items.json",
            include_str!("../../../ludrift-store-steam/samples/storefront/items.json"),
        );
        for row in ["top-sellers", "specials", "new-releases", "coming-soon"] {
            put(&format!("{row}.json"), query);
        }
        put(
            "most-played.json",
            include_str!("../../../ludrift-store-steam/samples/storefront/charts.json"),
        );
        // a search's answer is kept under its words' hash (FNV-1a)
        let hash = "spyro".bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        put(&format!("search-{hash:016x}.json"), query);
    });
}

fn store(view: View) -> Result<RgbaImage, String> {
    seeded();
    draw(View {
        page: Page::Store,
        empty: true,
        size: SIZE,
        wait: 1.,
        ..view
    })
}

/// The pictures are drawn at a whole-number scale: positions are in logical pixels.
fn scale(image: &RgbaImage) -> u32 {
    image.width() / SIZE.0 as u32
}

/// The games under the header, without the scrollbar.
fn body(image: &RgbaImage) -> Vec<u8> {
    let scale = scale(image);
    let (top, width) = (70 * scale, image.width() - 40 * scale);
    image::imageops::crop_imm(image, 0, top, width, image.height() - top)
        .to_image()
        .into_raw()
}

#[test]
fn a_right_click_on_a_game_shows_what_can_be_done() {
    let (Ok(plain), Ok(clicked)) = (
        store(View::default()),
        store(View {
            right: Some(BANNER),
            ..View::default()
        }),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the menu's ground, just inside where the pointer was
    let at = |image: &RgbaImage| {
        let (x, y) = (BANNER.0 as u32 + 4, BANNER.1 as u32 + 4);
        hex(image, x * scale(image), y * scale(image))
    };
    assert_eq!(at(&clicked), DARK_FLYOUT);
    assert_ne!(at(&plain), DARK_FLYOUT);
}

#[test]
fn typing_searches_by_itself_and_escape_goes_back() {
    // (the arrows move nothing: they let the pause after the typing pass)
    let typed: &[&str] = &["s", "p", "y", "r", "o", "right", "right"];
    let left: &[&str] = &["s", "p", "y", "r", "o", "right", "right", "escape"];
    let with = |keys| {
        store(View {
            drag: Some(SEARCH_BOX),
            keys,
            ..View::default()
        })
    };
    let (Ok(front), Ok(results), Ok(back)) = (with(&[]), with(typed), with(left)) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert!(body(&front) != body(&results), "typing showed no results");
    assert!(body(&front) == body(&back), "escape didn't go back");
}

#[test]
fn ctrl_f_goes_to_the_stores_own_search() {
    let clicked = store(View {
        drag: Some(SEARCH_BOX),
        keys: &["s", "p", "y", "r", "o", "right", "right"],
        ..View::default()
    });
    let by_key = store(View {
        keys: &["ctrl-f", "s", "p", "y", "r", "o", "right", "right"],
        ..View::default()
    });
    let (Ok(front), Ok(clicked), Ok(by_key)) = (store(View::default()), clicked, by_key) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert!(body(&front) != body(&by_key), "nothing was searched");
    assert!(
        body(&clicked) == body(&by_key),
        "Ctrl+F leads elsewhere than the Store's search box"
    );
}
