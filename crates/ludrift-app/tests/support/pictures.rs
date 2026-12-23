//! Pretend pictures to choose from, for the dialog that picks a game's: painted here, no network and
//! no key. `SHOT_DIALOG=pictures` draws it, `pictures-tab` the same as a tab of the game's settings;
//! with `-loading`, `-none`, `-no-key` or `-failed` after either, what stands for them.

use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use image::{Rgba, RgbaImage};
use ludrift_app::pictures::Pictures;
use ludrift_core::Engine;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// How many there are of a kind.
const COUNT: usize = 130;

/// The styles, sizes and painted size of a kind.
type Painted = (&'static [&'static str], &'static [(u32, u32)], (u32, u32));

fn painted(kind: &str) -> Painted {
    match kind {
        "cover" => (
            &["alternate", "white_logo", "no_logo", "blurred", "material"],
            &[(600, 900), (660, 930), (342, 482)],
            (120, 180),
        ),
        "hero" => (
            &["alternate", "blurred", "material"],
            &[(1920, 620), (3840, 1240)],
            (288, 93),
        ),
        "logo" => (
            &["official", "white", "black", "custom"],
            &[(1280, 597), (640, 180), (900, 900)],
            (180, 60),
        ),
        _ => (
            &["official", "custom"],
            &[(256, 256), (512, 512), (64, 64)],
            (64, 64),
        ),
    }
}

/// A picture for a place in the list: a sky, a sun and hills, or a word's bars for a logo.
fn paint(kind: &str, n: usize, style: &str, (w, h): (u32, u32)) -> RgbaImage {
    let hue = |k: usize| ((n * 67 + k * 90) % 200) as u8 + 30;
    let (a, b, c) = (hue(0), hue(1), hue(2));
    RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        if kind == "logo" {
            let ink = match style {
                "white" => Rgba([255, 255, 255, 255]),
                "black" => Rgba([0, 0, 0, 255]),
                _ => Rgba([a, b, c, 255]),
            };
            let letter = (fx * 7.).fract() < 0.7 && (0.25..0.75).contains(&fy);
            return if letter { ink } else { Rgba([0; 4]) };
        }
        let sun = (fx - 0.3 - (n % 5) as f32 * 0.1).hypot((fy - 0.3) * h as f32 / w as f32) < 0.13;
        let hill = fy > 0.7 + 0.1 * (fx * 9. + n as f32).sin();
        match (sun, hill) {
            (true, _) => Rgba([250, 230, 190, 255]),
            (_, true) => Rgba([a / 3, b / 3, c / 3, 255]),
            _ => {
                let shade = |v: u8| (f32::from(v) * (1. - fy * 0.5)) as u8;
                Rgba([shade(a), shade(b), shade(c), 255])
            }
        }
    })
}

/// `art.options`: those that match, a page of them, painted into `dir`.
fn options(dir: &Path, input: &Value) -> Value {
    let kind = input["kind"].as_str().unwrap_or("cover");
    let (styles, sizes, small) = painted(kind);
    let asked = |field: &str, value: &str| {
        let list = input[field].as_array();
        list.is_none_or(|l| l.is_empty() || l.iter().any(|v| v == value))
    };
    let all: Vec<Value> = (0..COUNT)
        .filter_map(|n| {
            let (w, h) = sizes[n % sizes.len()];
            let style = styles[(n / 2) % styles.len()];
            let language = ["en", "en", "en", "ru", "en", "it", "ar"][n % 7];
            let moves = n % 9 == 4;
            let there = asked("styles", style)
                && asked("dimensions", &format!("{w}x{h}"))
                && asked("languages", language)
                && asked("types", if moves { "animated" } else { "static" });
            let author = ["Someone", "A painter with quite a long name", "nn"][n % 3];
            there.then(|| {
                json!({ "n": n, "url": dir.join(format!("{kind}-{n}.png")), "style": style,
                    "width": w, "height": h, "language": language, "animated": moves,
                    "mime": if moves { "image/webp" } else { "image/png" },
                    "author": author })
            })
        })
        .collect();
    let (page, limit) = (input["page"].as_u64().unwrap_or(0) as usize, 50);
    let total = all.len();
    let pictures: Vec<Value> = all
        .into_iter()
        .skip(page * limit)
        .take(limit)
        .map(|mut p| {
            let n = p["n"].as_u64().unwrap_or(0) as usize;
            let file = dir.join(format!("{kind}-{n}.png"));
            let style = p["style"].as_str().unwrap_or("").to_string();
            paint(kind, n, &style, small).save(&file).ok();
            // (a pretend animated one has no video to take a frame from)
            p["thumb"] = match p["animated"] == true {
                true => json!("/nonexistent/thumb.webm"),
                false => json!(file),
            };
            p
        })
        .collect();
    json!({ "pictures": pictures, "page": page, "total": total,
        "more": (page + 1) * limit < total, "languages": ["en", "it", "ru", "ar"],
        "every_language": true })
}

/// Has pretend answers stand for the engine's; `state`: what the dialog's name ends with.
pub fn rehearse(dialog: &str, cx: &mut App) {
    let dir = tempfile::tempdir().expect("a folder for the pretend pictures");
    let state = dialog
        .trim_start_matches("pictures")
        .trim_start_matches("-tab")
        .to_string();
    ludrift_app::pictures::rehearse(
        move |action, input| {
            let answer = match (action, state.as_str()) {
                ("art.shown", _) => Ok(json!({
                    "cover": { "from": "hand", "picture": dir.path().join("cover-2.png") },
                    "hero": { "from": "store", "picture": "/nonexistent/hero.jpg" },
                    "logo": { "from": "store", "picture": null },
                    "icon": { "from": "steamgriddb", "picture": dir.path().join("icon-0.png") } })),
                ("art.settings", _) => Ok(json!({ "steamgriddb_key": state != "-no-key" })),
                ("art.options", "-loading") => return None,
                ("art.options", "-no-key") => {
                    Err("Give a SteamGridDB key in Settings first.".to_string())
                }
                ("art.options", "-failed") => {
                    Err("SteamGridDB isn't working right now (error 503).".to_string())
                }
                ("art.options", "-none") => Ok(json!({ "pictures": [], "total": 0 })),
                ("art.options", _) => Ok(options(dir.path(), input)),
                _ => Ok(Value::Null),
            };
            Some(answer)
        },
        cx,
    );
}

/// The tab, on a settings window's ground, scrolled by it.
pub struct Tab(Entity<Pictures>);

impl Tab {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> Tab {
        Tab(cx.new(|cx| Pictures::embedded(engine, 1, "Cuphead".into(), cx)))
    }
}

impl Render for Tab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tab")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .bg(ludrift_app::theme::flyout())
            .text_color(ludrift_app::theme::text())
            .font_family(ludrift_app::theme::ui_font())
            .child(self.0.clone())
    }
}
