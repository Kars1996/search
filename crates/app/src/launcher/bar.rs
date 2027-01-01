//! The top of the panel: what it is dragged by, the kinds, the order and the window buttons.

use std::time::Instant;

use gpui::{
    ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, Stateful, Window, div,
    point, prelude::*, px, rgb, rgba,
};

use crate::assets;
use crate::theme;

use super::layout::Layout;
use super::parts::{colored_icon, icon, round};
use super::{Hold, KINDS, Launcher, SORTS};

const HANDLE_HEIGHT: f32 = 132.;

impl Launcher {
    /// The empty space at the top, which moves the panel like the title bar of a window.
    pub(super) fn render_handle(&self, layout: Layout, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HANDLE_HEIGHT))
            .opacity(layout.panel_only())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|launcher, event: &MouseDownEvent, window, cx| {
                    if event.click_count == 2 {
                        launcher.toggle_full(window, cx);
                    } else if !launcher.is_full {
                        let mouse = event.position;
                        launcher.take(
                            Hold::Panel(point(
                                f32::from(mouse.x) - launcher.offset.x,
                                f32::from(mouse.y) - launcher.offset.y,
                            )),
                            cx,
                        );
                    }
                }),
            )
    }

    pub(super) fn render_bar(&self, layout: Layout, now: Instant, cx: &mut Context<Self>) -> Div {
        let shown = layout.panel_only();
        let chips = KINDS.into_iter().zip(self.chips).map(|((kind, name), on)| {
            let on = on.value(now);
            div()
                .id(name)
                .flex()
                .items_center()
                .h(px(40.))
                .px(px(15.))
                .rounded_full()
                .cursor_pointer()
                .bg(rgba(theme::CHIP << 8 | (on * 255.) as u32))
                .text_color(rgb(theme::mix(theme::DIM, theme::INK, on)))
                .hover(|style| style.text_color(rgb(theme::INK)))
                .child(name)
                .on_click(cx.listener(move |launcher, _, _, cx| launcher.set_kind(kind, cx)))
        });
        // Only its children take clicks, so that the space between them still moves the panel.
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h_0()
            .opacity(shown)
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .top(px(84.))
                    .occlude()
                    .flex()
                    .gap(px(2.))
                    .children(chips),
            )
            .child(
                div()
                    .absolute()
                    .right(px(18.))
                    .top(px(24.))
                    .occlude()
                    .flex()
                    .child(
                        round(44.)
                            .id("shrink")
                            .child(icon(assets::SHRINK, 12.))
                            .on_click(cx.listener(|launcher, _, window, cx| {
                                launcher.shrink(window, cx);
                            })),
                    )
                    .child(
                        round(44.)
                            .id("fill")
                            .child(icon(assets::FILL, 12.))
                            .on_click(cx.listener(|launcher, _, window, cx| {
                                launcher.toggle_full(window, cx);
                            })),
                    )
                    .child(
                        round(44.)
                            .id("close")
                            .child(icon(assets::CLOSE, 12.))
                            .on_click(
                                cx.listener(|launcher, _, window, cx| launcher.close(window, cx)),
                            ),
                    ),
            )
            .child(self.render_sort(cx))
            .children(self.render_sort_menu(now, cx))
    }

    fn render_sort(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = SORTS
            .into_iter()
            .find_map(|(sort, name)| (sort == self.sort).then_some(name));
        div()
            .id("sort")
            .absolute()
            .left(px(594.))
            .top(px(20.))
            .occlude()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(52.))
            .px(px(18.))
            .rounded_full()
            .cursor_pointer()
            .bg(rgb(theme::ROW))
            .hover(|style| style.bg(rgb(theme::CONTROL)))
            .children(name)
            .child(icon(assets::DOWN, 10.))
            // The panel closes the menu on every mouse press, which would open it again here.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|launcher, _, _, cx| {
                launcher.has_sort_menu = !launcher.has_sort_menu;
                cx.notify();
            }))
    }

    fn render_sort_menu(&self, now: Instant, cx: &mut Context<Self>) -> Option<Div> {
        let shown = self.sort_menu.value(now);
        let items = SORTS.into_iter().map(|(sort, name)| {
            div()
                .id(name)
                .flex()
                .items_center()
                .justify_between()
                .h(px(44.))
                .px(px(14.))
                .rounded(px(16.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(theme::EDGE)))
                .child(name)
                .when(sort == self.sort, |item| {
                    item.child(colored_icon(assets::CHECK, 12., rgb(theme::INK)))
                })
                .on_click(
                    cx.listener(move |launcher, _: &ClickEvent, _: &mut Window, cx| {
                        launcher.set_sort(sort, cx);
                    }),
                )
        });
        (shown > 0.).then(|| {
            div()
                .absolute()
                .left(px(594.))
                .top(px(80. - 4. * (1. - shown)))
                .occlude()
                .w(px(210.))
                .p(px(6.))
                .rounded(px(22.))
                .border_1()
                .border_color(rgba(theme::EDGE))
                .bg(rgb(theme::MENU))
                .shadow_lg()
                .opacity(shown)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(items)
        })
    }
}
