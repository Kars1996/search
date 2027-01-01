use std::cmp::Ordering;
use std::ops::Range;

use memchr::memmem::{self, Finder};
use rayon::prelude::*;

use crate::fold::fold;
use crate::{Id, Index, Kind};

/// Enough names to keep one thread busy for a while, few enough to share the work evenly.
const NAMES_PER_TASK: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Best,
    Newest,
    Name,
    Largest,
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    /// Words in any order. Each one is part of the path, and at least one is part of the name.
    pub text: String,
    /// Any file when there is none. Folders are only found when this asks for them.
    pub kind: Option<Kind>,
    /// Only files somewhere below this folder.
    pub folder: Option<Id>,
    /// Only files that changed at this time or later, in seconds since 1970.
    pub since: Option<u32>,
    /// Only files of at least this many bytes.
    pub at_least: u64,
    pub sort: Sort,
}

fn words(text: &str) -> Vec<Vec<u8>> {
    text.split(|letter: char| letter.is_whitespace() || letter == '\\' || letter == '/')
        .filter(|word| !word.is_empty())
        .map(fold)
        .collect()
}

/// The parts of a name to mark for a search, as byte ranges in order.
pub fn highlights(name: &str, text: &str) -> Vec<Range<usize>> {
    let folded = fold(name);
    let mut found: Vec<Range<usize>> = words(text)
        .iter()
        .filter_map(|word| memmem::find(&folded, word).map(|at| at..at + word.len()))
        .collect();
    found.sort_by_key(|range| range.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in found {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

/// Sorts numbers that sit next to the ids, which is faster than looking each one up to compare.
fn by_key(ids: &[Id], key: impl Fn(Id) -> u64 + Sync) -> Vec<Id> {
    let mut keyed: Vec<(u64, Id)> = ids.par_iter().map(|id| (key(*id), *id)).collect();
    keyed.par_sort_unstable();
    keyed.into_par_iter().map(|(_, id)| id).collect()
}

impl Index {
    /// Every file that matches, in order.
    pub fn search(&self, query: &Query) -> Vec<Id> {
        let words = words(&query.text);
        let finders: Vec<Finder> = words.iter().map(Finder::new).collect();
        let tasks = self.len().div_ceil(NAMES_PER_TASK);
        let found: Vec<Id> = (0..tasks)
            .into_par_iter()
            .flat_map_iter(|task| {
                let first = task * NAMES_PER_TASK;
                let ids = first..(first + NAMES_PER_TASK).min(self.len());
                let mut ids = self.with_a_word_in_the_name(ids, &finders);
                ids.retain(|id| self.fits(*id, query, &finders));
                ids
            })
            .collect();
        self.sorted(found, query.sort, words.first())
    }

    fn with_a_word_in_the_name(&self, ids: Range<usize>, finders: &[Finder]) -> Vec<Id> {
        let mut found = Vec::new();
        for finder in finders {
            let end = self.starts[ids.end] as usize;
            let mut at = self.starts[ids.start] as usize;
            let mut next = ids.start;
            while let Some(offset) = finder.find(&self.folded[at..end]) {
                let hit = (at + offset) as u32;
                let id = next + self.starts[next..=ids.end].partition_point(|s| *s <= hit) - 1;
                found.push(id as Id);
                next = id + 1;
                at = self.starts[next] as usize;
            }
        }
        match finders.len() {
            0 => found.extend(ids.start as Id..ids.end as Id),
            1 => {}
            _ => {
                found.sort_unstable();
                found.dedup();
            }
        }
        found
    }

    fn fits(&self, id: Id, query: &Query, finders: &[Finder]) -> bool {
        let kind = self.kind(id);
        let is_wanted = match query.kind {
            None => kind != Kind::Folder,
            // A drive or start folder has a whole path as its name.
            Some(Kind::Folder) => kind == Kind::Folder && self.parent(id).is_some(),
            Some(wanted) => kind == wanted,
        };
        is_wanted
            && !self.is_gone(id)
            && query.since.is_none_or(|since| self.modified(id) >= since)
            && self.size(id) >= query.at_least
            && query
                .folder
                .is_none_or(|folder| self.ancestors(id).any(|above| above == folder))
            && (finders.len() < 2
                || finders.iter().all(|finder| {
                    std::iter::once(id)
                        .chain(self.ancestors(id))
                        .any(|part| finder.find(self.folded_name(part)).is_some())
                }))
    }

    fn sorted(&self, mut found: Vec<Id>, sort: Sort, first_word: Option<&Vec<u8>>) -> Vec<Id> {
        let newest = |id: Id| u64::from(!self.modified(id));
        match sort {
            Sort::Best => by_key(&found, |id| {
                u64::from(self.distance(id, first_word)) << 32 | newest(id)
            }),
            Sort::Newest => by_key(&found, newest),
            Sort::Largest => by_key(&found, |id| !self.size(id)),
            Sort::Name => {
                found.par_sort_unstable_by(|a, b| self.by_name(*a, *b));
                found
            }
        }
    }

    fn by_name(&self, a: Id, b: Id) -> Ordering {
        self.folded_name(a).cmp(self.folded_name(b)).then(a.cmp(&b))
    }

    /// How far a file is from what was typed. Lower is better.
    fn distance(&self, id: Id, first_word: Option<&Vec<u8>>) -> u8 {
        let background = if self.background[id as usize] { 4 } else { 0 };
        let Some(word) = first_word else {
            return background;
        };
        let name = self.folded_name(id);
        let place = match memmem::find(name, word) {
            Some(0) => match name.get(word.len()) {
                None | Some(b'.') => 0,
                _ => 1,
            },
            Some(at) if !name[at - 1].is_ascii_alphanumeric() => 2,
            _ => 3,
        };
        background + place
    }
}
