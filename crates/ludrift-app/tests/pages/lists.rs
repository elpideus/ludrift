//! Downloads and Alerts. Alerts can't be put in a picture: notices.rs tests them.

use crate::{View, draw};
use image::RgbaImage;
use ludrift_app::shell::Panel;

/// The Downloads window, without and with a right click at `at`; `None` where nothing draws.
fn right_clicked(links: bool, at: (f32, f32)) -> Option<(RgbaImage, RgbaImage)> {
    let view = View {
        empty: true,
        links,
        panel: Some(Panel::Downloads),
        ..View::default()
    };
    let before = match draw(view) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return None;
        }
    };
    let after = draw(View {
        right: Some(at),
        ..view
    })
    .expect("it drew a moment ago");
    Some((before, after))
}

/// Whether something came up where a menu opens, right of and below `at`.
fn opened(before: &RgbaImage, after: &RgbaImage, at: (f32, f32)) -> bool {
    let scale = before.width() / ludrift_app::WINDOW_SIZE.0 as u32;
    let (x, y) = (at.0 as u32 * scale, at.1 as u32 * scale);
    let changed = (x..x + 180 * scale)
        .flat_map(|x| (y..y + 40 * scale).map(move |y| (x, y)))
        .filter(|(x, y)| before.get_pixel(*x, *y) != after.get_pixel(*x, *y))
        .count();
    // a menu's words and icons, not a row lit under the pointer alone
    changed > (200 * scale * scale) as usize
}

/// Pixels in the colour of what takes something away (the dark theme's danger).
fn reds(image: &RgbaImage) -> usize {
    image
        .pixels()
        .filter(|p| p[0] > 190 && p[1] < 145 && (85..145).contains(&p[2]))
        .count()
}

#[test]
fn a_right_click_beside_the_downloads_offers_the_whole_lists_menu() {
    // nothing downloads: adding one and the settings, nothing to take away
    let at = (385., 275.);
    let Some((before, after)) = right_clicked(false, at) else {
        return;
    };
    assert!(opened(&before, &after, at));
    assert_eq!(reds(&after), reds(&before));
}

#[test]
fn a_right_click_on_a_download_opens_its_menu() {
    // the paused one's row, beside its words
    let at = (600., 578.);
    let Some((before, after)) = right_clicked(true, at) else {
        return;
    };
    assert!(opened(&before, &after, at));
    // its last item cancels it
    assert!(reds(&after) > reds(&before) + 100);
}
