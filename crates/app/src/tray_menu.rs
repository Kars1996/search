//! The menu of the icon next to the clock.

use gpui::{
    App, Bounds, Context, IntoElement, Render, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, prelude::*, px, rgb, size,
};

use crate::parts::{menu, menu_height, menu_item};
use crate::settings_window;
use crate::system::{Event, Overlay, send};
use crate::theme;

const WIDTH: f32 = 220.;

struct Item {
    name: &'static str,
    run: fn(&mut App),
}

const ITEMS: [Item; 3] = [
    Item {
        name: "Find a file",
        run: |_| send(Event::Toggle),
    },
    Item {
        name: "Settings",
        run: settings_window::open,
    },
    Item {
        name: "Quit",
        run: |cx| cx.quit(),
    },
];

struct TrayMenu;

/// Opens the menu above the mouse. It closes when you click somewhere else.
pub fn open(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(WIDTH), px(menu_height(ITEMS.len()))), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        show: false,
        focus: false,
        is_resizable: false,
        is_movable: false,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        ..WindowOptions::default()
    };
    cx.spawn(async move |cx| {
        let window = cx
            .open_window(options, |_, cx| cx.new(|_| TrayMenu))
            .await?;
        let overlay = window.update(cx, |_, window, _| Overlay::of(window))?;
        if let Some(overlay) = overlay {
            overlay.show_at_mouse();
        }
        window.update(cx, |_, window, cx| {
            window.activate_window();
            cx.observe_window_activation(window, |_, window, _| {
                if !window.is_window_active() {
                    window.remove_window();
                }
            })
            .detach();
        })
    })
    .detach_and_log_err(cx);
}

impl Render for TrayMenu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = ITEMS.map(|Item { name, run }| {
            menu_item(name, name, false).on_click(move |_, window, cx| {
                window.remove_window();
                cx.defer(run);
            })
        });
        menu(items)
            .size_full()
            .font_family(theme::TEXT)
            .text_color(rgb(theme::INK))
    }
}
