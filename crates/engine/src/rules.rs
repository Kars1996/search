//! Which folders to leave out, and which to show after everything else.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::fold::fold;

/// What to do with the files in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Show,
    /// Below every other result.
    Last,
    Skip,
}

impl Place {
    /// The place that `place as u8` came from.
    pub(crate) fn from_number(number: u8) -> Option<Place> {
        [Place::Show, Place::Last, Place::Skip]
            .get(usize::from(number))
            .copied()
    }
}

/// A rule for one folder, or for every folder with the same name. It counts for everything inside,
/// until a folder in there has a rule of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// A name such as `node_modules`, or a whole path.
    pub folder: String,
    pub place: Place,
}

impl Rule {
    pub fn new(folder: impl Into<String>, place: Place) -> Rule {
        Rule {
            folder: folder.into(),
            place,
        }
    }

    fn parts(&self) -> (Around, Vec<u8>) {
        let folder = self.folder.trim_end_matches('\\');
        match folder.rsplit_once('\\') {
            Some((around, name)) => (Some(fold(around)), fold(name)),
            None => (None, fold(folder)),
        }
    }

    pub fn is_for_one_folder(&self) -> bool {
        self.parts().0.is_some()
    }
}

/// The folded path of the folder around the one that a rule is for. Without it, the rule is for
/// every folder with the name.
type Around = Option<Vec<u8>>;

/// Rules by the folded name of their folder, to look up quickly.
#[derive(Default)]
pub(crate) struct Rules {
    list: Vec<Rule>,
    by_name: HashMap<Vec<u8>, Vec<(Around, Place)>>,
}

impl Rules {
    pub fn new(list: &[Rule]) -> Rules {
        let mut by_name: HashMap<_, Vec<_>> = HashMap::new();
        for rule in list {
            let (around, name) = rule.parts();
            by_name.entry(name).or_default().push((around, rule.place));
        }
        Rules {
            list: list.to_vec(),
            by_name,
        }
    }

    pub fn list(&self) -> &[Rule] {
        &self.list
    }

    /// The rule for a folder with this folded name. `around` gives the folded path of the folder
    /// it is in, without a backslash at the end. A rule for one folder wins from one for a name.
    pub fn place_of(&self, name: &[u8], around: impl FnOnce() -> Vec<u8>) -> Option<Place> {
        let rules = self.by_name.get(name)?;
        let for_name = rules.iter().find(|(around, _)| around.is_none());
        let for_folder = if rules.iter().any(|(around, _)| around.is_some()) {
            let here = Some(around());
            rules.iter().find(|(around, _)| *around == here)
        } else {
            None
        };
        for_folder.or(for_name).map(|(_, place)| *place)
    }

    /// Whether everything that `new` shows was read under these rules too.
    pub fn cover(&self, new: &Rules) -> bool {
        self.list.iter().all(|rule| {
            if rule.place != Place::Skip {
                return true;
            }
            let (around, name) = rule.parts();
            let same_name = new.by_name.get(&name).map_or(&[][..], Vec::as_slice);
            let is_skipped = same_name.contains(&(around.clone(), Place::Skip));
            let skips_by_name = around.is_none();
            // A new rule for one folder can bring back a folder that was skipped for its name.
            let brings_back = skips_by_name
                && same_name.iter().any(|(around, place)| {
                    around.is_some()
                        && *place != Place::Skip
                        && !self.by_name[&name]
                            .iter()
                            .any(|(old, place)| old == around && *place != Place::Skip)
                });
            is_skipped && !brings_back
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(list: &[(&str, Place)]) -> Rules {
        let list: Vec<Rule> = list
            .iter()
            .map(|(folder, place)| Rule::new(*folder, *place))
            .collect();
        Rules::new(&list)
    }

    #[test]
    fn one_folder_wins_from_a_name() {
        let rules = rules(&[("Build", Place::Skip), (r"C:\Work\build\", Place::Show)]);
        let place = |around: &str| rules.place_of(b"build", || fold(around));
        assert_eq!(place(r"C:\Work"), Some(Place::Show));
        assert_eq!(place(r"C:\Other"), Some(Place::Skip));
        assert_eq!(rules.place_of(b"src", Vec::new), None);
    }

    #[test]
    fn knows_when_files_are_missing() {
        let old = rules(&[("a", Place::Skip), ("b", Place::Last)]);
        for (new, is_covered) in [
            (rules(&[("A", Place::Skip)]), true),
            (rules(&[("a", Place::Skip), ("b", Place::Skip)]), true),
            (rules(&[("a", Place::Last)]), false),
            (rules(&[]), false),
            (rules(&[("a", Place::Skip), (r"C:\a", Place::Show)]), false),
            (rules(&[("a", Place::Skip), (r"C:\a", Place::Skip)]), true),
        ] {
            assert_eq!(old.cover(&new), is_covered, "{:?}", new.list);
        }
    }
}
