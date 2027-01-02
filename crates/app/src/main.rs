#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod field;
mod format;
mod launcher;
mod library;
mod motion;
mod previews;
mod system;
mod theme;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{App, AppContext, QuitMode, Result, WindowBackgroundAppearance, WindowOptions};

use crate::launcher::Launcher;
use crate::library::Library;

fn main() -> Result<()> {
    let Some(wake_ups) = system::wake_ups()? else {
        return Ok(());
    };
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            if let Err(error) = start(wake_ups, cx) {
                eprintln!("Marker can't start: {error:#}");
                cx.quit();
            }
        });
    Ok(())
}

fn start(mut wake_ups: UnboundedReceiver<()>, cx: &mut App) -> Result<()> {
    assets::load_fonts(cx)?;
    cx.set_quit_mode(QuitMode::Explicit);
    cx.set_reduce_motion(!system::shows_animations());
    field::bind_keys(cx);
    launcher::bind_keys(cx);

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
    cx.spawn(async move |cx| {
        let window = window.await?;
        while wake_ups.next().await.is_some() {
            window.update(cx, |launcher, window, cx| launcher.toggle(window, cx))?;
        }
        anyhow::Ok(())
    })
    .detach();
    Ok(())
}
