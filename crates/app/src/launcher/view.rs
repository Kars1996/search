use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{
    App, BoxShadow, Context, Div, FontWeight, IntoElement, MouseButton, MouseMoveEvent, Render,
    Stateful, Window, div, point, prelude::*, px, rgb, rgba,
};

use crate::assets;
use crate::format;
use crate::motion::{MOVE, Motion, OUT};
use crate::parts::{icon, round};
use crate::settings_window;
use crate::theme;

use super::filters::{Filters, KINDS};
use super::layout::{FIELD_HEIGHT, Layout, PADDING, PICKED_HEIGHT, ROW_HEIGHT, Rect, knob_part};
use super::parts::{reading_line, toast};
use super::scroll::Scroll;
use super::{
    CONTEXT, Close, CopyPath, Grow, Hold, Launcher, MOST_ROWS, Mode, Open, Quit, Reveal,
    ShowSettings,
};

const PICK: Duration = Duration::from_millis(180);
const GROW: Duration = Duration::from_millis(260);
const SWAP: Duration = Duration::from_millis(200);

const NOTHING_HEIGHT: f32 = 64.;
const FOOTER_HEIGHT: f32 = 48.;

impl Launcher {
    fn pill_height(&self, found_nothing: bool) -> f32 {
        let more = if self.has_more() {
            FOOTER_HEIGHT + 4.
        } else {
            0.
        };
        match self.found.files.len().min(MOST_ROWS) {
            0 if found_nothing => FIELD_HEIGHT + NOTHING_HEIGHT,
            0 => FIELD_HEIGHT,
            rows => FIELD_HEIGHT + (rows - 1) as f32 * ROW_HEIGHT + PICKED_HEIGHT + PADDING + more,
        }
    }

    fn has_more(&self) -> bool {
        self.found.files.len() > MOST_ROWS
    }

    /// Sets each target and returns whether anything still has to move.
    fn animate(&mut self, now: Instant, found_nothing: bool, cx: &App) -> bool {
        if cx.reduce_motion() {
            for motion in [&mut self.turn, &mut self.full] {
                motion.finish();
            }
        }
        let is_still = cx.reduce_motion() || self.openness.value(now) == 0.;
        let length = |length| if is_still { Duration::ZERO } else { length };
        let on = |is_on| if is_on { 1. } else { 0. };

        // The panel covers the pill, so its height only matters once it is the pill again.
        let height = self.pill_height(found_nothing);
        self.height.go(height, length(GROW), MOVE, now);
        for (place, row) in self.rows.iter_mut().enumerate() {
            let height = if place == self.picked {
                PICKED_HEIGHT
            } else {
                ROW_HEIGHT
            };
            row.go(height, length(PICK), OUT, now);
        }
        for (chip, (kind, _)) in self.chips.iter_mut().zip(KINDS) {
            chip.go(on(kind == self.filters.kind), length(SWAP), OUT, now);
        }
        let has_label = self.has_label || matches!(self.hold, Some(Hold::Knob));
        self.label.go(on(has_label), length(SWAP), OUT, now);
        self.menu_shown
            .go(on(self.menu.is_some()), length(SWAP), OUT, now);

        let motions = [
            self.openness,
            self.turn,
            self.full,
            self.height,
            self.label,
            self.menu_shown,
        ];
        let is_done = |motion: &Motion| motion.is_done(now);
        !(motions.iter().all(is_done)
            && self.rows.iter().all(is_done)
            && self.chips.iter().all(is_done)
            && self.scroll.is_done(now))
    }

    fn render_field(&self, layout: Layout, is_reading: bool, cx: &mut Context<Self>) -> Div {
        let has_text = !self.field.read(cx).text().is_empty();
        let sheet = theme::mix(theme::PILL, theme::SHEET, layout.turn());
        layout
            .field()
            .place(div())
            .occlude()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(layout.mix(26., 20.)))
            .pr(px(layout.mix(16., 10.)))
            .rounded(px(layout.mix(36., 26.)))
            .bg(rgb(sheet))
            .text_size(px(layout.mix(23., 17.)))
            .line_height(px(layout.mix(32., 26.)))
            .font_weight(FontWeight::MEDIUM)
            .child(icon(assets::FIND, layout.mix(18., 16.)))
            .children(
                self.filters
                    .folder
                    .as_ref()
                    .map(|folder| folder_chip(folder, cx)),
            )
            .child(div().flex_1().min_w_0().child(self.field.clone()))
            .when(is_reading, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(15.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(theme::DIM))
                        .child("Still reading your files"),
                )
            })
            .when(has_text, |row| {
                row.child(
                    round(32.)
                        .id("clear")
                        .child(icon(assets::CROSS, 14.))
                        .on_click(cx.listener(|launcher, _, _, cx| {
                            launcher.field.update(cx, |field, cx| field.clear(cx));
                        })),
                )
            })
    }

    fn render_footer(&self, layout: Layout, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = if self.found.text.is_empty() {
            "Show all files".to_string()
        } else {
            format!("Show all {} files", format::count(self.found.files.len()))
        };
        div()
            .id("more")
            .absolute()
            .left(px(PADDING))
            .right(px(PADDING))
            .bottom(px(PADDING - 2.))
            .h(px(FOOTER_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .rounded(px(24.))
            .cursor_pointer()
            .opacity(layout.pill_only())
            .hover(|style| style.bg(rgba(theme::ROW_HOVER)).text_color(rgb(theme::INK)))
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(theme::DIM))
            .child(name)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(9.))
                    .bg(rgb(theme::CHIP))
                    .text_size(px(13.))
                    .text_color(rgb(theme::SOFT))
                    .child("Tab"),
            )
            .on_click(cx.listener(|launcher, _, window, cx| launcher.grow(window, cx)))
    }

    /// Covers everything while the mouse drags something, so that no move gets lost.
    fn render_hold(&self, layout: Layout, hold: Hold, cx: &mut Context<Self>) -> Div {
        let rail = layout.rail();
        let rail = Rect {
            top: rail.top + layout.frame.top,
            ..rail
        };
        let rows = self.found.files.len();
        let room = layout.list().height;
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(
                cx.listener(move |launcher, event: &MouseMoveEvent, window, cx| {
                    let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                    match hold {
                        Hold::Knob => {
                            let part = f64::from(knob_part(rail, y));
                            launcher.scroll.go(part * Scroll::most(rows, room));
                        }
                        Hold::Panel(from) => {
                            let offset = point(x - from.x, y - from.y);
                            launcher.offset = Layout::inside(window.viewport_size(), offset);
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|launcher, _, window, cx| {
                    launcher.hold = None;
                    launcher.keep_only_panel(window, cx);
                    cx.notify();
                }),
            )
    }
}

/// The folder that is searched, in front of the text.
fn folder_chip(folder: &Path, cx: &mut Context<Launcher>) -> Div {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .max_w(px(220.))
        .h(px(36.))
        .pl(px(14.))
        .pr(px(5.))
        .rounded_full()
        .bg(rgb(theme::CHIP))
        .text_size(px(15.))
        .child(div().min_w_0().truncate().child(name.display().to_string()))
        .child(
            round(26.)
                .id("leave")
                .child(icon(assets::CROSS, 11.))
                .on_click(cx.listener(|launcher, _, _, cx| {
                    launcher.set_filters(cx, |filters| filters.folder = None);
                })),
        )
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let is_reading = self.library.read(cx).is_reading();
        // Says that there is nothing only when the answer is in and complete.
        let found_nothing =
            !is_reading && self.found.files.is_empty() && self.has_answer_for_field(cx);
        if self.animate(now, found_nothing, cx) {
            window.request_animation_frame();
        }

        let layout = self.layout(now, window);
        let openness = self.openness.value(now);
        let rows = self.render_rows(layout, now, window, cx);
        let side = self.render_side(layout, now, window, cx);
        for picture in self.previews.tidy() {
            cx.drop_image(picture, Some(window));
        }
        let shown_line = if is_reading { layout.pill_only() } else { 0. };
        let has_panel = layout.panel_only() > 0.;

        let frame = layout
            .frame
            .place(div())
            .mt(px(-8. * (1. - openness)))
            .rounded(px(layout.radius()))
            .overflow_hidden()
            .border_1()
            .border_color(rgba(theme::EDGE))
            .bg(rgb(theme::mix(theme::PILL, theme::PANEL, layout.turn())))
            .shadow(vec![BoxShadow {
                color: rgba(theme::SHADOW).into(),
                offset: point(px(0.), px(40.)),
                blur_radius: px(100.),
                spread_radius: px(-10.),
                inset: false,
            }])
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|launcher, _, _, cx| {
                    launcher.menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(has_panel, |frame| {
                frame.child(self.render_handle(layout, cx))
            })
            .child(rows)
            .children(side)
            .when(layout.pill_only() > 0. && self.has_more(), |frame| {
                frame.child(self.render_footer(layout, cx))
            })
            .child(self.render_field(layout, is_reading, cx))
            .when(shown_line > 0., |frame| {
                frame.child(reading_line(layout.radius()).opacity(shown_line))
            })
            .when(found_nothing, |frame| {
                frame.child(
                    div()
                        .absolute()
                        .left(px(26.))
                        .top(px(layout.mix(FIELD_HEIGHT + 6., 146.)))
                        .text_size(px(17.))
                        .text_color(rgb(theme::DIM))
                        .flex()
                        .gap(px(14.))
                        .child("Nothing found.")
                        .when(self.filters.is_narrow(), |this| {
                            this.child(
                                div()
                                    .id("widen")
                                    .cursor_pointer()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::INK))
                                    .hover(|style| style.text_color(rgb(theme::MARK)))
                                    .child("Clear filters")
                                    .on_click(cx.listener(|launcher, _, _, cx| {
                                        launcher.set_filters(cx, |filters| {
                                            *filters = Filters::default();
                                        });
                                    })),
                            )
                        }),
                )
            })
            .when(has_panel, |frame| {
                frame
                    .children(self.render_rail(layout, now, cx))
                    .child(self.render_bar(layout, now, cx))
                    .children(self.toast.clone().map(toast))
            });

        div()
            .id("overlay")
            .key_context(CONTEXT)
            .relative()
            .size_full()
            .font_family(theme::TEXT)
            .text_color(rgb(theme::INK))
            .opacity(openness)
            .on_action(cx.listener(Launcher::up))
            .on_action(cx.listener(Launcher::down))
            .on_action(cx.listener(Launcher::page_up))
            .on_action(cx.listener(Launcher::page_down))
            .on_action(cx.listener(|launcher, _: &Open, window, cx| {
                launcher.open_picked(window, cx);
            }))
            .on_action(cx.listener(|launcher, _: &Reveal, window, cx| {
                launcher.reveal_picked(window, cx);
            }))
            .on_action(cx.listener(|launcher, _: &CopyPath, _, cx| launcher.copy_picked(cx)))
            .on_action(cx.listener(|launcher, _: &Grow, window, cx| launcher.grow(window, cx)))
            .on_action(cx.listener(|launcher, _: &Close, window, cx| {
                launcher.step_back(window, cx);
            }))
            .on_action(cx.listener(Launcher::leave_folder))
            .on_action(|_: &ShowSettings, _, cx| settings_window::open(cx))
            .on_action(|_: &Quit, _, cx| cx.quit())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|launcher, _, window, cx| {
                    if launcher.menu.take().is_some() {
                        cx.notify();
                    } else if launcher.mode == Mode::Pill {
                        launcher.close(window, cx);
                    }
                }),
            )
            .child(frame)
            .children(self.render_menu(layout, now, window, cx))
            .when(!has_panel, |screen| {
                screen.children(self.toast.clone().map(toast))
            })
            .children(self.hold.map(|hold| self.render_hold(layout, hold, cx)))
    }
}

impl Launcher {
    fn has_answer_for_field(&self, cx: &App) -> bool {
        let text = self.text(cx);
        self.found.text == text && (!text.is_empty() || self.mode == Mode::Panel)
    }
}
