//! The pill, and the panel it opens into.

mod bar;
mod filters;
mod layout;
mod list;
mod menu;
mod parts;
mod previews;
mod scroll;
mod side;
mod view;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, Focusable, KeyBinding, Point, SharedString,
    Task, Window, actions,
};
use marker_engine::Id;

use crate::field::{Backspace, Changed, Field};
use crate::library::{Files, Library};
use crate::motion::{MOVE, Motion, OUT};
use crate::settings::Settings;
use crate::system::Overlay;

use filters::{Filters, KINDS};
use layout::{FIELD_HEIGHT, Layout, PANEL_ROW_HEIGHT, ROW_HEIGHT};
use menu::Menu;
use previews::Previews;
use scroll::Scroll;

const CONTEXT: &str = "Launcher";

/// How many files the pill shows.
const MOST_ROWS: usize = 5;

const FADE: Duration = Duration::from_millis(140);
const LEAVE: Duration = Duration::from_millis(90);
const TURN: Duration = Duration::from_millis(520);
const TOAST: Duration = Duration::from_millis(1800);
const LABEL: Duration = Duration::from_millis(700);
/// The longest time between pressing and letting go of the mouse in a click.
const CLICK: Duration = Duration::from_millis(500);

actions!(
    launcher,
    [
        Up,
        Down,
        PageUp,
        PageDown,
        Open,
        Reveal,
        CopyPath,
        Grow,
        Close,
        ShowSettings,
        Quit
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("enter", Open, context),
        KeyBinding::new("ctrl-enter", Reveal, context),
        KeyBinding::new("ctrl-c", CopyPath, context),
        KeyBinding::new("tab", Grow, context),
        KeyBinding::new("escape", Close, context),
        KeyBinding::new("ctrl-,", ShowSettings, context),
        KeyBinding::new("ctrl-q", Quit, context),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Pill,
    Panel,
}

/// What the mouse is dragging.
#[derive(Clone, Copy)]
enum Hold {
    Knob,
    /// Where the mouse was when the panel had no offset.
    Panel(Point<f32>),
}

/// The ids only fit the index that was searched.
#[derive(Default)]
struct Found {
    index: Files,
    files: Vec<Id>,
    text: String,
    filters: Filters,
}

pub struct Launcher {
    library: Entity<Library>,
    field: Entity<Field>,
    overlay: Option<Overlay>,
    is_open: bool,
    /// When the pill closed because you clicked somewhere else.
    lost_focus: Option<Instant>,
    mode: Mode,
    shows_newest: bool,
    filters: Filters,
    found: Found,
    picked: usize,
    search: Task<()>,
    previews: Previews,
    toast: Option<SharedString>,
    toast_end: Task<()>,

    is_full: bool,
    /// How far the panel was dragged from the middle of the screen.
    offset: Point<f32>,
    hold: Option<Hold>,
    scroll: Scroll,
    has_label: bool,
    label_end: Task<()>,
    menu: Option<Menu>,
    /// The menu to draw while it fades out.
    last_menu: Menu,
    region: Task<()>,

    openness: Motion,
    turn: Motion,
    full: Motion,
    height: Motion,
    rows: [Motion; MOST_ROWS],
    chips: [Motion; KINDS.len()],
    label: Motion,
    menu_shown: Motion,
}

impl Launcher {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Launcher {
        let field = cx.new(|cx| Field::new("Find a file", cx));
        cx.subscribe(&field, |launcher, _, _: &Changed, cx| {
            launcher.shows_newest = false;
            launcher.search_from_top(cx);
        })
        .detach();
        cx.observe(&library, |launcher, _, cx| {
            if launcher.is_open {
                launcher.search(cx);
            }
        })
        .detach();
        cx.observe_window_activation(window, |launcher, window, cx| {
            if !window.is_window_active() && launcher.is_open && launcher.mode == Mode::Pill {
                launcher.close(window, cx);
                launcher.lost_focus = Some(Instant::now());
            }
        })
        .detach();
        // Alt+F4 would take away the only window, and the shortcut needs it.
        let launcher = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = launcher.update(cx, |launcher, cx| launcher.close(window, cx));
            false
        });
        Launcher {
            library,
            field,
            overlay: Overlay::without_frame(window),
            is_open: false,
            lost_focus: None,
            mode: Mode::Pill,
            shows_newest: false,
            filters: Filters::default(),
            found: Found::default(),
            picked: 0,
            search: Task::ready(()),
            previews: Previews::default(),
            toast: None,
            toast_end: Task::ready(()),
            is_full: false,
            offset: Point::default(),
            hold: None,
            scroll: Scroll::default(),
            has_label: false,
            label_end: Task::ready(()),
            menu: None,
            last_menu: Menu::Sort,
            region: Task::ready(()),
            openness: Motion::still(0.),
            turn: Motion::still(0.),
            full: Motion::still(0.),
            height: Motion::still(FIELD_HEIGHT),
            rows: [Motion::still(ROW_HEIGHT); MOST_ROWS],
            chips: [Motion::still(0.); KINDS.len()],
            label: Motion::still(0.),
            menu_shown: Motion::still(0.),
        }
    }

    /// Brings a panel that is behind other windows to the front instead of closing it.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open {
            self.open(window, cx);
        } else if window.is_window_active() {
            self.close(window, cx);
        } else {
            window.activate_window();
        }
    }

    /// A press on the tray icon takes the focus, which closes the pill before the click arrives.
    pub fn toggle_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closed_it = self.lost_focus.is_some_and(|at| at.elapsed() < CLICK);
        if self.is_open || !closed_it {
            self.toggle(window, cx);
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_open = true;
        self.openness.go(1., FADE, OUT, Instant::now());
        if self.mode == Mode::Panel {
            // It was still closing.
            self.become_pill(cx);
        }
        self.library.update(cx, |library, _| library.watch(true));
        self.shows_newest = Settings::get(cx).shows_newest;
        self.search(cx);
        self.field.update(cx, |field, cx| field.select_all(cx));
        let focus = self.field.focus_handle(cx);
        window.focus(&focus, cx);
        window.activate_window();
        self.change_overlay(Overlay::show, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        self.library.update(cx, |library, _| library.watch(false));
        self.hold = None;
        self.menu = None;
        self.openness.go(0., LEAVE, OUT, Instant::now());
        cx.spawn_in(window, async move |launcher, cx| {
            cx.background_executor().timer(LEAVE).await;
            let _ = launcher.update_in(cx, |launcher, window, cx| {
                if launcher.is_open {
                    return;
                }
                launcher.toast = None;
                launcher.become_pill(cx);
                launcher.shows_newest = false;
                launcher.search(cx);
                for picture in launcher.previews.clear() {
                    cx.drop_image(picture, Some(window));
                }
                launcher.change_overlay(Overlay::hide, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Windows calls back into GPUI when a window changes, so this waits until GPUI is done.
    fn change_overlay(&self, change: impl FnOnce(Overlay) + 'static, cx: &mut Context<Self>) {
        if let Some(overlay) = self.overlay {
            cx.spawn(async move |_, _| change(overlay)).detach();
        }
    }

    /// Turns back without motion, for when nobody sees it.
    fn become_pill(&mut self, cx: &mut Context<Self>) {
        self.mode = Mode::Pill;
        self.turn = Motion::still(0.);
        self.is_full = false;
        self.full = Motion::still(0.);
        self.offset = Point::default();
        self.region = Task::ready(());
        self.leave_panel(cx);
    }

    /// The pill can't show filters or a place further down the list, so it has none.
    fn leave_panel(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.hold = None;
        self.scroll = Scroll::default();
        if self.picked >= MOST_ROWS {
            self.picked = 0;
        }
        if self.filters != Filters::default() {
            self.filters = Filters::default();
            self.search_from_top(cx);
        }
    }

    fn grow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Panel {
            return;
        }
        self.mode = Mode::Panel;
        self.turn.go(1., TURN, MOVE, Instant::now());
        self.search(cx);
        self.reshape(window, cx);
    }

    fn shrink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Pill;
        self.turn.go(0., TURN, MOVE, Instant::now());
        self.shows_newest = self.text(cx).is_empty();
        self.leave_panel(cx);
        self.reshape(window, cx);
    }

    fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_full = !self.is_full;
        self.full
            .go(f32::from(self.is_full), TURN, MOVE, Instant::now());
        self.reshape(window, cx);
    }

    /// Gives the window room to move in, and takes it away again once the panel stands still.
    fn reshape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_overlay(Overlay::keep_all, cx);
        self.region = if self.mode == Mode::Panel {
            cx.spawn_in(window, async move |launcher, cx| {
                cx.background_executor().timer(TURN).await;
                let _ = launcher.update_in(cx, |launcher, window, cx| {
                    launcher.keep_only_panel(window, cx);
                });
            })
        } else {
            Task::ready(())
        };
        cx.notify();
    }

    fn start_drag(&mut self, hold: Hold, cx: &mut Context<Self>) {
        self.hold = Some(hold);
        // The mouse has to stay over the window for as long as it drags.
        self.change_overlay(Overlay::keep_all, cx);
        cx.notify();
    }

    fn keep_only_panel(&self, window: &Window, cx: &mut Context<Self>) {
        // The end of the drag calls this again.
        if self.hold.is_some() {
            return;
        }
        let panel = self.layout(Instant::now(), window).frame;
        let part = panel.in_dots(window.scale_factor());
        self.change_overlay(move |overlay| overlay.keep_only(part), cx);
    }

    fn layout(&self, now: Instant, window: &Window) -> Layout {
        Layout::new(
            window.viewport_size(),
            self.height.value(now),
            self.offset,
            self.turn.value(now),
            self.full.value(now),
        )
    }

    fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.menu = None;
            cx.notify();
        } else if self.mode == Mode::Panel {
            self.shrink(window, cx);
        } else {
            self.close(window, cx);
        }
    }

    fn text(&self, cx: &App) -> String {
        self.field.read(cx).text().trim().to_string()
    }

    fn search_from_top(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.picked = 0;
        self.scroll = Scroll::default();
        self.search(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let index = self.library.read(cx).files().clone();
        let text = self.text(cx);
        if text.is_empty() && !self.shows_newest && self.mode == Mode::Pill {
            self.search = Task::ready(());
            self.found = Found::default();
            cx.notify();
            return;
        }
        let filters = self.filters.clone();
        self.search = cx.spawn(async move |launcher, cx| {
            let found = cx
                .background_spawn(async move {
                    let files = filters.search(text.clone(), &index.read());
                    Found {
                        index,
                        files,
                        text,
                        filters,
                    }
                })
                .await;
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.show(found);
                launcher.picked = launcher.picked.min(launcher.row_count().saturating_sub(1));
                cx.notify();
            });
        });
    }

    fn show(&mut self, found: Found) {
        let old = std::mem::replace(&mut self.found, found);
        if !self.keep_picked(&old) && matches!(self.menu, Some(Menu::File(_))) {
            self.menu = None;
        }
    }

    /// When only the files changed, the picked one stays picked and the rows in view stay in place.
    /// Returns whether it is still the same file.
    fn keep_picked(&mut self, old: &Found) -> bool {
        let is_same_search = old.index.is_same(&self.found.index)
            && old.text == self.found.text
            && old.filters == self.found.filters;
        if !is_same_search {
            return false;
        }
        let picked = old.files.get(self.picked);
        let Some(row) = picked.and_then(|id| self.found.files.iter().position(|new| new == id))
        else {
            return false;
        };
        if self.mode == Mode::Panel {
            self.scroll.keep(self.picked, row);
        } else if row >= MOST_ROWS {
            return false;
        }
        self.picked = row;
        true
    }

    fn set_filters(&mut self, cx: &mut Context<Self>, set: impl FnOnce(&mut Filters)) {
        set(&mut self.filters);
        self.search_from_top(cx);
        cx.notify();
    }

    fn search_in(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.grow(window, cx);
        self.field.update(cx, |field, cx| field.clear(cx));
        self.set_filters(cx, |filters| filters.folder = Some(folder));
    }

    /// Backspace in an empty field takes away the folder in front of it.
    fn leave_folder(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.filters.folder.is_some() {
            self.set_filters(cx, |filters| filters.folder = None);
        }
    }

    fn row_count(&self) -> usize {
        match self.mode {
            Mode::Pill => self.found.files.len().min(MOST_ROWS),
            Mode::Panel => self.found.files.len(),
        }
    }

    fn picked_path(&self) -> Option<PathBuf> {
        let id = self.found.files.get(self.picked)?;
        Some(self.found.index.read().path(*id))
    }

    fn pick(&mut self, row: usize, cx: &mut Context<Self>) {
        self.picked = row;
        cx.notify();
    }

    fn step(&mut self, rows: isize, window: &Window, cx: &mut Context<Self>) {
        let last = self.row_count().saturating_sub(1);
        self.pick(self.picked.saturating_add_signed(rows).min(last), cx);
        if self.mode == Mode::Panel {
            let room = self.list_room(window);
            self.scroll.show(self.picked, room);
        }
    }

    /// The height of the list in the panel, once it stands still.
    fn list_room(&self, window: &Window) -> f32 {
        let full = f32::from(self.is_full);
        Layout::new(window.viewport_size(), 0., self.offset, 1., full)
            .list()
            .height
    }

    fn page(&self, window: &Window) -> isize {
        (self.list_room(window) / PANEL_ROW_HEIGHT) as isize - 1
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.found.files.is_empty() && self.text(cx).is_empty() {
            self.shows_newest = true;
            self.search(cx);
        } else {
            self.step(1, window, cx);
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, window, cx);
    }

    fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        self.step(self.page(window), window, cx);
    }

    fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        self.step(-self.page(window), window, cx);
    }

    /// Shows a message when the picked file is no longer there.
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
            self.close_pill(window, cx);
        }
    }

    fn reveal_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.existing_path(cx) {
            cx.reveal_path(&path);
            self.close_pill(window, cx);
        }
    }

    /// The panel stays open, so that you can go through more files.
    fn close_pill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Pill {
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

    /// Shows where you are in the list for as long as it moves.
    fn show_label(&mut self, cx: &mut Context<Self>) {
        self.has_label = true;
        self.label_end = cx.spawn(async move |launcher, cx| {
            cx.background_executor().timer(LABEL).await;
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.has_label = false;
                cx.notify();
            });
        });
        cx.notify();
    }
}
