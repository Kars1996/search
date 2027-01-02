use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gpui::{App, BorrowAppContext, Global};
use marker_engine::{Place, Rule};
use serde::{Deserialize, Serialize};

use crate::system::{self, Shortcut};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shortcut: Shortcut,
    /// Shows your newest files before you type.
    pub shows_newest: bool,
    pub left_out_drives: Vec<PathBuf>,
    pub rules: Vec<Rule>,
}

impl Global for Settings {}

impl Default for Settings {
    fn default() -> Settings {
        let mut rules = vec![
            Rule::new("node_modules", Place::Skip),
            Rule::new(".git", Place::Skip),
            Rule::new("AppData", Place::Last),
        ];
        let of_windows = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)"];
        let folders = of_windows
            .into_iter()
            .filter_map(|name| std::env::var(name).ok());
        rules.extend(folders.map(|folder| Rule::new(folder, Place::Last)));
        Settings {
            shortcut: Shortcut::default(),
            shows_newest: false,
            left_out_drives: Vec::new(),
            rules,
        }
    }
}

pub fn folder() -> io::Result<PathBuf> {
    let folder = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(folder).join("Marker"))
}

fn file() -> io::Result<PathBuf> {
    Ok(folder()?.join("settings.json"))
}

impl Settings {
    /// A file with mistakes in it is kept under another name, to repair by hand.
    pub fn load(cx: &mut App) {
        let settings = match file().and_then(fs::read) {
            Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|error| {
                eprintln!("Marker can't read its settings: {error}");
                if let Ok(file) = file() {
                    let _ = fs::rename(&file, file.with_extension("broken.json"));
                }
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        settings.shortcut.make_current();
        cx.set_global(settings);
    }

    pub fn get(cx: &App) -> &Settings {
        cx.global()
    }

    pub fn change(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        cx.update_global(|settings: &mut Settings, _| {
            change(settings);
            settings.shortcut.make_current();
            if let Err(error) = settings.save() {
                eprintln!("Marker can't save its settings: {error}");
            }
        });
    }

    fn save(&self) -> io::Result<()> {
        let file = file()?;
        fs::create_dir_all(folder()?)?;
        let unfinished = file.with_extension("new");
        fs::write(&unfinished, serde_json::to_vec_pretty(self)?)?;
        fs::rename(unfinished, file)
    }

    pub fn drives(&self) -> Vec<PathBuf> {
        let mut drives = system::drives();
        drives.retain(|drive| !self.left_out_drives.contains(drive));
        drives
    }

    /// The last drive stays in, because Marker would have nothing to search.
    pub fn leave_out_drive(&mut self, drive: &PathBuf) {
        let searched = self.drives();
        if searched.len() > 1 && searched.contains(drive) {
            self.left_out_drives.push(drive.clone());
        }
    }

    pub fn set_rule(&mut self, folder: &str, place: Place) {
        let folder = folder.trim().trim_end_matches('\\');
        // A drive such as `D:` has no rule, but is left out as a whole.
        if folder.is_empty() || folder.ends_with(':') {
            return;
        }
        let rule = Rule::new(folder, place);
        let is_same = |old: &&mut Rule| old.folder.to_lowercase() == folder.to_lowercase();
        match self.rules.iter_mut().find(is_same) {
            Some(old) => *old = rule,
            None => self.rules.push(rule),
        }
    }

    pub fn set_folder_rule(&mut self, folder: &Path, place: Place) {
        self.set_rule(&folder.display().to_string(), place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_what_the_file_lacks() {
        let settings: Settings = serde_json::from_str(r#"{ "shows_newest": true }"#).unwrap();
        assert!(settings.shows_newest);
        assert_eq!(settings.shortcut, Shortcut::default());
        assert!(!settings.rules.is_empty());
    }

    #[test]
    fn a_folder_has_one_rule() {
        let mut settings = Settings::default();
        let count = settings.rules.len();
        settings.set_rule(" Node_Modules ", Place::Last);
        assert_eq!(settings.rules.len(), count);
        assert_eq!(settings.rules[0].place, Place::Last);
        settings.set_folder_rule(Path::new(r"C:\Work\old\"), Place::Skip);
        assert_eq!(settings.rules[count].folder, r"C:\Work\old");
        settings.set_rule("  ", Place::Skip);
        assert_eq!(settings.rules.len(), count + 1);
    }
}
