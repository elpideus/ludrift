//! How things arrive: a quiet, breathing shape stands where something is still loading, and what
//! comes fades in over it. What is here already when it's first drawn is simply there.
//!
//! - [`picture`]: a picture, fetched and read only once it's near the view. When the one it shows
//!   changes, the old one stays until the new one can take its place.
//! - [`swap`]: anything else that loads (a card, a list): its shape first, then itself.
//! - [`bone`], [`lines`]: the shapes.

use crate::remote;
use crate::theme;
use gpui_kit::component::StyledExt as _;
use gpui_kit::{
    AnyElement, App, Bounds, ElementId, EntityId, Global, ImgResourceLoader, IntoElement,
    ObjectFit, Point, RenderOnce, Resource, SharedString, StyleRefinement, Styled, Window, canvas,
    div, img, prelude::*, px, relative,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long something takes to fade in.
const FADE: Duration = Duration::from_millis(260);
/// One breath of a shape.
const BREATH: f32 = 1.8;
/// How often a breathing shape is drawn: smooth enough, and light.
const BEAT: Duration = Duration::from_millis(40);

/// How far a fade that began at `start` is, 0 to 1, slowing towards its end.
fn far(start: Instant) -> f32 {
    let t = (start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.);
    1. - (1. - t).powi(3)
}

// ---- the shapes ----

/// Draws the breathing shapes' views again, all at one pace, while there are any.
#[derive(Default)]
struct Pulse {
    views: HashSet<EntityId>,
    beating: bool,
}
impl Global for Pulse {}

/// Draws the view again at the next beat.
fn beat(view: EntityId, cx: &mut App) {
    let pulse = cx.default_global::<Pulse>();
    pulse.views.insert(view);
    if std::mem::replace(&mut pulse.beating, true) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(BEAT).await;
            let more = cx.update(|cx| {
                let pulse = cx.default_global::<Pulse>();
                let views = std::mem::take(&mut pulse.views);
                pulse.beating = !views.is_empty();
                let more = pulse.beating;
                for v in views {
                    cx.notify(v);
                }
                more
            });
            if !more {
                break;
            }
        }
    })
    .detach();
}

/// How strong a shape is now: all of them breathe together.
fn breath() -> f32 {
    thread_local!(static EPOCH: Instant = Instant::now());
    let t = EPOCH.with(Instant::elapsed).as_secs_f32();
    0.7 + 0.3 * (t / BREATH * std::f32::consts::TAU).cos()
}

/// A shape where something is loading: as large as it's told to be.
#[derive(IntoElement)]
pub struct Bone {
    style: StyleRefinement,
}

pub fn bone() -> Bone {
    Bone {
        style: StyleRefinement::default(),
    }
}

impl Styled for Bone {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Bone {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let strength = if cx.reduce_motion() {
            0.8
        } else {
            beat(window.current_view(), cx);
            breath()
        };
        div()
            .rounded_md()
            .bg(theme::bone())
            .refine_style(&self.style)
            .opacity(strength)
    }
}

/// Lines of text to come: as many as there are widths (each a share of the room).
pub fn lines(widths: &[f32]) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .children(
            widths
                .iter()
                .map(|w| bone().h(px(11.)).w(relative(*w)).rounded_sm()),
        )
        .into_any_element()
}

// ---- something that loads ----

/// What a place has seen so far.
#[derive(Default)]
struct Waited {
    /// It was drawn while it loaded: what comes fades in.
    waited: bool,
    came: Option<Instant>,
}

/// A place that shows a shape while it loads, then what it loaded.
#[derive(IntoElement)]
pub struct Swap {
    id: ElementId,
    content: Option<AnyElement>,
    shape: Box<dyn FnOnce() -> AnyElement>,
    style: StyleRefinement,
}

/// `content` once it's here (`None`: it's loading, and `shape` stands for it).
pub fn swap(
    id: impl Into<ElementId>,
    content: Option<AnyElement>,
    shape: impl FnOnce() -> AnyElement + 'static,
) -> Swap {
    Swap {
        id: id.into(),
        content,
        shape: Box::new(shape),
        style: StyleRefinement::default(),
    }
}

impl Styled for Swap {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Swap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| Waited::default());
        let still = cx.reduce_motion();
        let place = div().refine_style(&self.style);
        let Some(content) = self.content else {
            state.update(cx, |s, _| {
                *s = Waited {
                    waited: true,
                    came: None,
                }
            });
            return place.child((self.shape)());
        };
        let start = state.update(cx, |s, _| {
            if s.waited && !still && s.came.is_none() {
                s.came = Some(Instant::now());
            }
            s.came
        });
        match start.map(far) {
            Some(t) if t < 1. => {
                window.request_animation_frame();
                place
                    .relative()
                    .child(div().h_full().opacity(t).child(content))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .opacity(1. - t)
                            .child((self.shape)()),
                    )
            }
            _ => place.child(content),
        }
    }
}

// ---- pictures ----

thread_local! {
    /// The pictures read so far: one of these is here at once.
    static READ: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
}

/// What a picture's place shows, from one frame to the next.
#[derive(Default)]
struct Shown {
    /// Near enough to the view to be fetched.
    near: bool,
    /// It was drawn before its picture was here.
    waited: bool,
    front: Option<PathBuf>,
    /// The one it takes the place of, while it fades in.
    back: Option<PathBuf>,
    since: Option<Instant>,
}

/// A picture's place.
#[derive(IntoElement)]
pub struct Picture {
    id: ElementId,
    /// A file, or a web address. `None`: it isn't known yet.
    source: Option<SharedString>,
    fit: ObjectFit,
    style: StyleRefinement,
    fetches: bool,
    plain: bool,
    or: Option<AnyElement>,
}

/// A picture, from a file or a web address, filling its place. Its id says which place it is: when
/// the picture there changes, the new one fades in over the old one.
pub fn picture(id: impl Into<ElementId>, source: Option<impl Into<SharedString>>) -> Picture {
    Picture {
        id: id.into(),
        source: source.map(Into::into),
        fit: ObjectFit::Cover,
        style: StyleRefinement::default(),
        fetches: true,
        plain: false,
        or: None,
    }
}

impl Picture {
    pub fn fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }

    /// Something else fetches its web address, and gives the file once it's here.
    pub fn given(mut self) -> Self {
        self.fetches = false;
        self
    }

    /// Nothing stands for it while it loads (a logo, over other art).
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    /// What shows when there is no such picture.
    pub fn or(mut self, other: impl IntoElement) -> Self {
        self.or = Some(other.into_any_element());
        self
    }
}

impl Styled for Picture {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// How far a picture is.
enum Stage {
    Coming,
    Here(PathBuf),
    Failed,
}

/// The file of a picture, read.
fn read(path: &str, window: &mut Window, cx: &mut App) -> Stage {
    let path = Path::new(path);
    match window.use_asset::<ImgResourceLoader>(&Resource::Path(Arc::from(path)), cx) {
        None => Stage::Coming,
        Some(Ok(_)) => {
            READ.with_borrow_mut(|r| r.insert(path.to_path_buf()));
            Stage::Here(path.to_path_buf())
        }
        Some(Err(_)) => Stage::Failed,
    }
}

/// Whether a place at `at` is in the window, or a scroll away from it.
fn near(at: Bounds<gpui_kit::Pixels>, window: &Window) -> bool {
    let size = window.viewport_size();
    let view = Bounds {
        origin: Point::default(),
        size,
    };
    at.intersects(&view.dilate(size.height * 0.6))
}

impl RenderOnce for Picture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| Shown::default());
        let source = self.source.filter(|s| !s.is_empty());
        let web = source.as_ref().is_some_and(|s| s.starts_with("http"));
        // read before: it's here at once
        let known = source.as_ref().is_some_and(|s| {
            let file = if web {
                remote::here(s, cx)
            } else {
                Some(s.to_string())
            };
            file.is_some_and(|f| READ.with_borrow(|r| r.contains(Path::new(&f))))
        });
        let close = known || state.read(cx).near;
        let stage = match &source {
            None => Stage::Coming,
            Some(_) if !close => Stage::Coming,
            Some(s) if web && !self.fetches => match remote::here(s, cx) {
                Some(file) => read(&file, window, cx),
                None => Stage::Coming,
            },
            Some(s) if web => match remote::fetch(s, cx) {
                remote::Stage::Coming => Stage::Coming,
                remote::Stage::Failed => Stage::Failed,
                remote::Stage::Here(p) => read(&p.path, window, cx),
            },
            Some(s) => read(s, window, cx),
        };
        let still = cx.reduce_motion();
        let failed = matches!(stage, Stage::Failed);
        let (front, back, since) = state.update(cx, |s, _| {
            match stage {
                Stage::Here(file) => {
                    if s.front.as_ref() != Some(&file) {
                        s.back = s.front.replace(file);
                        let fades = (s.waited || s.back.is_some()) && !still;
                        s.since = fades.then(Instant::now);
                    }
                }
                // the old one isn't this one
                Stage::Failed => {
                    s.front = None;
                    s.back = None;
                }
                Stage::Coming => s.waited = true,
            }
            (s.front.clone(), s.back.clone(), s.since)
        });
        let t = since.map_or(1., far);
        if t < 1. {
            window.request_animation_frame();
        } else if back.is_some() {
            state.update(cx, |s, _| s.back = None);
        }
        let corners = self.style.corner_radii.clone();
        let covers = matches!(self.fit, ObjectFit::Cover);
        let fit = move || match self.fit {
            ObjectFit::Fill => ObjectFit::Fill,
            ObjectFit::Contain => ObjectFit::Contain,
            ObjectFit::Cover => ObjectFit::Cover,
            ObjectFit::ScaleDown => ObjectFit::ScaleDown,
            ObjectFit::None => ObjectFit::None,
        };
        let layer = |file: PathBuf, strength: f32| {
            let mut i = img(file).absolute().inset_0().size_full().object_fit(fit());
            i.style().corner_radii = corners.clone();
            i.opacity(strength)
        };
        let place = div().relative().size_full().refine_style(&self.style);
        let place = if front.is_none() || (t < 1. && back.is_none()) {
            if failed {
                match self.or {
                    Some(or) => place.child(or),
                    None if self.plain => place,
                    // no picture: its place, still
                    None => {
                        let mut empty = div().absolute().inset_0().bg(theme::control());
                        empty.style().corner_radii = corners.clone();
                        place.child(empty)
                    }
                }
            } else if self.plain {
                place
            } else {
                let mut shape = bone().rounded_none();
                shape.style().corner_radii = corners.clone();
                place.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(1. - if front.is_some() { t } else { 0. })
                        .child(shape.size_full()),
                )
            }
        } else {
            place
        };
        // where a picture shows whole, the old one would stick out behind the new one
        let under = if covers { 1. } else { 1. - t };
        place
            .children(back.filter(|_| t < 1.).map(|b| layer(b, under)))
            .children(front.map(|f| layer(f, t)))
            .when(!close, |d| {
                d.child(
                    canvas(
                        move |at, window, cx| {
                            if near(at, window) {
                                // (a change made while drawing doesn't draw again by itself)
                                window.defer(cx, move |_, cx| {
                                    state.update(cx, |s, cx| {
                                        s.near = true;
                                        cx.notify();
                                    })
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

/// A picture as large as its own shape asks (`sized` says how large, from its own width and height),
/// fading in once it's read: a logo. Nothing stands for it meanwhile; `or` shows when there is no such picture.
#[derive(IntoElement)]
pub struct Loose {
    id: ElementId,
    file: SharedString,
    sized: Box<dyn FnOnce(gpui_kit::Img, (f32, f32)) -> gpui_kit::Img>,
    or: AnyElement,
}

pub fn loose(
    id: impl Into<ElementId>,
    file: impl Into<SharedString>,
    or: impl IntoElement,
    sized: impl FnOnce(gpui_kit::Img, (f32, f32)) -> gpui_kit::Img + 'static,
) -> Loose {
    Loose {
        id: id.into(),
        file: file.into(),
        sized: Box::new(sized),
        or: or.into_any_element(),
    }
}

impl RenderOnce for Loose {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| Waited::default());
        let file = match self.file.starts_with("http") {
            true => match remote::fetch(&self.file, cx) {
                remote::Stage::Coming => None,
                remote::Stage::Failed => return self.or,
                remote::Stage::Here(p) => Some(p.path),
            },
            false => Some(self.file.to_string()),
        };
        let stage = file.map_or(Stage::Coming, |f| read(&f, window, cx));
        let still = cx.reduce_motion();
        match stage {
            Stage::Failed => self.or,
            Stage::Coming => {
                state.update(cx, |s, _| s.waited = true);
                div().into_any_element()
            }
            Stage::Here(file) => {
                let t = state
                    .update(cx, |s, _| {
                        if s.waited && !still && s.came.is_none() {
                            s.came = Some(Instant::now());
                        }
                        s.came
                    })
                    .map_or(1., far);
                if t < 1. {
                    window.request_animation_frame();
                }
                let own = window
                    .use_asset::<ImgResourceLoader>(&Resource::Path(Arc::from(&*file)), cx)
                    .and_then(Result::ok)
                    .map(|i| i.size(0))
                    .map_or((0., 0.), |s| (s.width.0 as f32, s.height.0 as f32));
                (self.sized)(img(file), own).opacity(t).into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_ends_and_never_overshoots() {
        let now = Instant::now();
        assert!(far(now) < 0.5);
        assert_eq!(far(now - FADE), 1.);
        assert_eq!(far(now - FADE * 20), 1.);
        let b = breath();
        assert!((0.39..=1.01).contains(&b));
    }
}
