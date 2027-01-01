use std::path::PathBuf;
use std::time::Instant;

use gpui::{
    Context, Div, FontWeight, MouseButton, MouseDownEvent, Point, SharedString, Window, div,
    prelude::*, px, rgb, rgba,
};
use marker_engine::{Kind, Sort};

use crate::assets;
use crate::theme;

use super::filters::{SIZES, SORTS, TIMES, Time};
use super::layout::{Layout, Rect};
use super::parts::colored_icon;
use super::{Launcher, Mode};

const ITEM_HEIGHT: f32 = 44.;
const ROOM: f32 = 7.;
/// The least space between a menu and the edge of the panel or the screen.
const MARGIN: f32 = 8.;

#[derive(Clone, Copy, PartialEq)]
pub enum Menu {
    Time,
    Size,
    Sort,
    /// For the picked file, where the mouse was.
    File(Point<f32>),
}

#[derive(Clone)]
enum Choice {
    Time(Time),
    AtLeast(u64),
    Sort(Sort),
    Open,
    Reveal,
    CopyPath,
    SearchIn(PathBuf),
}

struct Item {
    name: SharedString,
    is_on: bool,
    choice: Choice,
}

impl Launcher {
    pub(super) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        if self.menu == Some(menu) {
            self.menu = None;
        } else {
            self.menu = Some(menu);
            self.last_menu = menu;
        }
        cx.notify();
    }

    fn items(&self, menu: Menu) -> Vec<Item> {
        let item = |name: &'static str, is_on, choice| Item {
            name: name.into(),
            is_on,
            choice,
        };
        let filters = &self.filters;
        match menu {
            Menu::Time => TIMES
                .map(|(time, name)| item(name, time == filters.time, Choice::Time(time)))
                .into(),
            Menu::Size => SIZES
                .map(|(bytes, name)| item(name, bytes == filters.at_least, Choice::AtLeast(bytes)))
                .into(),
            Menu::Sort => SORTS
                .map(|(sort, name)| item(name, sort == filters.sort, Choice::Sort(sort)))
                .into(),
            Menu::File(_) => {
                let mut items = vec![
                    item("Open", false, Choice::Open),
                    item("Show in folder", false, Choice::Reveal),
                    item("Copy path", false, Choice::CopyPath),
                ];
                let file = self.file(self.picked);
                let folder =
                    file.as_ref()
                        .and_then(|file| match self.found.index.read().kind(file.id) {
                            Kind::Folder => Some(file.path.as_path()),
                            _ => file.path.parent(),
                        });
                if let Some((folder, name)) =
                    folder.and_then(|folder| Some((folder, folder.file_name()?)))
                {
                    items.push(Item {
                        name: format!("Search in {}", name.display()).into(),
                        is_on: false,
                        choice: Choice::SearchIn(folder.into()),
                    });
                }
                items
            }
        }
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        match choice {
            Choice::Time(time) => self.set_filters(cx, |filters| filters.time = time),
            Choice::AtLeast(bytes) => self.set_filters(cx, |filters| filters.at_least = bytes),
            Choice::Sort(sort) => self.set_filters(cx, |filters| filters.sort = sort),
            Choice::Open => self.open_picked(window, cx),
            Choice::Reveal => self.reveal_picked(window, cx),
            Choice::CopyPath => self.copy_picked(cx),
            Choice::SearchIn(folder) => self.search_in(folder, window, cx),
        }
    }

    pub(super) fn render_menu(
        &self,
        layout: Layout,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let shown = self.menu_shown.value(now);
        if shown == 0. {
            return None;
        }
        let items = self.items(self.last_menu);
        let (left, top, width) = match self.last_menu {
            Menu::File(mouse) => (mouse.x, mouse.y, 260.),
            menu => {
                let button = layout.dropdown(menu);
                let left = layout.frame.left + button.left;
                let top = layout.frame.top + button.top + button.height + MARGIN;
                (left, top, 210.)
            }
        };
        let height = items.len() as f32 * ITEM_HEIGHT + 2. * ROOM;
        // The window is only as large as the panel, and as the screen for the pill.
        let around = if self.mode == Mode::Panel {
            layout.frame
        } else {
            let screen = window.viewport_size();
            Rect::new(0., 0., screen.width.into(), screen.height.into())
        };
        let most_left = around.left + around.width - width - MARGIN;
        let most_top = around.top + around.height - height - MARGIN;
        let place = Rect::new(
            left.min(most_left),
            top.min(most_top) - 4. * (1. - shown),
            width,
            height,
        );
        let items = items.into_iter().enumerate().map(|(row, item)| {
            div()
                .id(("item", row))
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(ITEM_HEIGHT))
                .px(px(14.))
                .rounded(px(16.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(theme::EDGE)))
                .child(div().flex_1().min_w_0().truncate().child(item.name))
                .when(item.is_on, |this| {
                    this.child(colored_icon(assets::CHECK, 12., rgb(theme::INK)))
                })
                .on_click(cx.listener(move |launcher, _, window, cx| {
                    launcher.choose(item.choice.clone(), window, cx);
                }))
        });
        Some(
            place
                .place(div())
                .occlude()
                .p(px(ROOM - 1.))
                .rounded(px(22.))
                .border_1()
                .border_color(rgba(theme::EDGE))
                .bg(rgb(theme::MENU))
                .shadow_lg()
                .opacity(shown)
                .text_size(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                })
                .children(items),
        )
    }
}
