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
