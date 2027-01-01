//! Small things that more than one part of the window draws.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Div, FontWeight, HighlightStyle, ObjectFit, Pixels, RenderImage, Rgba,
    SharedString, div, img, linear, prelude::*, px, relative, rgb, rgba, svg,
};

use crate::previews::Look;
use crate::theme;

use super::layout::FIELD_HEIGHT;

pub fn icon(path: &'static str, size: f32) -> impl IntoElement {
    colored_icon(path, size, rgb(theme::DIM))
}

pub fn colored_icon(path: &'static str, size: f32, color: Rgba) -> impl IntoElement {
    svg()
        .path(path)
        .flex_none()
        .size(px(size))
        .text_color(color)
}

pub fn mark() -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(theme::ON_INK).into()),
        background_color: Some(rgb(theme::MARK).into()),
        ..HighlightStyle::default()
    }
}

/// Fills a place with a photo. A cutout is shown whole, on the opposite of its own brightness.
pub fn picture_in(
    place: Div,
    picture: Arc<RenderImage>,
    look: Look,
    radius: Pixels,
    room: Pixels,
) -> Div {
    let image = img(picture).size_full();
    match look {
        Look::Photo => place.child(image.object_fit(ObjectFit::Cover).rounded(radius)),
        Look::LightCutout => place.p(room).child(image),
        Look::DarkCutout => place.p(room).bg(rgb(theme::INK)).child(image),
    }
}

/// A round button without a background of its own.
pub fn round(size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::EDGE)))
}

/// A mark that slides along the bottom of the field while files are read.
pub fn reading_line(inset: f32) -> Div {
    div()
        .absolute()
        .top(px(FIELD_HEIGHT - 2.))
        .left(px(inset))
        .right(px(inset))
        .h(px(2.))
        .bg(rgba(theme::EDGE))
        .child(
            div()
                .absolute()
                .h_full()
                .w(relative(0.38))
                .bg(rgb(theme::MARK))
                .with_animation(
                    "reading",
                    Animation::new(Duration::from_secs(3))
                        .repeat()
                        .with_easing(linear),
                    |mark, time| {
                        let there_and_back = 1. - (time * 2. - 1.).abs();
                        mark.left(relative(there_and_back * 0.62))
                    },
                ),
        )
}

pub fn toast(text: SharedString) -> impl IntoElement {
    div()
        .absolute()
        .bottom(px(24.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .flex()
                .items_center()
                .h(px(52.))
                .px(px(24.))
                .rounded_full()
                .bg(rgb(theme::INK))
                .text_color(rgb(theme::ON_INK))
                .text_size(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .child(text),
        )
}
