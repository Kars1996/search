use std::path::PathBuf;
use std::time::Instant;

use gpui::{
    ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent,
    SharedString, Stateful, StyledText, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px, rgb, rgba,
};
use marker_engine::{Id, Kind, Sort, highlights};

use crate::assets;
use crate::format;
use crate::parts::colored_icon;
use crate::previews::{Place, Preview};
use crate::theme;

use super::layout::{KNOB_HEIGHT, Layout, PANEL_ROW_HEIGHT, ROW_HEIGHT, Rect, knob_part};
use super::menu::Menu;
use super::parts::{mark, picture_in};
use super::scroll::Scroll;
use super::{Hold, Launcher, MOST_ROWS, Mode};

/// How far one line of the mouse wheel moves the list.
const WHEEL_LINE: f32 = 40.;

/// A file to draw.
pub struct File {
    pub id: Id,
    pub path: PathBuf,
    pub name: String,
    pub folder: String,
}

impl Launcher {
    pub(super) fn file(&self, row: usize) -> Option<File> {
        let id = *self.found.files.get(row)?;
        let path = self.found.index.read().path(id);
        Some(File {
            id,
            name: self.found.index.read().name(id),
            folder: path.parent().map(format::folder).unwrap_or_default(),
            path,
        })
    }

    /// The place of a row inside the list.
    pub(super) fn place_of(&self, row: usize, layout: Layout, now: Instant) -> Rect {
        let pill_height = |row: usize| self.rows.get(row).map_or(ROW_HEIGHT, |row| row.value(now));
        let pill_top = if layout.turn() == 1. {
            0.
        } else {
            (0..row).map(pill_height).sum()
        };
        Rect::new(
            0.,
            layout.mix_row(pill_top, self.scroll.top_of(row, now)),
            layout.list().width,
            layout.mix_row(pill_height(row), PANEL_ROW_HEIGHT),
        )
    }

    pub(super) fn render_rows(
        &mut self,
        layout: Layout,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = layout.list();
        let rows = self.found.files.len();
        let shown = if layout.is_pill() {
            0..rows.min(MOST_ROWS)
        } else {
            // The panel grows over its rows, so they are all there from the start.
            self.scroll.rows(rows, self.list_room(window), now)
        };
        let rows: Vec<_> = shown
            .filter_map(|row| {
                let file = self.file(row)?;
                let place = self.place_of(row, layout, now);
                let shown = if row < MOST_ROWS {
                    1.
                } else {
                    layout.more_rows()
                };
                let row = self.render_row(row, file, place, layout, window, cx);
                Some(row.opacity(shown))
            })
            .collect();
        list.place(div())
            .overflow_hidden()
            .children(rows)
            .when(!layout.is_pill(), |list| {
                list.child(fade(layout))
                    .on_scroll(cx.listener(Launcher::wheel))
            })
    }

    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Pill {
            return;
        }
        let glides = matches!(event.delta, ScrollDelta::Lines(_));
        let distance = -f32::from(event.delta.pixel_delta(px(WHEEL_LINE)).y);
        let most = Scroll::most(self.found.files.len(), self.list_room(window));
        self.scroll.by(distance, most, glides, Instant::now());
        self.show_label(cx);
    }

    fn render_row(
        &mut self,
        row: usize,
        file: File,
        place: Rect,
        layout: Layout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_picked = row == self.picked;
        let marks = highlights(&file.name, &self.found.text)
            .into_iter()
            .map(|range| (range, mark()));
        let index = self.found.index.read();
        let date = format::date(index.modified(file.id));
        let size = match index.kind(file.id) {
            Kind::Folder => String::new(),
            _ => format::size(index.size(file.id)),
        };
        drop(index);
        let thumb = self.render_thumb(&file, is_picked, layout, window, cx);
        let width = place.width;
        let facts = || {
            div()
                .absolute()
                .top(px(layout.mix_row(18., 14.)))
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(rgb(theme::DIM))
        };
        place
            .place(div())
            .id(("row", row))
            .rounded(px(layout.mix_row(24., 18.)))
            .overflow_hidden()
            .when(is_picked, |this| {
                this.bg(rgb(theme::mix(theme::ROW, theme::SURFACE, layout.turn())))
            })
            .when(!is_picked, |this| {
                this.hover(|style| style.bg(rgba(theme::ROW_HOVER)))
            })
            .on_click(
                cx.listener(move |launcher, event: &ClickEvent, window, cx| {
                    launcher.pick(row, cx);
                    if event.click_count() == 2 {
                        launcher.open_picked(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |launcher, event: &MouseDownEvent, _, cx| {
                    let mouse = event.position;
                    launcher.pick(row, cx);
                    launcher.menu = None;
                    let at = gpui::point(f32::from(mouse.x), f32::from(mouse.y));
                    launcher.toggle_menu(Menu::File(at), cx);
                }),
            )
            .child(thumb)
            .child(
                div()
                    .absolute()
                    .left(px(72.))
                    .top(px(layout.mix_row(8., 14.)))
                    .w(px(layout.mix_row(width - 190., width * 0.44 - 64.)))
                    .truncate()
                    .text_size(px(layout.mix_row(17., 16.)))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(StyledText::new(file.name).with_highlights(marks)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(layout.nearest(72., width * 0.46)))
                    .top(px(layout.nearest(31., 14.)))
                    .w(px(layout.nearest(width - 190., width * 0.54 - 204.)))
                    .truncate()
                    .opacity(layout.dip())
                    .text_size(px(layout.nearest(14., 15.)))
                    .line_height(px(layout.nearest(20., 24.)))
                    .text_color(rgb(theme::DIM))
                    .child(file.folder),
            )
            .when(layout.panel_only() > 0., |this| {
                this.child(
                    facts()
                        .right(px(122.))
                        .opacity(layout.panel_only())
                        .child(size),
                )
            })
            .child(facts().right(px(18.)).child(date))
    }

    fn render_thumb(
        &mut self,
        file: &File,
        is_picked: bool,
        layout: Layout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let background = if is_picked {
            theme::CONTROL
        } else {
            theme::ROW
        };
        let square = Rect::new(10., layout.mix_row(9., 5.), 48., 42.)
            .place(div())
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(13.))
            .bg(rgb(background))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme::SOFT));
        match self.preview(file, Place::Thumb, window, cx) {
            Some(Preview::Picture { picture, look, .. }) => {
                picture_in(square, picture, look, px(13.), px(6.))
            }
            _ if self.found.index.read().kind(file.id) == Kind::Folder => {
                square.child(colored_icon(assets::FOLDER, 18., rgb(theme::SOFT)))
            }
            _ => square.child(format::extension(&file.name)),
        }
    }

    pub(super) fn preview(
        &mut self,
        file: &File,
        place: Place,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Preview> {
        let kind = self.found.index.read().kind(file.id);
        self.previews.get(
            file.path.clone(),
            kind,
            place,
            window.scale_factor(),
            |launcher: &mut Launcher| &mut launcher.previews,
            cx,
        )
    }

    /// The knob that scrolls the list, when there is enough to scroll.
    pub(super) fn render_rail(
        &self,
        layout: Layout,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rail = layout.rail();
        let most = Scroll::most(self.found.files.len(), layout.list().height);
        if most < f64::from(KNOB_HEIGHT) {
            return None;
        }
        let part = (self.scroll.at(now) / most).min(1.) as f32;
        let is_held = matches!(self.hold, Some(Hold::Knob));
        let shown = self.label.value(now);
        let label = self.place_in_list(now).filter(|_| shown > 0.);
        let top = layout.frame.top;
        let knob = Rect::new(0., part * (rail.height - KNOB_HEIGHT), 22., KNOB_HEIGHT)
            .place(div())
            .flex()
            .justify_center()
            .child(
                div()
                    .h_full()
                    .w(px(if is_held { 10. } else { 6. }))
                    .rounded_full()
                    .bg(rgb(if is_held { theme::DIM } else { theme::KNOB })),
            )
            .children(label.map(|label| {
                div()
                    .absolute()
                    .top(px(12.))
                    .right(px(26. - 8. * (1. - shown)))
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(14.))
                    .rounded_full()
                    .opacity(shown)
                    .bg(rgb(theme::INK))
                    .text_color(rgb(theme::ON_INK))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .child(label)
            }));
        Some(
            rail.place(div())
                .opacity(layout.panel_only())
                .occlude()
                .child(knob)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |launcher, event: &MouseDownEvent, _, cx| {
                        let mouse = f32::from(event.position.y) - top;
                        launcher.scroll.go(f64::from(knob_part(rail, mouse)) * most);
                        launcher.take(Hold::Knob, cx);
                    }),
                ),
        )
    }

    /// What the files at the top of the list have in common. Best matches have nothing.
    fn place_in_list(&self, now: Instant) -> Option<SharedString> {
        let row = self.scroll.rows(self.found.files.len(), 0., now).start;
        let id = *self.found.files.get(row)?;
        let index = self.found.index.read();
        match self.filters.sort {
            Sort::Name => {
                let letter = index.name(id).chars().next()?;
                Some(letter.to_uppercase().to_string().into())
            }
            Sort::Largest => Some(format::size(index.size(id)).into()),
            Sort::Best if !self.found.text.is_empty() => None,
            Sort::Best | Sort::Newest => Some(format::month(index.modified(id)).into()),
        }
    }
}

/// Lets the last row fade into the bottom of the panel.
fn fade(layout: Layout) -> Div {
    let clear = rgba(theme::PANEL << 8);
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(44.))
        .opacity(layout.panel_only())
        .bg(linear_gradient(
            180.,
            linear_color_stop(clear, 0.),
            linear_color_stop(rgb(theme::PANEL), 1.),
        ))
}
