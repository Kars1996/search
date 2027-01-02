use gpui::{
    Div, ElementId, FontWeight, MouseButton, Rgba, SharedString, Stateful, div, prelude::*, px,
    rgb, rgba, svg,
};

use crate::assets;
use crate::theme;

pub const MENU_ITEM: f32 = 44.;
const MENU_ROOM: f32 = 7.;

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

/// Marker only has the display font in this weight.
pub fn heading(size: f32) -> Div {
    div()
        .font_family(theme::DISPLAY)
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_size(px(size))
}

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

pub fn name_of<T: PartialEq>(choices: &[(T, &'static str)], value: &T) -> &'static str {
    choices
        .iter()
        .find_map(|(choice, name)| (choice == value).then_some(*name))
        .unwrap_or_default()
}

pub fn menu_height(items: usize) -> f32 {
    items as f32 * MENU_ITEM + 2. * MENU_ROOM
}

pub fn menu(items: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    div()
        .occlude()
        .p(px(MENU_ROOM - 1.))
        .rounded(px(22.))
        .border_1()
        .border_color(rgba(theme::EDGE))
        .bg(rgb(theme::MENU))
        .text_size(px(16.))
        .font_weight(FontWeight::MEDIUM)
        // A press next to a menu closes it, so one inside must not get there.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(items)
}

pub fn menu_item(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    is_on: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(MENU_ITEM))
        .px(px(14.))
        .rounded(px(16.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::EDGE)))
        .child(div().flex_1().min_w_0().truncate().child(name.into()))
        .when(is_on, |this| {
            this.child(colored_icon(assets::CHECK, 12., rgb(theme::INK)))
        })
}
