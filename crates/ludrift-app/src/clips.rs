//! The Clips page: screenshots and recordings per game (`clips list`). A screenshot opens big in the
//! page (← and → move, Esc closes); a recording opens in the desktop's video player.

use crate::controls;
use crate::data;
use crate::fade;
use crate::i18n::{t, tf};
use crate::pages::open;
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, FocusHandle, FontWeight, IntoElement, KeyDownEvent, ObjectFit,
    ParentElement, Render, SharedString, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What `clips list` gives for one game.
#[derive(Clone, Debug, Deserialize)]
pub struct Group {
    pub game: String,
    pub folders: Vec<PathBuf>,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Clip {
    pub path: PathBuf,
    /// "screenshot" or "video".
    pub kind: String,
    pub taken: i64,
    pub size_bytes: u64,
    pub thumbnail: Option<PathBuf>,
}

impl Clip {
    fn is_video(&self) -> bool {
        self.kind == "video"
    }
}

/// How many clips a game shows before "Show all".
const FIRST: usize = 24;
/// A tile's size: 16:9.
const TILE_W: f32 = 208.;
const TILE_H: f32 = 117.;

pub struct ClipsPage {
    engine: Arc<Engine>,
    groups: Vec<Group>,
    loading: bool,
    error: Option<String>,
    /// The screenshot shown big: (group, clip).
    viewing: Option<(usize, usize)>,
    /// Games showing all their clips.
    expanded: HashSet<usize>,
    /// Recordings' thumbnails; `None` inside: asked, or none can be made (no ffmpeg).
    thumbs: HashMap<PathBuf, Option<PathBuf>>,
    focus: FocusHandle,
}

impl ClipsPage {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> ClipsPage {
        let page = ClipsPage {
            engine,
            groups: Vec::new(),
            loading: true,
            error: None,
            viewing: None,
            expanded: HashSet::new(),
            thumbs: HashMap::new(),
            focus: cx.focus_handle(),
        };
        page.reload(cx);
        page
    }

    /// Reads the clips again (each time the page opens).
    pub fn reload(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "clips.list",
            Value::Null,
            cx,
            |this: &mut ClipsPage, result: Result<Vec<Group>, String>, cx| {
                this.loading = false;
                match result {
                    Ok(groups) => {
                        this.groups = groups;
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e),
                }
                if this.viewing.is_some_and(|(g, c)| this.clip(g, c).is_none()) {
                    this.viewing = None;
                }
                this.want_thumbnails(cx);
                cx.notify();
            },
        );
    }

    fn clip(&self, group: usize, clip: usize) -> Option<&Clip> {
        self.groups.get(group)?.clips.get(clip)
    }

    /// Asks for the thumbnails of the recordings shown (one at a time, newest first).
    fn want_thumbnails(&mut self, cx: &mut Context<Self>) {
        let next = self.groups.iter().enumerate().find_map(|(gi, g)| {
            let shown = if self.expanded.contains(&gi) {
                g.clips.len()
            } else {
                FIRST
            };
            g.clips
                .iter()
                .take(shown)
                .find(|c| {
                    c.is_video() && c.thumbnail.is_none() && !self.thumbs.contains_key(&c.path)
                })
                .map(|c| c.path.clone())
        });
        let Some(path) = next else { return };
        self.thumbs.insert(path.clone(), None);
        data::call(
            &self.engine,
            "clips.thumbnail",
            json!({ "path": path }),
            cx,
            move |this: &mut ClipsPage, result: Result<PathBuf, String>, cx| {
                match result {
                    Ok(thumb) => {
                        this.thumbs.insert(path, Some(thumb));
                        this.want_thumbnails(cx);
                    }
                    // no ffmpeg: don't ask for the others
                    Err(e) if e.contains("ffmpeg") && e.contains("installed") => {}
                    Err(_) => this.want_thumbnails(cx),
                }
                cx.notify();
            },
        );
    }

    fn open_folder(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "clips.folder",
            Value::Null,
            cx,
            |_: &mut ClipsPage, result: Result<PathBuf, String>, _| {
                if let Ok(dir) = result {
                    open(&dir.to_string_lossy());
                }
            },
        );
    }

    fn click(&mut self, group: usize, clip: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.clip(group, clip) else {
            return;
        };
        if c.is_video() {
            open(&c.path.to_string_lossy());
        } else {
            self.viewing = Some((group, clip));
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// The next or previous screenshot of the same game (recordings are skipped).
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some((g, c)) = self.viewing else { return };
        let clips = &self.groups[g].clips;
        let order: Box<dyn Iterator<Item = usize>> = if forward {
            Box::new(c + 1..clips.len())
        } else {
            Box::new((0..c).rev())
        };
        if let Some(next) = order.into_iter().find(|&i| !clips[i].is_video()) {
            self.viewing = Some((g, next));
            cx.notify();
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => {
                self.viewing = None;
                cx.notify();
            }
            "left" => self.step(false, cx),
            "right" => self.step(true, cx),
            _ => {}
        }
    }

    fn tile(
        &self,
        gi: usize,
        ci: usize,
        c: &Clip,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let file = if c.is_video() {
            c.thumbnail
                .clone()
                .or_else(|| self.thumbs.get(&c.path).cloned().flatten())
        } else {
            Some(c.thumbnail.clone().unwrap_or_else(|| c.path.clone()))
        };
        let file = file.map(|p| p.to_string_lossy().into_owned());
        let picture = fade::picture("picture", file)
            .absolute()
            .inset_0()
            .rounded_lg()
            // (a recording's may never come: nothing stands for it)
            .when(c.is_video(), fade::Picture::plain);
        div()
            .id(("clip", gi * 100_000 + ci))
            .relative()
            .w(px(TILE_W))
            .h(px(TILE_H))
            .flex_none()
            .rounded_lg()
            .overflow_hidden()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            .cursor_pointer()
            .hover(|s| s.border_color(theme::accent()))
            .on_click(cx.listener(move |this, _, window, cx| this.click(gi, ci, window, cx)))
            .child(picture)
            .when(c.is_video(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(36.))
                                .rounded_full()
                                .bg(gpui_kit::rgba(0x0000_00a0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Play)
                                        .small()
                                        .text_color(gpui_kit::white()),
                                ),
                        ),
                )
            })
    }

    fn group_view(&self, gi: usize, g: &Group, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let all = self.expanded.contains(&gi);
        let shown = if all {
            g.clips.len()
        } else {
            FIRST.min(g.clips.len())
        };
        let tiles: Vec<_> = g
            .clips
            .iter()
            .take(shown)
            .enumerate()
            .map(|(ci, c)| self.tile(gi, ci, c, cx))
            .collect();
        let folder = g.folders.first().cloned();
        let more = g.clips.len() - shown;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        controls::line(("clips-name", gi), g.game.clone())
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(g.clips.len().to_string()),
                    )
                    .children(folder.map(|f| {
                        controls::button(("clips-folder", gi))
                            .xsmall()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .tooltip(t("clips-show-in-folder"))
                            .on_click(move |_, _, _| open(&f.to_string_lossy()))
                    })),
            )
            .child(div().flex().flex_wrap().gap_2().children(tiles))
            .when(more > 0, |d| {
                d.child(
                    div().child(
                        controls::button(("clips-more", gi))
                            .small()
                            .ghost()
                            .label(tf("clips-show-all", &[("count", g.clips.len().into())]))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.expanded.insert(gi);
                                this.want_thumbnails(cx);
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    /// A screenshot, big, over the page.
    fn viewer(&self, g: usize, c: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let group = self.groups.get(g)?;
        let clip = group.clips.get(c)?;
        let path = clip.path.clone();
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let has_prev = group.clips[..c].iter().any(|x| !x.is_video());
        let has_next = group.clips[c + 1..].iter().any(|x| !x.is_video());
        let meta = format!(
            "{} · {}",
            data::date(clip.taken),
            data::size(clip.size_bytes)
        );
        let side = |id: &'static str, icon: IconName, enabled: bool, forward: bool| {
            div()
                .w(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |d| {
                    d.child(
                        controls::button(id)
                            .ghost()
                            .icon(icon)
                            .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx))),
                    )
                })
        };
        Some(
            div()
                .id("clip-viewer")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key))
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(theme::island())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .child(
                            controls::line("clip-viewer-name", group.game.clone())
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme::text_dim())
                                .child(meta),
                        )
                        .child(div().flex_1())
                        .child(
                            controls::button("clip-open")
                                .small()
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .label(t("clips-open"))
                                .on_click(move |_, _, _| open(&path.to_string_lossy())),
                        )
                        .child(
                            controls::button("clip-folder")
                                .small()
                                .ghost()
                                .icon(IconName::FolderOpen)
                                .label(t("clips-show-in-folder"))
                                .on_click(move |_, _, _| open(&folder.to_string_lossy())),
                        )
                        .child(
                            controls::button("clip-close")
                                .small()
                                .ghost()
                                .icon(Icon::new(gpui_kit::assets::IconName::X))
                                .tooltip(t("clips-close"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.viewing = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .pb_4()
                        .child(side("clip-prev", IconName::ChevronLeft, has_prev, false))
                        .child(
                            div().flex_1().h_full().min_w_0().child(
                                fade::picture(
                                    "clip-shown",
                                    Some(clip.path.to_string_lossy().into_owned()),
                                )
                                .fit(ObjectFit::Contain)
                                .plain(),
                            ),
                        )
                        .child(side("clip-next", IconName::ChevronRight, has_next, true)),
                )
                .into_any_element(),
        )
    }
}

impl Render for ClipsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count: usize = self.groups.iter().map(|g| g.clips.len()).sum();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .pt_4()
            .pb_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("clips-title")),
            )
            .when(count > 0, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(SharedString::from(count.to_string())),
                )
            })
            .child(div().flex_1())
            .child(
                controls::button("clips-open-folder")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .label(t("clips-open-folder"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_folder(cx))),
            );
        let body = if let Some(e) = &self.error {
            // the engine's words, as they come
            message(t("clips-unread"), e.clone())
        } else if !self.loading && self.groups.is_empty() {
            message(t("clips-none"), t("clips-none-text").to_string())
        } else {
            let groups = (!self.loading).then(|| {
                let groups: Vec<_> = self
                    .groups
                    .iter()
                    .enumerate()
                    .map(|(gi, g)| self.group_view(gi, g, cx))
                    .collect();
                column().children(groups).into_any_element()
            });
            div()
                .id("clips-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(fade::swap("clips", groups, shape))
                .into_any_element()
        };
        let viewer = self.viewing.and_then(|(g, c)| self.viewer(g, c, cx));
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_2xl()
            .overflow_hidden()
            .bg(theme::island())
            .child(header)
            .child(body)
            .children(viewer)
    }
}

/// The games, one under another.
fn column() -> gpui_kit::Div {
    div().flex().flex_col().gap_6().px_4().pb_4()
}

/// The clips to come: two games, each with its name over a few tiles.
fn shape() -> AnyElement {
    let game = |name: f32, tiles: usize| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(22.))
                    .child(fade::bone().h(px(12.)).w(px(name)).rounded_sm()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children((0..tiles).map(|_| {
                        fade::bone()
                            .w(px(TILE_W))
                            .h(px(TILE_H))
                            .flex_none()
                            .rounded_lg()
                    })),
            )
    };
    column()
        .child(game(96., 8))
        .child(game(144., 4))
        .into_any_element()
}

fn message(title: &'static str, text: String) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .p_4()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(theme::text_dim())
                .child(text),
        )
        .into_any_element()
}
