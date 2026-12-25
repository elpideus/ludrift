//! Ludrift's own Settings and the rail.

use crate::*;

#[test]
fn clips_cant_be_opened() {
    // the rail's Clips (under Stats), and the key it had (the palette's pages: a test beside it)
    let on_clips = (49., 268.);
    let shot = |page, drag, keys| {
        draw(View {
            page,
            pretend: true,
            drag,
            keys,
            ..View::default()
        })
    };
    let draw_all = || -> Result<[RgbaImage; 4], String> {
        Ok([
            shot(Page::Library, None, &[])?,
            shot(Page::Clips, None, &[])?,
            shot(Page::Library, Some((on_clips, on_clips)), &[])?,
            shot(Page::Library, None, &["ctrl-3"])?,
        ])
    };
    let [library, clips, clicked, keyed] = match draw_all() {
        Ok(shots) => shots,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return;
        }
    };
    // the top of the game's page, right of the library and of any tip
    let scale = library.width() / WINDOW_SIZE.0 as u32;
    let part = |image: &RgbaImage| {
        image::imageops::crop_imm(image, 600 * scale, 20 * scale, 700 * scale, 300 * scale)
            .to_image()
    };
    assert!(
        part(&library) != part(&clips),
        "the part tells the pages apart"
    );
    assert!(part(&clicked) == part(&library), "the rail opened Clips");
    assert!(part(&keyed) == part(&library), "Ctrl+3 opened Clips");
}

#[test]
fn the_rail_has_menus_only_for_what_is_built() {
    let (on_clips, on_stats) = ((49., 268.), (49., 212.));
    // the rail and what a menu on it covers, after a right click there (which puts a tip away)
    let beside = |right: Option<(f32, f32)>| -> Result<RgbaImage, String> {
        let image = draw(View {
            pretend: true,
            hover: right,
            right,
            ..View::default()
        })?;
        let scale = image.width() / WINDOW_SIZE.0 as u32;
        Ok(image::imageops::crop_imm(&image, 0, 180 * scale, 320 * scale, 260 * scale).to_image())
    };
    let draw_all = || -> Result<[RgbaImage; 3], String> {
        Ok([
            beside(None)?,
            beside(Some(on_stats))?,
            beside(Some(on_clips))?,
        ])
    };
    let [plain, stats, clips] = match draw_all() {
        Ok(shots) => shots,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return;
        }
    };
    assert!(stats != plain, "Stats has no menu");
    assert!(clips == plain, "Clips has a menu");
}
