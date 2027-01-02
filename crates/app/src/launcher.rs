use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, App, AppContext, BoxShadow, ClickEvent, ClipboardItem, Context, Div,
    Entity, Focusable, FontWeight, HighlightStyle, KeyBinding, MouseButton, SharedString, Stateful,
    StyledText, Task, Window, actions, div, img, linear, point, prelude::*, px, relative, rgb,
    rgba, svg,
};
use marker_engine::{Id, Index, Query, highlights};

use crate::assets;
use crate::field::{Changed, Field};
use crate::format;
use crate::library::Library;
use crate::motion::{MOVE, Motion, OUT};
use crate::previews::{Place, Preview, Previews};
use crate::system::Overlay;
use crate::theme;

const CONTEXT: &str = "Launcher";

const WIDTH: f32 = 720.;
const RADIUS: f32 = 36.;
const FIELD_HEIGHT: f32 = 72.;
const ROW_HEIGHT: f32 = 60.;
const PICKED_HEIGHT: f32 = 254.;
const MOST_ROWS: usize = 5;
const PADDING: f32 = 10.;
const NOTHING_HEIGHT: f32 = 64.;

const FADE: Duration = Duration::from_millis(140);
const LEAVE: Duration = Duration::from_millis(90);
const PICK: Duration = Duration::from_millis(180);
const GROW: Duration = Duration::from_millis(260);
const TOAST: Duration = Duration::from_millis(1800);

actions!(launcher, [Up, Down, Open, Reveal, CopyPath, Close, Quit]);

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("enter", Open, context),
        KeyBinding::new("ctrl-enter", Reveal, context),
        KeyBinding::new("ctrl-c", CopyPath, context),
        KeyBinding::new("escape", Close, context),
        KeyBinding::new("ctrl-q", Quit, context),
    ]);
}

/// What a search found. The ids only fit the index that was searched.
#[derive(Default)]
struct Found {
    index: Arc<Index>,
    files: Vec<Id>,
    text: String,
}

/// A row on screen.
struct File {
    path: PathBuf,
    name: String,
    folder: String,
    id: Id,
}

pub struct Launcher {
    library: Entity<Library>,
    field: Entity<Field>,
    overlay: Option<Overlay>,
    is_open: bool,
    /// Shows your newest files before anything is typed.
    shows_recent: bool,
    found: Found,
    picked: usize,
    search: Task<()>,
    previews: Previews,
    toast: Option<SharedString>,
    toast_end: Task<()>,
    openness: Motion,
    height: Motion,
    rows: [Motion; MOST_ROWS],
}

impl Launcher {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Launcher {
        let field = cx.new(|cx| Field::new("Find a file", cx));
        cx.subscribe(&field, |launcher, _, _: &Changed, cx| {
            launcher.picked = 0;
            launcher.shows_recent = false;
            launcher.search(cx);
        })
        .detach();
        cx.observe(&library, |launcher, _, cx| launcher.search(cx))
            .detach();
        cx.observe_window_activation(window, |launcher, window, cx| {
            if !window.is_window_active() {
                launcher.close(window, cx);
            }
        })
        .detach();
        Launcher {
            library,
            field,
            overlay: Overlay::of(window),
            is_open: false,
            shows_recent: false,
            found: Found::default(),
            picked: 0,
            search: Task::ready(()),
            previews: Previews::default(),
            toast: None,
            toast_end: Task::ready(()),
            openness: Motion::still(0.),
            height: Motion::still(FIELD_HEIGHT),
            rows: [Motion::still(ROW_HEIGHT); MOST_ROWS],
        }
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open {
            self.close(window, cx);
        } else {
            self.open(window, cx);
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_open = true;
        self.openness.go(1., FADE, OUT, Instant::now());
        self.field.update(cx, |field, cx| field.select_all(cx));
        let focus = self.field.focus_handle(cx);
        window.focus(&focus, cx);
        window.activate_window();
        // Windows calls back into GPUI when a window moves, so this waits until GPUI is done.
        let overlay = self.overlay;
        cx.spawn(async move |_, _| {
            if let Some(overlay) = overlay {
                overlay.show();
            }
        })
        .detach();
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        self.shows_recent = false;
        self.openness.go(0., LEAVE, OUT, Instant::now());
        cx.spawn_in(window, async move |launcher, cx| {
            cx.background_executor().timer(LEAVE).await;
            let overlay = launcher.update_in(cx, |launcher, window, cx| {
                if launcher.is_open {
                    return None;
                }
                launcher.toast = None;
                for picture in launcher.previews.take_pictures() {
                    cx.drop_image(picture, Some(window));
                }
                launcher.overlay
            });
            if let Ok(Some(overlay)) = overlay {
                overlay.hide();
            }
        })
        .detach();
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let index = self.library.read(cx).index().clone();
        let text = self.field.read(cx).text().trim().to_string();
        if text.is_empty() && !self.shows_recent {
            self.search = Task::ready(());
            self.found = Found::default();
            cx.notify();
            return;
        }
        self.search = cx.spawn(async move |launcher, cx| {
            let found = cx
                .background_spawn(async move {
                    let files = index.search(&Query {
                        text: text.clone(),
                        ..Query::default()
                    });
                    Found { index, files, text }
                })
                .await;
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.found = found;
                launcher.picked = launcher.picked.min(launcher.row_count().saturating_sub(1));
                let shown: Vec<PathBuf> = launcher.files().map(|file| file.path).collect();
                launcher.previews.stop_all_but(&shown);
                cx.notify();
            });
        });
    }

    fn row_count(&self) -> usize {
        self.found.files.len().min(MOST_ROWS)
    }

    fn files(&self) -> impl Iterator<Item = File> + '_ {
        let index = &self.found.index;
        self.found.files.iter().take(MOST_ROWS).map(|id| {
            let path = index.path(*id);
            File {
                name: index.name(*id),
                folder: path
                    .parent()
                    .map(|folder| folder.display().to_string())
                    .unwrap_or_default(),
                path,
                id: *id,
            }
        })
    }

    fn picked_path(&self) -> Option<PathBuf> {
        let id = self.found.files.get(self.picked)?;
        Some(self.found.index.path(*id))
    }

    fn pick(&mut self, row: usize, cx: &mut Context<Self>) {
        self.picked = row;
        cx.notify();
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.found.files.is_empty() && self.field.read(cx).text().trim().is_empty() {
            self.shows_recent = true;
            self.search(cx);
        } else if self.picked + 1 < self.row_count() {
            self.pick(self.picked + 1, cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.pick(self.picked.saturating_sub(1), cx);
    }

    /// The picked file, or a message when it was deleted after it was read.
    fn existing_path(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let path = self.picked_path()?;
        if path.exists() {
            return Some(path);
        }
        self.say("This file was moved or deleted", cx);
        None
    }

    fn open_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.existing_path(cx) {
            cx.open_with_system(&path);
            self.close(window, cx);
        }
    }

    fn reveal_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.existing_path(cx) {
            cx.reveal_path(&path);
            self.close(window, cx);
        }
    }

    fn copy_picked(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.picked_path() {
            let text = path.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.say("Path copied", cx);
        }
    }

    fn say(&mut self, text: &'static str, cx: &mut Context<Self>) {
        self.toast = Some(text.into());
        self.toast_end = cx.spawn(async move |launcher, cx| {
            cx.background_executor().timer(TOAST).await;
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.toast = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn full_height(&self, found_nothing: bool) -> f32 {
        match self.row_count() {
            0 if found_nothing => FIELD_HEIGHT + NOTHING_HEIGHT,
            0 => FIELD_HEIGHT,
            rows => FIELD_HEIGHT + (rows - 1) as f32 * ROW_HEIGHT + PICKED_HEIGHT + PADDING,
        }
    }

    /// Sets each target and returns whether anything still has to move.
    fn animate(&mut self, now: Instant, found_nothing: bool, cx: &App) -> bool {
        let is_still = cx.reduce_motion() || self.openness.value(now) == 0.;
        let length = |length| if is_still { Duration::ZERO } else { length };
        let height = self.full_height(found_nothing);
        self.height.go(height, length(GROW), MOVE, now);
        for (place, row) in self.rows.iter_mut().enumerate() {
            let height = if place == self.picked {
                PICKED_HEIGHT
            } else {
                ROW_HEIGHT
            };
            row.go(height, length(PICK), OUT, now);
        }
        ![self.openness, self.height]
            .iter()
            .chain(&self.rows)
            .all(|motion| motion.is_done(now))
    }

    fn render_field(&self, is_reading: bool, cx: &mut Context<Self>) -> Div {
        let has_text = !self.field.read(cx).text().is_empty();
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(FIELD_HEIGHT))
            .pl(px(26.))
            .pr(px(16.))
            .text_size(px(23.))
            .line_height(px(32.))
            .font_weight(FontWeight::MEDIUM)
            .child(icon(assets::FIND, 18.))
            .child(div().flex_1().min_w_0().child(self.field.clone()))
            .when(is_reading, |row| {
                row.child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(theme::DIM))
                        .child("Still reading your files"),
                )
            })
            .when(has_text, |row| {
                row.child(
                    div()
                        .id("clear")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgba(theme::EDGE)))
                        .child(icon(assets::CROSS, 14.))
                        .on_click(cx.listener(|launcher, _, _, cx| {
                            launcher.field.update(cx, |field, cx| field.clear(cx));
                        })),
                )
            })
    }

    fn render_row(
        &mut self,
        row: usize,
        file: File,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let height = self.rows[row].value(now);
        let is_picked = row == self.picked;
        let marks = highlights(&file.name, &self.found.text)
            .into_iter()
            .map(|range| (range, mark()));
        let date = format::date(self.found.index.modified(file.id));
        let thumb = self.render_thumb(&file, is_picked, window, cx);
        // The preview fades in over the second half of the growth.
        let shown = ((height - ROW_HEIGHT) / (PICKED_HEIGHT - ROW_HEIGHT) * 2. - 1.).max(0.);
        div()
            .id(row)
            .relative()
            .flex_none()
            .h(px(height))
            .rounded(px(24.))
            .overflow_hidden()
            .when(is_picked, |this| this.bg(rgb(theme::ROW)))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(ROW_HEIGHT))
                    .pl(px(10.))
                    .pr(px(18.))
                    .child(thumb)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(14.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(17.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(
                                        StyledText::new(file.name.clone()).with_highlights(marks),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(rgb(theme::DIM))
                                    .child(file.folder.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .ml(px(16.))
                            .text_size(px(15.))
                            .text_color(rgb(theme::DIM))
                            .child(date),
                    ),
            )
            .when(shown > 0. && is_picked, |this| {
                this.child(self.render_preview(&file, window, cx).opacity(shown))
            })
    }

    fn render_thumb(
        &mut self,
        file: &File,
        is_picked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (width, height) = Place::Thumb.size();
        let background = if is_picked {
            theme::CONTROL
        } else {
            theme::ROW
        };
        let square = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(width))
            .h(px(height))
            .rounded(px(13.))
            .bg(rgb(background))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme::SOFT));
        match self.preview(file, Place::Thumb, window, cx) {
            Some(Preview::Picture(picture)) => {
                square.child(img(picture).size_full().rounded(px(13.)))
            }
            _ => square.child(format::extension(&file.name)),
        }
    }

    fn render_preview(&mut self, file: &File, window: &Window, cx: &mut Context<Self>) -> Div {
        let (width, height) = Place::Row.size();
        let frame = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(width))
            .h(px(height))
            .rounded(px(17.))
            .overflow_hidden()
            .bg(rgb(theme::RAISED));
        let frame = match self.preview(file, Place::Row, window, cx) {
            None => frame,
            Some(Preview::Picture(picture)) => {
                frame.child(img(picture).size_full().rounded(px(17.)))
            }
            Some(Preview::Text(text)) => frame.items_start().py(px(14.)).px(px(18.)).child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .font_family(theme::CODE)
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .text_color(rgb(theme::SOFT))
                    .whitespace_nowrap()
                    .child(text),
            ),
            Some(Preview::Nothing) => frame.child(
                div()
                    .font_family(theme::DISPLAY)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(52.))
                    .text_color(rgb(theme::DIM))
                    .child(format::extension(&file.name)),
            ),
        };
        let buttons =
            div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_end()
                .gap(px(8.))
                .child(
                    button("copy", "Copy path", "Ctrl C", false)
                        .on_click(cx.listener(|launcher, _, _, cx| launcher.copy_picked(cx))),
                )
                .child(
                    button("reveal", "Show in folder", "Ctrl Enter", false).on_click(
                        cx.listener(|launcher, _, window, cx| launcher.reveal_picked(window, cx)),
                    ),
                )
                .child(button("open", "Open", "Enter", true).on_click(
                    cx.listener(|launcher, _, window, cx| launcher.open_picked(window, cx)),
                ));
        div()
            .absolute()
            .top(px(ROW_HEIGHT))
            .left(px(PADDING))
            .right(px(PADDING))
            .h(px(height))
            .flex()
            .gap(px(16.))
            .child(frame)
            .child(buttons)
    }

    fn preview(
        &mut self,
        file: &File,
        place: Place,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Preview> {
        let kind = self.found.index.kind(file.id);
        self.previews.get(
            file.path.clone(),
            kind,
            place,
            window.scale_factor(),
            |launcher: &mut Launcher| &mut launcher.previews,
            cx,
        )
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let is_reading = self.library.read(cx).is_reading();
        // Says that there is nothing only when the answer is in and complete.
        let text = self.field.read(cx).text().trim();
        let found_nothing = !is_reading
            && !text.is_empty()
            && self.found.text == text
            && self.found.files.is_empty();
        if self.animate(now, found_nothing, cx) {
            window.request_animation_frame();
        }

        let files: Vec<File> = self.files().collect();
        let has_files = !files.is_empty();
        let rows: Vec<_> = files
            .into_iter()
            .enumerate()
            .map(|(row, file)| self.render_row(row, file, now, window, cx))
            .collect();
        let openness = self.openness.value(now);
        let screen = window.viewport_size();
        let pill = div()
            .absolute()
            .top(screen.height * 0.125 - px(8. * (1. - openness)))
            .left((screen.width - px(WIDTH)) / 2.)
            .w(px(WIDTH))
            .h(px(self.height.value(now)))
            .rounded(px(RADIUS))
            .overflow_hidden()
            .border_1()
            .border_color(rgba(theme::EDGE))
            .bg(rgb(theme::PILL))
            .shadow(vec![BoxShadow {
                color: rgba(theme::SHADOW).into(),
                offset: point(px(0.), px(40.)),
                blur_radius: px(100.),
                spread_radius: px(-10.),
                inset: false,
            }])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.render_field(is_reading, cx))
            .when(is_reading, |pill| pill.child(reading_line()))
            .when(has_files, |pill| {
                pill.child(div().px(px(PADDING)).flex().flex_col().children(rows))
            })
            .when(found_nothing, |pill| {
                pill.child(
                    div()
                        .px(px(26.))
                        .pt(px(6.))
                        .text_size(px(17.))
                        .text_color(rgb(theme::DIM))
                        .child("Nothing found."),
                )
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
            .on_action(cx.listener(|launcher, _: &Open, window, cx| {
                launcher.open_picked(window, cx);
            }))
            .on_action(cx.listener(|launcher, _: &Reveal, window, cx| {
                launcher.reveal_picked(window, cx);
            }))
            .on_action(cx.listener(|launcher, _: &CopyPath, _, cx| launcher.copy_picked(cx)))
            .on_action(cx.listener(|launcher, _: &Close, window, cx| launcher.close(window, cx)))
            .on_action(|_: &Quit, _, cx| cx.quit())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|launcher, _, window, cx| launcher.close(window, cx)),
            )
            .child(pill)
            .children(self.toast.clone().map(toast))
    }
}

fn icon(path: &'static str, size: f32) -> impl IntoElement {
    svg()
        .path(path)
        .flex_none()
        .size(px(size))
        .text_color(rgb(theme::DIM))
}

fn mark() -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(theme::ON_INK).into()),
        background_color: Some(rgb(theme::MARK).into()),
        ..HighlightStyle::default()
    }
}

fn button(
    id: &'static str,
    name: &'static str,
    keys: &'static str,
    is_main: bool,
) -> Stateful<Div> {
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
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .h(px(44.))
        .px(px(18.))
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
        .text_color(color)
        .child(name)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(dim)
                .child(keys),
        )
}

/// A mark that slides along the bottom of the field while files are read.
fn reading_line() -> impl IntoElement {
    div()
        .absolute()
        .top(px(FIELD_HEIGHT - 2.))
        .left(px(RADIUS))
        .right(px(RADIUS))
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

fn toast(text: SharedString) -> impl IntoElement {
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
