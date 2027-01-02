use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Div, Entity, Focusable, FontWeight, Global,
    KeyBinding, MouseButton, PathPromptOptions, SharedString, Stateful, Window,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, actions, anchored, deferred, div,
    prelude::*, px, rgb, rgba, size,
};
use marker_engine::Place;

use crate::assets;
use crate::field::Field;
use crate::motion::{MOVE, Motion};
use crate::parts::{icon, menu, menu_item, round};
use crate::settings::Settings;
use crate::system::{self, Overlay, shortcut, startup};
use crate::theme;

const WIDTH: f32 = 700.;
const HEIGHT: f32 = 780.;
const LINE: f32 = 58.;
const SLIDE: Duration = Duration::from_millis(260);

const CONTEXT: &str = "Settings";

const PLACES: [(Place, &str); 3] = [
    (Place::Show, "Show"),
    (Place::Last, "Show last"),
    (Place::Skip, "Skip"),
];

actions!(settings, [Add, Leave]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Add, Some(CONTEXT)),
        KeyBinding::new("escape", Leave, Some(CONTEXT)),
    ]);
}

/// The window, while it is open.
struct Opened(AnyWindowHandle);

impl Global for Opened {}

struct SettingsWindow {
    /// The name of a folder that gets a rule.
    name: Entity<Field>,
    /// The rule whose menu is open.
    menu: Option<usize>,
    starts_with_windows: bool,
    /// How far each switch is on.
    switches: HashMap<SharedString, Motion>,
}

pub fn open(cx: &mut App) {
    if let Some(Opened(window)) = cx.try_global() {
        let window = *window;
        if window
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return;
        }
    }
    let room = cx
        .primary_display()
        .map_or(HEIGHT, |display| f32::from(display.bounds().size.height));
    let height = HEIGHT.min(room - 100.);
    let bounds = Bounds::centered(None, size(px(WIDTH), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("bio.kars.marker".into()),
        ..WindowOptions::default()
    };
    cx.spawn(async move |cx| {
        let window = cx
            .open_window(options, |window, cx| {
                cx.new(|cx| SettingsWindow::new(window, cx))
            })
            .await?;
        cx.update(|cx| cx.set_global(Opened(window.into())));
        window.update(cx, |_, window, _| {
            window.set_window_title("Marker settings");
            window.activate_window();
        })
    })
    .detach_and_log_err(cx);
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> SettingsWindow {
        Overlay::of(window);
        cx.observe_global::<Settings>(|_, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                shortcut::record(false);
                view.menu = None;
            }
            cx.notify();
        })
        .detach();
        let name = cx.new(|cx| Field::new("Folder name", cx));
        let focus = name.focus_handle(cx);
        window.focus(&focus, cx);
        SettingsWindow {
            name,
            menu: None,
            starts_with_windows: startup::starts_with_windows(),
            switches: HashMap::new(),
        }
    }

    fn close(&mut self, window: &mut Window) {
        shortcut::record(false);
        window.remove_window();
    }

    fn leave(&mut self, _: &Leave, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        } else {
            self.close(window);
        }
    }

    fn add_name(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().to_string();
        Settings::change(cx, |settings| settings.set_rule(&name, Place::Skip));
        self.name.update(cx, |field, cx| field.clear(cx));
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(folders))) = chosen.await {
                cx.update(|cx| {
                    Settings::change(cx, |settings| {
                        for folder in folders {
                            settings.set_folder_rule(&folder, Place::Skip);
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn switch(
        &mut self,
        name: SharedString,
        is_on: bool,
        flip: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = Instant::now();
        let on = if is_on { 1. } else { 0. };
        let motion = self
            .switches
            .entry(name.clone())
            .or_insert_with(|| Motion::still(on));
        let length = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            SLIDE
        };
        motion.go(on, length, MOVE, now);
        if !motion.is_done(now) {
            window.request_animation_frame();
        }
        let on = motion.value(now);
        let control = div()
            .id(name.clone())
            .relative()
            .flex_none()
            .w(px(60.))
            .h(px(36.))
            .rounded_full()
            .cursor_pointer()
            .bg(rgb(theme::mix(theme::CHIP, theme::INK, on)))
            .child(
                div()
                    .absolute()
                    .left(px(4. + 24. * on))
                    .top(px(4.))
                    .size(px(28.))
                    .rounded_full()
                    .bg(rgb(theme::mix(theme::DIM, theme::ON_INK, on))),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                flip(view, cx);
                cx.notify();
            }));
        line(name).child(control)
    }

    fn render_shortcut(&self, cx: &mut Context<Self>) -> Div {
        let is_recording = shortcut::is_recording();
        let keys = Settings::get(cx).shortcut.names().into_iter().map(key_cap);
        line("Shortcut").child(
            div()
                .id("shortcut")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(52.))
                .px(px(8.))
                .rounded(px(18.))
                .cursor_pointer()
                .bg(rgb(theme::RAISED))
                .hover(|style| style.bg(rgb(theme::CHIP)))
                .map(|this| {
                    if is_recording {
                        let hint = div().px(px(12.)).text_color(rgb(theme::DIM));
                        this.child(hint.child("Press the new keys"))
                    } else {
                        this.children(keys)
                    }
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    shortcut::record(!is_recording);
                    cx.notify();
                })),
        )
    }

    fn render_drives(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let drives = system::drives();
        if drives.len() < 2 {
            return Vec::new();
        }
        let searched = Settings::get(cx).drives();
        drives
            .into_iter()
            .map(|drive| {
                let letter = drive.display().to_string().replace('\\', "");
                let is_on = searched.contains(&drive);
                let is_last = is_on && searched.len() == 1;
                let flip = move |_: &mut Self, cx: &mut Context<Self>| {
                    if !is_last {
                        flip_drive(&drive, cx);
                    }
                };
                self.switch(format!("Search {letter}").into(), is_on, flip, window, cx)
            })
            .collect()
    }

    fn render_rule(&self, row: usize, cx: &mut Context<Self>) -> Div {
        let rule = &Settings::get(cx).rules[row];
        let place = rule.place;
        let folder = rule.folder.clone();
        let is_open = self.menu == Some(row);
        let name = PLACES
            .iter()
            .find_map(|(other, name)| (*other == place).then_some(*name));
        let button = div()
            .id(("place", row))
            .flex()
            .items_center()
            .justify_between()
            .w(px(140.))
            .h(px(44.))
            .px(px(18.))
            .rounded_full()
            .cursor_pointer()
            .bg(rgb(theme::RAISED))
            .hover(|style| style.bg(rgb(theme::CHIP)))
            .children(name)
            .child(icon(assets::DOWN, 10.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |view, _, _, cx| {
                view.menu = (!is_open).then_some(row);
                cx.notify();
            }));
        let choices = PLACES.map(|(choice, name)| {
            menu_item(name, name, choice == place).on_click(cx.listener(move |view, _, _, cx| {
                view.menu = None;
                Settings::change(cx, |settings| settings.rules[row].place = choice);
            }))
        });
        let choices = is_open.then(|| {
            deferred(
                anchored()
                    .snap_to_window_with_margin(px(16.))
                    .child(menu(choices).mt(px(8.)).w(px(180.)).shadow_lg()),
            )
        });
        line(folder)
            .child(div().child(button).child(
                // Without a height of its own, so that an open menu moves nothing.
                div().h_0().children(choices),
            ))
            .child(
                round(40.)
                    .id(("forget", row))
                    .child(icon(assets::CROSS, 12.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.menu = None;
                        Settings::change(cx, |settings| {
                            settings.rules.remove(row);
                        });
                    })),
            )
    }

    fn render_add(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .gap(px(8.))
            .pt(px(8.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .h(px(52.))
                    .px(px(20.))
                    .rounded_full()
                    .bg(rgb(theme::RAISED))
                    .child(div().flex_1().min_w_0().child(self.name.clone())),
            )
            .child(
                pill("add", "Add folder").on_click(cx.listener(|view, _, _, cx| view.add_name(cx))),
            )
            .child(
                pill("choose", "Choose folder")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_folder(cx))),
            )
    }

    fn render_top(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(92.))
            .pl(px(36.))
            .pr(px(24.))
            .child(
                div()
                    .font_family(theme::DISPLAY)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(32.))
                    .child("Settings"),
            )
            .child(
                round(44.)
                    .id("close")
                    .child(icon(assets::CLOSE, 12.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|view, _, window, _| view.close(window))),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let starts = self.starts_with_windows;
        let shows_newest = Settings::get(cx).shows_newest;
        let rules = Settings::get(cx).rules.len();
        let start = self.switch(
            "Open when Windows starts".into(),
            starts,
            move |view, _| match startup::start_with_windows(!starts) {
                Ok(()) => view.starts_with_windows = !starts,
                Err(error) => eprintln!("Marker can't change how Windows starts: {error}"),
            },
            window,
            cx,
        );
        let newest = self.switch(
            "Show newest files before you type".into(),
            shows_newest,
            move |_, cx| Settings::change(cx, |settings| settings.shows_newest = !shows_newest),
            window,
            cx,
        );
        let drives = self.render_drives(window, cx);
        let rules: Vec<_> = (0..rules).map(|row| self.render_rule(row, cx)).collect();
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|view, _: &Add, _, cx| view.add_name(cx)))
            .on_action(cx.listener(Self::leave))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    view.menu = None;
                    cx.notify();
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .rounded(px(32.))
            .border_1()
            .border_color(rgba(theme::EDGE))
            .bg(rgb(theme::PILL))
            .font_family(theme::TEXT)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(16.))
            .text_color(rgb(theme::INK))
            .child(self.render_top(cx))
            .child(
                div()
                    .id("lines")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pl(px(36.))
                    .pr(px(28.))
                    .pb(px(28.))
                    .child(self.render_shortcut(cx))
                    .child(start)
                    .child(newest)
                    .children(drives)
                    .child(
                        div()
                            .pt(px(28.))
                            .pb(px(8.))
                            .font_family(theme::DISPLAY)
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_size(px(22.))
                            .child("Folders"),
                    )
                    .children(rules)
                    .child(self.render_add(cx)),
            )
    }
}

fn flip_drive(drive: &PathBuf, cx: &mut App) {
    Settings::change(cx, |settings| {
        let left_out = &mut settings.left_out_drives;
        match left_out.iter().position(|other| other == drive) {
            Some(place) => {
                left_out.remove(place);
            }
            None => left_out.push(drive.clone()),
        }
    });
}

/// One setting: its name, and room for a control behind it.
fn line(name: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(LINE))
        .child(div().flex_1().min_w_0().truncate().child(name.into()))
}

fn pill(id: &'static str, name: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(52.))
        .px(px(22.))
        .rounded_full()
        .cursor_pointer()
        .bg(rgb(theme::CONTROL))
        .hover(|style| style.bg(rgb(theme::CONTROL_HOVER)))
        .child(name)
}

fn key_cap(name: String) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(36.))
        .min_w(px(38.))
        .px(px(12.))
        .rounded(px(11.))
        .border_b_2()
        .border_color(rgb(theme::CAP_EDGE))
        .bg(rgb(theme::INK))
        .text_color(rgb(theme::ON_INK))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name)
}
