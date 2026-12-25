//! The game page takes a colour from the bottom of its background picture (SPEC.md section 7): the
//! page behind the cards is tinted with it, never the buttons (they keep the accent). The tint is
//! kept dark on the dark colours and light on the light ones, so text stays readable.
//!
//! And a logo of one dark ink is drawn in a light one where the art has faded into a dark page (the
//! other way round on a light page): [`logo_on`].

use gpui_kit::Rgba;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

/// The average colour of a picture's bottom part (where it meets the page), as 0xRRGGBB. `None`:
/// the file isn't a picture that reads.
pub fn of(path: &Path) -> Option<u32> {
    let img = image::open(path).ok()?.into_rgb8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    // the bottom sixth, a pixel in every few
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    let step = (w.max(h) / 200).max(1);
    for y in (h - h / 6..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            let p = img.get_pixel(x, y).0;
            r += u64::from(p[0]);
            g += u64::from(p[1]);
            b += u64::from(p[2]);
            n += 1;
        }
    }
    let n = n.max(1);
    Some(((r / n) << 16 | (g / n) << 8 | (b / n)) as u32)
}

/// Lightness and saturation of a colour (0 to 1), and its hue (0 to 360).
fn hsl(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (
        ((c >> 16) & 0xff) as f32 / 255.,
        ((c >> 8) & 0xff) as f32 / 255.,
        (c & 0xff) as f32 / 255.,
    );
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.;
    let d = max - min;
    if d == 0. {
        return (0., 0., l);
    }
    let s = d / (1. - (2. * l - 1.).abs());
    let h = if max == r {
        60. * (((g - b) / d) % 6.)
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    ((h + 360.) % 360., s, l)
}

fn rgb_of(h: f32, s: f32, l: f32) -> Rgba {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - ((h / 60.) % 2. - 1.).abs());
    let m = l - c / 2.;
    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    Rgba {
        r: r + m,
        g: g + m,
        b: b + m,
        a: 1.,
    }
}

/// The page's colour: the island's, tinted with the picture's colour, its lightness held where text
/// stays readable (dark: 6 to 14 %; light: 92 to 97 %) and its colour toned down.
pub fn page(island: Rgba, tint: Option<u32>, light: bool) -> Rgba {
    let Some(t) = tint else {
        return island;
    };
    let (h, s, l) = hsl(t);
    let s = (s * 0.6).min(0.45);
    let l = if light {
        (0.92 + l * 0.05).min(0.97)
    } else {
        (0.06 + l * 0.08).min(0.14)
    };
    rgb_of(h, s, l)
}

/// How much of a logo has to be lost on the page for it to be drawn in the other ink: one with an
/// outline, or a second colour, reads as it is.
const LOST: f32 = 0.92;

/// A logo's file, as it reads on a page of dark colours (else light ones): the same one, or a copy in
/// `cache` in the opposite ink, when nearly all of it is as dark (as light) as the page.
pub fn logo_on(dark: bool, logo: &Path, cache: &Path) -> PathBuf {
    turned(dark, logo, cache).unwrap_or_else(|| logo.to_path_buf())
}

fn turned(dark: bool, logo: &Path, cache: &Path) -> Option<PathBuf> {
    let mut name = std::collections::hash_map::DefaultHasher::new();
    let changed = std::fs::metadata(logo).and_then(|m| m.modified()).ok()?;
    (logo, changed, dark).hash(&mut name);
    let file = cache.join(format!("{:016x}.png", name.finish()));
    if file.is_file() {
        return Some(file);
    }
    let mut picture = image::open(logo).ok()?.into_rgba8();
    let of = |p: &image::Rgba<u8>| {
        let [r, g, b, _] = p.0.map(u32::from);
        hsl(r << 16 | g << 8 | b)
    };
    let (mut all, mut lost) = (0f32, 0f32);
    for p in picture.pixels().filter(|p| p.0[3] > 60) {
        let (_, _, l) = of(p);
        let ink = f32::from(p.0[3]);
        all += ink;
        if (dark && l < 0.3) || (!dark && l > 0.8) {
            lost += ink;
        }
    }
    if all == 0. || lost / all < LOST {
        return None;
    }
    for p in picture.pixels_mut() {
        let (h, s, l) = of(p);
        let c = rgb_of(h, s * 0.5, 1. - l);
        let part = |v: f32| (v * 255.).round() as u8;
        p.0 = [part(c.r), part(c.g), part(c.b), p.0[3]];
    }
    std::fs::create_dir_all(cache).ok()?;
    let half = file.with_extension("part");
    picture
        .save_with_format(&half, image::ImageFormat::Png)
        .ok()?;
    std::fs::rename(&half, &file).ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lightness(c: Rgba) -> f32 {
        (c.r.max(c.g).max(c.b) + c.r.min(c.g).min(c.b)) / 2.
    }

    #[test]
    fn the_page_takes_the_colour_but_stays_readable() {
        let island = gpui_kit::rgb(0x171717);
        assert_eq!(page(island, None, false), island);
        // a bright orange picture: the page goes dark orange, never bright
        let warm = page(island, Some(0xff8800), false);
        assert!(lightness(warm) <= 0.141);
        assert!(warm.r > warm.b, "it keeps the colour");
        // white at the bottom: still dark
        assert!(lightness(page(island, Some(0xffffff), false)) <= 0.141);
        // light colours: light, whatever the picture
        assert!(lightness(page(island, Some(0x000000), true)) >= 0.919);
        assert!(lightness(page(island, Some(0x2040ff), true)) >= 0.919);
    }

    #[test]
    fn a_logo_is_never_lost_on_the_page() {
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("logos");
        // words of one ink on nothing, a third of them in another when there are two
        let logo = |name: &str, one: [u8; 3], two: [u8; 3]| {
            let file = d.path().join(name);
            image::RgbaImage::from_fn(90, 30, |x, y| {
                let [r, g, b] = if x < 60 { one } else { two };
                image::Rgba([r, g, b, if y < 20 { 255 } else { 0 }])
            })
            .save(&file)
            .unwrap();
            file
        };
        let ink = |file: &Path| {
            let p = image::open(file).unwrap().into_rgba8().get_pixel(5, 5).0;
            lightness(gpui_kit::rgb(
                u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]),
            ))
        };
        let (brown, white, red) = ([42, 18, 8], [255; 3], [230, 20, 20]);
        let dark = logo("dark.png", brown, brown);
        let turned = logo_on(true, &dark, &cache);
        assert_ne!(turned, dark);
        assert!(ink(&turned) > 0.85);
        // around the words there's still nothing
        let picture = image::open(&turned).unwrap().into_rgba8();
        assert_eq!(picture.get_pixel(5, 25).0[3], 0);
        assert_eq!(logo_on(true, &dark, &cache), turned, "made once");
        assert_eq!(logo_on(false, &dark, &cache), dark);
        let light = logo("light.png", white, white);
        assert_eq!(logo_on(true, &light, &cache), light);
        assert!(ink(&logo_on(false, &light, &cache)) < 0.15);
        // two inks, or a colour: as it is
        for (name, one, two) in [("two.png", brown, white), ("red.png", red, red)] {
            let file = logo(name, one, two);
            assert_eq!(logo_on(true, &file, &cache), file);
            assert_eq!(logo_on(false, &file, &cache), file);
        }
        let none = d.path().join("none.png");
        assert_eq!(logo_on(true, &none, &cache), none);
    }

    #[test]
    fn the_colour_comes_from_the_bottom() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("hero.png");
        // red on top, blue at the bottom
        let img = image::RgbImage::from_fn(60, 60, |_, y| {
            if y < 50 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        img.save(&file).unwrap();
        assert_eq!(of(&file), Some(0x0000ff));
        assert_eq!(of(&d.path().join("none.png")), None);
        assert_eq!(hsl(0xff0000).0, 0.);
    }
}
