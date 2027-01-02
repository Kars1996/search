use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

pub const FIND: &str = "find.svg";
pub const CROSS: &str = "cross.svg";
pub const FOLDER: &str = "folder.svg";
pub const SETTINGS: &str = "settings.svg";
pub const DOWN: &str = "down.svg";
pub const CHECK: &str = "check.svg";
pub const SHRINK: &str = "shrink.svg";
pub const FILL: &str = "fill.svg";
pub const CLOSE: &str = "close.svg";

/// The icons, which are part of the program.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let icon: Option<&[u8]> = match path {
            FIND => Some(include_bytes!("../assets/icons/find.svg")),
            CROSS => Some(include_bytes!("../assets/icons/cross.svg")),
            FOLDER => Some(include_bytes!("../assets/icons/folder.svg")),
            SETTINGS => Some(include_bytes!("../assets/icons/settings.svg")),
            DOWN => Some(include_bytes!("../assets/icons/down.svg")),
            CHECK => Some(include_bytes!("../assets/icons/check.svg")),
            SHRINK => Some(include_bytes!("../assets/icons/shrink.svg")),
            FILL => Some(include_bytes!("../assets/icons/fill.svg")),
            CLOSE => Some(include_bytes!("../assets/icons/close.svg")),
            _ => None,
        };
        Ok(icon.map(Cow::Borrowed))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts: [&[u8]; 4] = [
        include_bytes!("../assets/fonts/instrument-sans-400.ttf"),
        include_bytes!("../assets/fonts/instrument-sans-500.ttf"),
        include_bytes!("../assets/fonts/instrument-sans-600.ttf"),
        include_bytes!("../assets/fonts/bricolage-grotesque-800.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.into_iter().map(Cow::Borrowed).collect())
}
