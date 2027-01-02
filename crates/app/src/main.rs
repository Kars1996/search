#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod field;
mod format;
mod launcher;
mod library;
mod motion;
mod parts;
mod settings;
mod settings_window;
mod system;
mod theme;
mod tray_menu;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, AppContext, AsyncApp, QuitMode, Result, Task, WindowBackgroundAppearance, WindowHandle,
    WindowOptions,
};

use crate::launcher::Launcher;
use crate::library::Library;
use crate::settings::Settings;
use crate::system::startup::IN_BACKGROUND;
use crate::system::{Event, tray};

fn main() -> Result<()> {
    let Some(events) = system::events()? else {
        return Ok(());
    };
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            if let Err(error) = start(events, cx) {
                eprintln!("Marker can't start: {error:#}");
                cx.quit();
            }
        });
    Ok(())
}

fn start(events: UnboundedReceiver<Event>, cx: &mut App) -> Result<()> {
    assets::load_fonts(cx)?;
    cx.set_quit_mode(QuitMode::Explicit);
    cx.set_reduce_motion(!system::shows_animations());
    field::bind_keys(cx);
    launcher::bind_keys(cx);
    settings_window::bind_keys(cx);
    Settings::load(cx);
    cx.on_app_quit(|_| {
        tray::hide();
        async {}
    })
    .detach();

    let library = Library::open(cx);
    let options = WindowOptions {
        titlebar: None,
        show: false,
        focus: false,
        is_resizable: false,
        is_movable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("bio.kars.marker".into()),
        ..WindowOptions::default()
    };
    let window = cx.open_window(options, |window, cx| {
        cx.new(|cx| Launcher::new(library, window, cx))
    });
    if !std::env::args().any(|argument| argument == IN_BACKGROUND) {
        system::send(Event::Toggle);
    }
    cx.spawn(async move |cx| {
        if let Err(error) = answer(events, window, cx).await {
            eprintln!("Marker has no window: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    Ok(())
}

async fn answer(
    mut events: UnboundedReceiver<Event>,
    window: Task<Result<WindowHandle<Launcher>>>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let window = window.await?;
    while let Some(event) = events.next().await {
        match event {
            Event::Toggle => window.update(cx, Launcher::toggle)?,
            Event::TrayClick => window.update(cx, Launcher::toggle_from_tray)?,
            Event::TrayMenu => cx.update(tray_menu::open),
            Event::Recorded(shortcut) => cx.update(|cx| {
                Settings::change(cx, |settings| {
                    settings.shortcut = shortcut.unwrap_or(settings.shortcut);
                });
            }),
        }
    }
    Ok(())
}
