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

pub fn date(unix_seconds: u32) -> String {
    let changed = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(unix_seconds.into());
    day(
        changed.to_zoned(TimeZone::system()).date(),
        Zoned::now().date(),
    )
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
