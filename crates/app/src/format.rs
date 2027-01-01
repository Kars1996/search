use std::path::Path;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

/// The end of a file name, short enough for the small square in front of it.
pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, end)) => end.chars().take(4).collect(),
        None => String::new(),
    }
}

/// A folder without the part that all of your own folders start with.
pub fn folder(path: &Path) -> String {
    short_folder(path, std::env::home_dir().as_deref())
}

fn short_folder(path: &Path, home: Option<&Path>) -> String {
    let inside = home.and_then(|home| path.strip_prefix(home).ok());
    match inside {
        Some(inside) if inside != Path::new("") => inside.display().to_string(),
        _ => path.display().to_string(),
    }
}

pub fn date(unix_seconds: u32) -> String {
    let changed = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(unix_seconds.into());
    day(
        changed.to_zoned(TimeZone::system()).date(),
        Zoned::now().date(),
    )
}

pub fn month(unix_seconds: u32) -> String {
    let changed = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(unix_seconds.into());
    changed
        .to_zoned(TimeZone::system())
        .strftime("%B %Y")
        .to_string()
}

pub fn size(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = "B";
    for larger in ["KB", "MB", "GB", "TB"] {
        if size < 1000. {
            break;
        }
        size /= 1024.;
        unit = larger;
    }
    if unit != "B" && size < 9.95 {
        format!("{size:.1} {unit}")
    } else {
        format!("{size:.0} {unit}")
    }
}

/// A number with a comma after every three digits.
pub fn count(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn day(changed: Date, today: Date) -> String {
    if changed == today {
        "Today".into()
    } else if changed.tomorrow().is_ok_and(|next| next == today) {
        "Yesterday".into()
    } else if changed.year() == today.year() {
        changed.strftime("%-d %b").to_string()
    } else {
        changed.strftime("%-d %b %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_dates() {
        let today = Date::constant(2027, 1, 1);
        for (changed, text) in [
            (today, "Today"),
            (Date::constant(2026, 12, 31), "Yesterday"),
            (Date::constant(2026, 12, 30), "30 Dec 2026"),
            (Date::constant(2027, 3, 4), "4 Mar"),
        ] {
            assert_eq!(day(changed, today), text);
        }
    }

    #[test]
    fn shortens_your_own_folders() {
        let home = Some(Path::new(r"C:\Users\kars"));
        for (path, text) in [
            (r"C:\Users\kars\Pictures\2026", r"Pictures\2026"),
            (r"C:\Users\kars", r"C:\Users\kars"),
            (r"D:\Games", r"D:\Games"),
        ] {
            assert_eq!(short_folder(Path::new(path), home), text);
        }
    }

    #[test]
    fn shortens_sizes() {
        for (bytes, text) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (15 * 1024, "15 KB"),
            (1023 * 1024, "1.0 MB"),
            (5 * 1024 * 1024 * 1024, "5.0 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn puts_commas_in_numbers() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (3498362, "3,498,362"),
        ] {
            assert_eq!(count(number), text);
        }
    }

    #[test]
    fn takes_the_extension() {
        for (name, end) in [
            ("main.rs", "rs"),
            ("a.tar.gz", "gz"),
            ("Makefile", ""),
            ("site.webmanifest", "webm"),
        ] {
            assert_eq!(extension(name), end);
        }
    }
}
