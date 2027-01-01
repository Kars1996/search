//! The preview of the picked file. It sits inside its row in the pill and next to the list in the
//! panel.

use std::path::PathBuf;
use std::time::Instant;

use gpui::{
    Context, Div, FontWeight, SharedString, Stateful, Window, div, prelude::*, px, rgb, rgba,
};

use marker_engine::Kind;

use crate::assets;
use crate::format;
use crate::parts::colored_icon;
use crate::previews::{Place, Preview, TEXT_LINES};
use crate::theme;

use super::Launcher;
use super::layout::{Layout, PADDING, PICKED_HEIGHT, ROW_HEIGHT, Rect};
use super::list::File;
use super::parts::picture_in;

const BUTTON_HEIGHT: f32 = 44.;
const TEXT_LINE: f32 = 19.;

impl Launcher {
    /// The preview inside the picked row of the pill, and the one next to the list of the panel.
    /// Each stays in its own place and fades while one turns into the other.
    pub(super) fn render_side(
        &mut self,
        layout: Layout,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let Some(file) = self.file(self.picked) else {
            return Vec::new();
        };
        let preview = self.preview(&file, Place::Large, window, cx);
        let is_folder = self.found.index.read().kind(file.id) == Kind::Folder;
        let mut shown = Vec::new();

        let list = layout.list();
        let row = self.place_of(self.picked, layout, now);
        // It fades in over the second half of the growth of its row.
        let grown = ((row.height - ROW_HEIGHT) / (PICKED_HEIGHT - ROW_HEIGHT) * 2. - 1.).max(0.);
        let in_row = grown * layout.pill_only();
        if in_row > 0. {
            let place = Rect::new(
                list.left + PADDING,
                list.top + row.top + ROW_HEIGHT,
                680.,
                row.height - ROW_HEIGHT,
            );
            let layout = layout.settled(false);
            shown.push(
                place
                    .place(div())
                    .overflow_hidden()
                    .opacity(in_row)
                    .child(render_preview(&file, preview.clone(), is_folder, layout))
                    .children(self.render_buttons(place.height, layout, cx)),
            );
        }
        if layout.side_only() > 0. {
            let place = layout.side();
            let opacity = layout.side_only();
            let layout = layout.settled(true);
            shown.push(
                place
                    .place(div())
                    .overflow_hidden()
                    .opacity(opacity)
                    .rounded(px(32.))
                    .bg(rgb(theme::SURFACE))
                    .child(self.render_facts(&file, preview.as_ref(), cx))
                    .child(render_preview(&file, preview, is_folder, layout))
                    .children(self.render_buttons(place.height, layout, cx)),
            );
        }
        shown
    }

    fn render_facts(&self, file: &File, preview: Option<&Preview>, cx: &mut Context<Self>) -> Div {
        let index = self.found.index.read();
        let pixels = match preview {
            Some(Preview::Picture { pixels, .. }) => *pixels,
            _ => None,
        };
        let fact = |name: &'static str, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .h(px(36.))
                .child(
                    div()
                        .flex_none()
                        .w(px(76.))
                        .text_color(rgb(theme::DIM))
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
        };
        let is_folder = index.kind(file.id) == Kind::Folder;
        let size = (!is_folder).then(|| format::size(index.size(file.id)));
        let folder = file.path.parent().map(PathBuf::from);
        div()
            .absolute()
            .left(px(22.))
            .top(px(336.))
            .w(px(356.))
            .text_size(px(16.))
            .child(
                div()
                    .mb(px(14.))
                    .line_clamp(2)
                    .font_family(theme::DISPLAY)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(26.))
                    .line_height(px(30.))
                    .child(file.name.clone()),
            )
            .child(
                fact("Folder", file.folder.clone())
                    .id("folder")
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(theme::MARK)))
                    .on_click(cx.listener(move |launcher, _, window, cx| {
                        if let Some(folder) = folder.clone() {
                            launcher.search_in(folder, window, cx);
                        }
                    })),
            )
            .children(size.map(|size| fact("Size", size)))
            .children(pixels.map(|(wide, high)| fact("Pixels", format!("{wide} × {high}"))))
            .child(fact("Changed", format::date(index.modified(file.id))))
    }

    fn render_buttons(
        &self,
        height: f32,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> [Stateful<Div>; 3] {
        let bottom = height - 16. - BUTTON_HEIGHT;
        let place = |pill_top: f32, left: f32, width: f32| {
            Rect::new(
                layout.mix(462., left),
                layout.mix(pill_top, bottom),
                layout.mix(218., width),
                BUTTON_HEIGHT,
            )
        };
        [
            button(
                "copy",
                "Copy path",
                "Ctrl C",
                place(36., 262., 122.),
                layout,
            )
            .on_click(cx.listener(|launcher, _, _, cx| launcher.copy_picked(cx))),
            button(
                "reveal",
                "Show in folder",
                "Ctrl Enter",
                place(88., 108., 146.),
                layout,
            )
            .on_click(cx.listener(|launcher, _, window, cx| launcher.reveal_picked(window, cx))),
            button("open", "Open", "Enter", place(140., 16., 84.), layout)
                .on_click(cx.listener(|launcher, _, window, cx| launcher.open_picked(window, cx))),
        ]
    }
}

fn render_preview(file: &File, preview: Option<Preview>, is_folder: bool, layout: Layout) -> Div {
    let place = Rect::new(
        layout.mix(0., 16.),
        layout.mix(0., 16.),
        layout.mix(446., 368.),
        layout.mix(184., 300.),
    );
    let radius = px(layout.mix(17., 20.));
    let frame = place
        .place(div())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .overflow_hidden()
        .bg(rgb(theme::RAISED));
    match preview {
        None => frame,
        Some(Preview::Picture { picture, look, .. }) => {
            picture_in(frame, picture, look, radius, px(24.))
        }
        Some(Preview::Text(text)) => frame.items_start().py(px(14.)).px(px(18.)).child(
            div()
                .w_full()
                .h(px(layout.mix(8., TEXT_LINES as f32) * TEXT_LINE))
                .overflow_hidden()
                .font_family(theme::CODE)
                .text_size(px(12.))
                .line_height(px(TEXT_LINE))
                .text_color(rgb(theme::SOFT))
                .whitespace_nowrap()
                .child(text),
        ),
        Some(Preview::Nothing) if is_folder => {
            frame.child(colored_icon(assets::FOLDER, 64., rgb(theme::DIM)))
        }
        Some(Preview::Nothing) => frame.child(
            div()
                .font_family(theme::DISPLAY)
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(px(52.))
                .text_color(rgb(theme::DIM))
                .child(format::extension(&file.name)),
        ),
    }
}

/// The name is at the left with its keys at the right in the pill, and in the middle in the panel.
fn button(
    id: &'static str,
    name: &'static str,
    keys: &'static str,
    place: Rect,
    layout: Layout,
) -> Stateful<Div> {
    let is_main = id == "open";
    let (background, hover, color, dim) = if is_main {
        (
            theme::INK,
            theme::SOLID_HOVER,
            rgb(theme::ON_INK),
            rgba(theme::ON_INK_DIM),
        )
    } else {
        (
            theme::CONTROL,
            theme::CONTROL_HOVER,
            rgb(theme::INK),
            rgb(theme::DIM),
        )
    };
    let space = |part: f32| {
        let mut space = div();
        space.style().flex_grow = Some(part);
        space
    };
    place
        .place(div())
        .id(id)
        .flex()
        .items_center()
        .px(px(layout.mix(18., 0.)))
        .rounded_full()
        .cursor_pointer()
        .bg(rgb(background))
        .hover(move |style| style.bg(rgb(hover)))
        .text_size(px(16.))
        .font_weight(if is_main {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .whitespace_nowrap()
        .text_color(color)
        .child(space(layout.turn()))
        .child(name)
        .child(space(1.))
        .when(layout.pill_only() > 0., |this| {
            this.child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(dim)
                    .child(SharedString::from(keys)),
            )
        })
}
