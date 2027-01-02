use std::time::Instant;

use gpui::{
    Context, Div, FontWeight, MouseButton, MouseDownEvent, Stateful, Window, div, point,
    prelude::*, px, rgb, rgba,
};

use crate::assets;
use crate::parts::{icon, name_of, round};
use crate::settings_window;
use crate::theme;

use super::filters::{KINDS, SIZES, SORTS, TIMES};
use super::layout::Layout;
use super::menu::Menu;
use super::{Hold, Launcher};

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
                        launcher.start_drag(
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
        let filters = &self.filters;
        // Only its children take clicks, so that the space between them still moves the panel.
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h_0()
            .opacity(layout.panel_only())
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(self.render_kinds(layout, now, cx))
            .children(
                [
                    ("time", name_of(&TIMES, &filters.time), Menu::Time),
                    ("size", name_of(&SIZES, &filters.at_least), Menu::Size),
                    ("sort", name_of(&SORTS, &filters.sort), Menu::Sort),
                ]
                .map(|(id, name, menu)| dropdown(id, name, menu, layout, cx)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(18.))
                    .top(px(24.))
                    .occlude()
                    .flex()
                    .child(window_button(
                        assets::SETTINGS,
                        18.,
                        |_, _, cx| settings_window::open(cx),
                        cx,
                    ))
                    .child(window_button(assets::SHRINK, 12., Launcher::shrink, cx))
                    .child(window_button(assets::FILL, 12., Launcher::toggle_full, cx))
                    .child(window_button(assets::CLOSE, 12., Launcher::close, cx)),
            )
    }

    fn render_kinds(&self, layout: Layout, now: Instant, cx: &mut Context<Self>) -> Stateful<Div> {
        let chips = KINDS.into_iter().zip(self.chips).map(|((kind, name), on)| {
            let on = on.value(now);
            div()
                .id(name)
                .flex()
                .flex_none()
                .items_center()
                .h(px(40.))
                .px(px(15.))
                .rounded_full()
                .cursor_pointer()
                .bg(rgba(theme::CHIP << 8 | (on * 255.) as u32))
                .text_color(rgb(theme::mix(theme::DIM, theme::INK, on)))
                .hover(|style| style.text_color(rgb(theme::INK)))
                .child(name)
                .on_click(cx.listener(move |launcher, _, _, cx| {
                    launcher.set_filters(cx, |filters| filters.kind = kind);
                }))
        });
        div()
            .id("kinds")
            .absolute()
            .left(px(24.))
            .top(px(84.))
            .max_w(px(layout.list().width - 16.))
            .overflow_x_scroll()
            .occlude()
            .flex()
            .gap(px(2.))
            .children(chips)
    }
}

fn dropdown(
    id: &'static str,
    name: &'static str,
    menu: Menu,
    layout: Layout,
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    layout
        .dropdown(menu)
        .place(div())
        .id(id)
        .occlude()
        .flex()
        .items_center()
        .justify_between()
        .px(px(20.))
        .rounded_full()
        .cursor_pointer()
        .bg(rgb(theme::SHEET))
        .hover(|style| style.bg(rgb(theme::CONTROL)))
        .child(name)
        .child(icon(assets::DOWN, 10.))
        // The panel closes the menu on every mouse press, which would open it again here.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |launcher, _, _, cx| launcher.toggle_menu(menu, cx)))
}

fn window_button(
    path: &'static str,
    icon_size: f32,
    run: fn(&mut Launcher, &mut Window, &mut Context<Launcher>),
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    round(44.)
        .id(path)
        .child(icon(path, icon_size))
        .on_click(cx.listener(move |launcher, _, window, cx| run(launcher, window, cx)))
}
