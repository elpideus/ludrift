//! What you think of a game, out of 100: the first line of its page's Scores, set with a slider.

use crate::controls;
use crate::data::Library;
use crate::game_cards::{score_number, score_tint};
use crate::i18n::t;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{Icon, Sizable as _, button::ButtonVariants as _};
use gpui_kit::{
    App, Context, Entity, FontWeight, IntoElement, ParentElement, RenderOnce, WeakEntity, Window,
    div, prelude::*, px,
};

/// The line: the rating, and the slider that sets it.
#[derive(IntoElement)]
pub(crate) struct YourRating {
    game: i64,
    now: Option<u8>,
    library: WeakEntity<Library>,
}

impl YourRating {
    pub(crate) fn new(game: i64, now: Option<u8>, library: WeakEntity<Library>) -> YourRating {
        YourRating { game, now, library }
    }
}

/// The slider of one game's page.
struct Rate {
    slider: Entity<SliderState>,
    /// The rating the slider was last put at.
    known: Option<u8>,
    /// Where it's being dragged to.
    dragged: Option<u8>,
}

fn whole(value: SliderValue) -> u8 {
    value.end().round().clamp(0., 100.) as u8
}

fn place(rating: Option<u8>) -> f32 {
    f32::from(rating.unwrap_or(0))
}

impl Rate {
    fn new(
        game: i64,
        now: Option<u8>,
        library: WeakEntity<Library>,
        cx: &mut Context<Self>,
    ) -> Rate {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(place(now))
        });
        cx.subscribe(&slider, move |this, _, e: &SliderEvent, cx| {
            match e {
                SliderEvent::Change(v) => this.dragged = Some(whole(*v)),
                SliderEvent::Release(v) => {
                    let rating = whole(*v);
                    this.dragged = None;
                    this.known = Some(rating);
                    library
                        .update(cx, |l, cx| l.set_rating(game, Some(rating), cx))
                        .ok();
                }
            }
            cx.notify();
        })
        .detach();
        Rate {
            slider,
            known: now,
            dragged: None,
        }
    }
}

impl RenderOnce for YourRating {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let YourRating { game, now, library } = self;
        let rate = window.use_keyed_state(("your-rating", game as u64), cx, |_, cx| {
            Rate::new(game, now, library.clone(), cx)
        });
        // set or cleared elsewhere
        if rate.read(cx).known != now && rate.read(cx).dragged.is_none() {
            let slider = rate.update(cx, |r, _| {
                r.known = now;
                r.slider.clone()
            });
            slider.update(cx, |s, cx| s.set_value(place(now), window, cx));
        }
        let shown = rate.read(cx).dragged.or(now);
        let tint = shown.map_or(theme::text_dim(), |r| score_tint(r.into()));
        div()
            .id("your-rating")
            .flex()
            .items_center()
            .gap_3()
            .p_1p5()
            .child(
                div()
                    .w(px(60.))
                    .flex_none()
                    .child(score_number(shown.map(u32::from))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("your-rating"))
                            .when(now.is_some(), |d| {
                                d.child(
                                    controls::button("your-rating-clear")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(Lucide::X))
                                        .tooltip(t("your-rating-clear"))
                                        .on_click(move |_, _, cx| {
                                            library
                                                .update(cx, |l, cx| l.set_rating(game, None, cx))
                                                .ok();
                                        }),
                                )
                            }),
                    )
                    .child(
                        // room for half the thumb at each end
                        div().px_2().pb_1().cursor_pointer().child(
                            Slider::new(&rate.read(cx).slider)
                                .bg(tint)
                                .accessibility_label(t("your-rating")),
                        ),
                    ),
            )
    }
}
