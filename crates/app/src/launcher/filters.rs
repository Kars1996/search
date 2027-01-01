use std::path::PathBuf;

use jiff::{ToSpan, Zoned};
use marker_engine::{Id, Index, Kind, Query, Sort};

pub const KINDS: [(Option<Kind>, &str); 8] = [
    (None, "All"),
    (Some(Kind::Folder), "Folders"),
    (Some(Kind::Picture), "Pictures"),
    (Some(Kind::Video), "Videos"),
    (Some(Kind::Music), "Music"),
    (Some(Kind::Code), "Code"),
    (Some(Kind::Document), "Documents"),
    (Some(Kind::Archive), "Archives"),
];

pub const SORTS: [(Sort, &str); 4] = [
    (Sort::Best, "Best match"),
    (Sort::Newest, "Newest"),
    (Sort::Name, "A to Z"),
    (Sort::Largest, "Largest"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Time {
    #[default]
    Any,
    Today,
    Week,
    Month,
    Year,
}

pub const TIMES: [(Time, &str); 5] = [
    (Time::Any, "Any time"),
    (Time::Today, "Today"),
    (Time::Week, "Past week"),
    (Time::Month, "Past month"),
    (Time::Year, "Past year"),
];

impl Time {
    /// The start of the first day that counts, in seconds since 1970.
    fn since(self, now: &Zoned) -> Option<u32> {
        let back = match self {
            Time::Any => return None,
            Time::Today => 0.days(),
            Time::Week => 7.days(),
            Time::Month => 1.month(),
            Time::Year => 1.year(),
        };
        let day = now.checked_sub(back).ok()?.start_of_day().ok()?;
        u32::try_from(day.timestamp().as_second()).ok()
    }
}

/// The least number of bytes of a file, and how the panel calls it.
pub const SIZES: [(u64, &str); 4] = [
    (0, "Any size"),
    (1 << 20, "Over 1 MB"),
    (100 << 20, "Over 100 MB"),
    (1 << 30, "Over 1 GB"),
];

/// Everything that narrows or orders a search besides its text.
#[derive(Clone, Default, PartialEq)]
pub struct Filters {
    pub kind: Option<Kind>,
    pub time: Time,
    pub at_least: u64,
    /// Only files somewhere inside this folder.
    pub folder: Option<PathBuf>,
    pub sort: Sort,
}

impl Filters {
    pub fn search(&self, text: String, index: &Index) -> Vec<Id> {
        let folder = match &self.folder {
            None => None,
            Some(path) => match index.folder(path) {
                Some(id) => Some(id),
                None => return Vec::new(),
            },
        };
        index.search(&Query {
            text,
            kind: self.kind,
            folder,
            since: self.time.since(&Zoned::now()),
            at_least: self.at_least,
            sort: self.sort,
        })
    }

    /// Whether files are left out. The order leaves out nothing.
    pub fn is_narrow(&self) -> bool {
        let widest = Filters {
            sort: self.sort,
            ..Filters::default()
        };
        *self != widest
    }
}

/// The name that goes with a value in one of the lists above.
pub fn name_of<T: PartialEq>(choices: &[(T, &'static str)], value: &T) -> &'static str {
    choices
        .iter()
        .find_map(|(choice, name)| (choice == value).then_some(*name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_back_to_the_start_of_a_day() {
        let now: Zoned = "2027-03-31T15:20:00[Europe/Amsterdam]".parse().unwrap();
        for (time, day) in [
            (Time::Today, "2027-03-31T00:00:00[Europe/Amsterdam]"),
            (Time::Week, "2027-03-24T00:00:00[Europe/Amsterdam]"),
            (Time::Month, "2027-02-28T00:00:00[Europe/Amsterdam]"),
            (Time::Year, "2026-03-31T00:00:00[Europe/Amsterdam]"),
        ] {
            let day: Zoned = day.parse().unwrap();
            assert_eq!(time.since(&now), Some(day.timestamp().as_second() as u32));
        }
        assert_eq!(Time::Any.since(&now), None);
    }

    #[test]
    fn an_order_is_not_a_filter() {
        let mut filters = Filters {
            sort: Sort::Name,
            ..Filters::default()
        };
        assert!(!filters.is_narrow());
        filters.at_least = 1;
        assert!(filters.is_narrow());
    }
}
