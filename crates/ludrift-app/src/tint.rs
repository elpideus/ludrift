//! The game page takes a colour from the bottom of its background picture (SPEC.md section 7): the
//! page behind the cards is tinted with it, never the buttons (they keep the accent). The tint is
//! kept dark on the dark colours and light on the light ones, so text stays readable.

use gpui_kit::Rgba;
use std::path::Path;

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
