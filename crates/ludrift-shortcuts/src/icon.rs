//! A game's icon for the desktop's menu: a square cut from its cover, with round corners. The stores'
//! own icons are too small for a menu (Steam's are 32 pixels).

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use std::path::{Path, PathBuf};

const SIZE: u32 = 256;
/// How round the corners are, of the icon's side.
const CORNER: f32 = 0.18;

/// Makes the icon of `cover` in `dir` (once) and gives its file. The name changes with the cover, so
/// the desktop doesn't show an old one from its cache.
pub fn make(cover: &Path, dir: &Path, stem: &str) -> Result<PathBuf, String> {
    let file = dir.join(format!(
        "{stem}-{:08x}.png",
        hash(&cover.display().to_string())
    ));
    if file.is_file() {
        return Ok(file);
    }
    let picture = image::ImageReader::open(cover)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("{}: {e}", cover.display()))?
        .decode()
        .map_err(|e| format!("{}: {e}", cover.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = file.with_extension("part");
    square(&picture)
        .save_with_format(&part, image::ImageFormat::Png)
        .map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

/// FNV-1a.
fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The cover's square, a little above its middle (the title is there as often as the hero), with
/// round corners.
fn square(cover: &DynamicImage) -> RgbaImage {
    let (w, h) = (cover.width(), cover.height());
    let side = w.min(h);
    let cut = cover.crop_imm((w - side) / 2, (h - side) * 3 / 10, side, side);
    let mut icon = cut
        .resize_exact(SIZE, SIZE, FilterType::Lanczos3)
        .into_rgba8();
    let (side, r) = (SIZE as f32, SIZE as f32 * CORNER);
    for (x, y, p) in icon.enumerate_pixels_mut() {
        // how far the pixel's middle is outside the corner's circle
        let out = |v: u32| {
            let v = v as f32 + 0.5;
            (r - v).max(v - (side - r)).max(0.)
        };
        let far = out(x).hypot(out(y)) - r;
        p.0[3] = (f32::from(p.0[3]) * (0.5 - far).clamp(0., 1.)) as u8;
    }
    icon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_becomes_a_round_cornered_square() {
        let d = tempfile::tempdir().unwrap();
        let cover = d.path().join("cover.png");
        let mut img = RgbaImage::from_pixel(600, 900, image::Rgba([10, 20, 30, 255]));
        // the top of the cover isn't in the icon
        for x in 0..600 {
            for y in 0..80 {
                img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        img.save(&cover).unwrap();
        let file = make(&cover, &d.path().join("icons"), "ludrift-steam-1").unwrap();
        let icon = image::open(&file).unwrap().into_rgba8();
        assert_eq!(icon.dimensions(), (SIZE, SIZE));
        assert_eq!(icon.get_pixel(0, 0).0[3], 0, "corner");
        assert_eq!(icon.get_pixel(SIZE / 2, 0).0, [10, 20, 30, 255]);
        assert_eq!(icon.get_pixel(SIZE / 2, SIZE / 2).0[3], 255);
        // made once; another cover is another file
        assert_eq!(
            make(&cover, &d.path().join("icons"), "ludrift-steam-1").unwrap(),
            file
        );
        let other = d.path().join("cover2.png");
        std::fs::copy(&cover, &other).unwrap();
        assert_ne!(
            make(&other, &d.path().join("icons"), "ludrift-steam-1").unwrap(),
            file
        );
        assert!(make(&d.path().join("none.png"), d.path(), "x").is_err());
    }
}
