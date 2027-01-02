use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::Kind;
use crate::fold::{fold, fold_into};
use crate::folder::wide_path;
use crate::journal::Position;
use crate::rules::{Place, Rule, Rules};
use crate::scan::Batch;

/// The place of a file or folder in the index.
pub type Id = u32;

/// Marks a drive or start folder, which has no parent in the index.
pub(crate) const NO_PARENT: Id = Id::MAX;

/// Ends each name in the text. No file name can contain it.
pub(crate) const END: u8 = 0;

/// Every name in one long text, with the facts about each in columns next to it. A search reads
/// `folded` from start to end, so the names must stay together in memory.
///
/// A file keeps its id for as long as the index lives. New files come at the end, and removed ones
/// keep their place. So a parent always has a lower id than what is inside it.
#[derive(Default)]
pub struct Index {
    pub(crate) names: Vec<u8>,
    pub(crate) folded: Vec<u8>,
    /// Where each name starts. It has one extra item at the end.
    pub(crate) starts: Vec<u32>,
    pub(crate) parents: Vec<Id>,
    pub(crate) sizes: Vec<u64>,
    pub(crate) modified: Vec<u32>,
    pub(crate) kinds: Vec<Kind>,
    /// True for what Windows and apps keep for themselves. Your own files come before these.
    pub(crate) hidden: Vec<bool>,
    pub(crate) background: Vec<bool>,
    /// True for what was removed from the drive.
    pub(crate) gone: Vec<bool>,
    /// The drives or folders that were read. They have the first ids, in the same order.
    pub(crate) roots: Vec<Root>,
    /// The rules that the drives were read with.
    pub(crate) rules: Rules,
}

pub(crate) struct Root {
    pub(crate) folders: Folders,
    /// The index has every change before this place. Some drives keep no journal.
    pub(crate) position: Option<Position>,
}

impl Root {
    pub(crate) fn new(position: Option<Position>) -> Root {
        Root {
            folders: Folders::default(),
            position,
        }
    }
}

/// The folders of a drive by the number that the file system gave them.
#[derive(Default)]
pub(crate) struct Folders {
    first: HashMap<u64, Id>,
    /// More folders with a number that is in `first`. Windows shows a packaged app its own copy of
    /// AppData, and gives that the number of another folder.
    more: Vec<(u64, Id)>,
}

impl Folders {
    pub(crate) fn insert(&mut self, number: u64, id: Id) {
        if *self.first.entry(number).or_insert(id) != id {
            self.more.push((number, id));
        }
    }

    pub(crate) fn with_number(&self, number: u64) -> impl Iterator<Item = Id> {
        let more = self.more.iter().filter(move |(other, _)| *other == number);
        let first = self.first.get(&number).into_iter();
        first.chain(more.map(|(_, id)| id)).copied()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, Id)> {
        let first = self.first.iter().map(|(number, id)| (*number, *id));
        first.chain(self.more.iter().copied())
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.first.retain(|_, id| keep(*id));
        self.more.retain(|(_, id)| keep(*id));
    }
}

impl FromIterator<(u64, Id)> for Folders {
    fn from_iter<T: IntoIterator<Item = (u64, Id)>>(pairs: T) -> Folders {
        let mut folders = Folders::default();
        for (number, id) in pairs {
            folders.insert(number, id);
        }
        folders
    }
}

impl Index {
    pub(crate) fn new(roots: Vec<Root>, rules: Rules) -> Index {
        Index {
            starts: vec![0],
            roots,
            rules,
            ..Index::default()
        }
    }

    /// Whether this index is of these folders and has these rules.
    pub fn is_of(&self, roots: &[PathBuf], rules: &[Rule]) -> bool {
        self.has_roots(roots) && self.rules.list() == rules
    }

    pub fn has_roots(&self, roots: &[PathBuf]) -> bool {
        self.roots.len() == roots.len()
            && (0..)
                .zip(roots)
                .all(|(id, root)| wide_path(&self.path(id)) == wide_path(root))
    }

    /// Goes over to other rules. When those show a folder that was skipped, only a new scan can
    /// find what is in it, so this changes nothing and returns false.
    pub fn set_rules(&mut self, rules: &[Rule]) -> bool {
        let rules = Rules::new(rules);
        if !self.rules.cover(&rules) {
            return false;
        }
        // A parent has a lower id, so it is done before what is inside it.
        for id in self.roots.len()..self.len() {
            let parent = self.parents[id];
            if self.gone[parent as usize] {
                self.gone[id] = true;
                continue;
            }
            let place = if self.kinds[id] == Kind::Folder {
                rules.place_of(&self.folded[self.range(id as Id)], || {
                    let around = self.path(parent).display().to_string();
                    fold(around.trim_end_matches('\\'))
                })
            } else {
                None
            };
            self.gone[id] |= place == Some(Place::Skip);
            self.background[id] = match place {
                Some(place) => place == Place::Last,
                None => self.background[parent as usize] || self.hidden[id],
            };
        }
        self.forget_gone_folders();
        self.rules = rules;
        true
    }

    pub(crate) fn forget_gone_folders(&mut self) {
        for root in &mut self.roots {
            root.folders.retain(|id| !self.gone[id as usize]);
        }
    }

    /// Whether every drive keeps a journal. Without one, only a new scan finds what changed.
    pub fn has_journals(&self) -> bool {
        self.roots.iter().all(|root| root.position.is_some())
    }

    /// How many bytes the journals had when this index last took in changes.
    pub fn journal_read(&self) -> u64 {
        let positions = self.roots.iter().filter_map(|root| root.position);
        positions.map(|position| position.next as u64).sum()
    }

    /// Adds what a scan found. The first batch has to start where the index ends.
    pub(crate) fn append(&mut self, mut batches: Vec<Batch>) {
        batches.sort_unstable_by_key(|batch| batch.first);
        let count: usize = batches.iter().map(|batch| batch.entries.len()).sum();
        let bytes: usize = batches.iter().map(|batch| batch.names.len()).sum::<usize>() + count;
        self.make_room(count, bytes);
        for batch in batches {
            let parent_gone = batch.parent != NO_PARENT && self.gone[batch.parent as usize];
            let mut rest = batch.names.as_slice();
            for entry in batch.entries {
                let (name, after) = rest.split_at(entry.name_bytes as usize);
                rest = after;
                let id = self.len() as Id;
                if entry.kind == Kind::Folder && batch.parent != NO_PARENT && !parent_gone {
                    self.roots[batch.root].folders.insert(entry.file_id, id);
                }
                self.names.extend_from_slice(name);
                self.names.push(END);
                fold_into(name, &mut self.folded);
                self.folded.push(END);
                self.starts.push(self.names.len() as u32);
                self.parents.push(batch.parent);
                self.sizes.push(entry.size);
                self.modified.push(entry.modified);
                self.kinds.push(entry.kind);
                self.hidden.push(entry.hidden);
                self.background.push(entry.background);
                self.gone.push(parent_gone);
            }
        }
    }

    /// A full `Vec` doubles when it grows, which would take hundreds of megabytes here. This adds a
    /// sixteenth.
    fn make_room(&mut self, count: usize, bytes: usize) {
        fn grow<T>(column: &mut Vec<T>, more: usize) {
            if column.capacity() - column.len() < more {
                column.reserve_exact(more + column.len() / 16);
            }
        }
        grow(&mut self.names, bytes);
        grow(&mut self.folded, bytes);
        grow(&mut self.starts, count);
        grow(&mut self.parents, count);
        grow(&mut self.sizes, count);
        grow(&mut self.modified, count);
        grow(&mut self.kinds, count);
        grow(&mut self.hidden, count);
        grow(&mut self.background, count);
        grow(&mut self.gone, count);
    }

    pub fn len(&self) -> usize {
        self.parents.len()
    }

    /// Whether a file was removed after it was found.
    pub fn is_gone(&self, id: Id) -> bool {
        self.gone[id as usize]
    }

    /// Whether a quarter of the places belong to removed files. Saving the index and loading it
    /// again leaves those out.
    pub fn is_worn(&self) -> bool {
        let gone = self.gone.iter().filter(|is_gone| **is_gone).count();
        gone * 4 > self.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }

    fn range(&self, id: Id) -> std::ops::Range<usize> {
        let id = id as usize;
        self.starts[id] as usize..self.starts[id + 1] as usize - 1
    }

    pub(crate) fn folded_name(&self, id: Id) -> &[u8] {
        &self.folded[self.range(id)]
    }

    pub(crate) fn name_bytes(&self, id: Id) -> &[u8] {
        &self.names[self.range(id)]
    }

    fn os_name(&self, id: Id) -> OsString {
        // SAFETY: `names` only holds the encoded bytes of whole `OsString`s, each between two
        // starts, and it never leaves this process.
        unsafe { OsString::from_encoded_bytes_unchecked(self.name_bytes(id).to_vec()) }
    }

    pub fn name(&self, id: Id) -> String {
        String::from_utf8_lossy(self.name_bytes(id)).into_owned()
    }

    pub fn size(&self, id: Id) -> u64 {
        self.sizes[id as usize]
    }

    /// Seconds since 1970.
    pub fn modified(&self, id: Id) -> u32 {
        self.modified[id as usize]
    }

    pub fn kind(&self, id: Id) -> Kind {
        self.kinds[id as usize]
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        Some(self.parents[id as usize]).filter(|parent| *parent != NO_PARENT)
    }

    /// The folder of a file, then the folder of that one, up to the drive.
    pub(crate) fn ancestors(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        std::iter::successors(self.parent(id), |parent| self.parent(*parent))
    }

    /// The folder with this path, if it is in the index.
    pub fn folder(&self, path: &Path) -> Option<Id> {
        let is_same = |id: Id| self.path(id).as_os_str().eq_ignore_ascii_case(path);
        let name = fold(&path.file_name().unwrap_or_default().to_string_lossy());
        (0..self.len() as Id).into_par_iter().find_any(|id| {
            self.kind(*id) == Kind::Folder
                && !self.gone[*id as usize]
                && (self.folded_name(*id) == name || self.parent(*id).is_none())
                && is_same(*id)
        })
    }

    pub fn path(&self, id: Id) -> PathBuf {
        let mut parts: Vec<Id> = self.ancestors(id).collect();
        parts.reverse();
        parts.push(id);
        let mut path = OsString::new();
        for (depth, part) in parts.into_iter().enumerate() {
            if depth > 0 {
                path.push("\\");
            }
            path.push(self.os_name(part));
        }
        PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_folders_can_have_one_number() {
        let mut folders = Folders::from_iter([(7, 1), (7, 2), (8, 3)]);
        let with_number = |folders: &Folders| folders.with_number(7).collect::<Vec<_>>();
        assert_eq!(with_number(&folders), [1, 2]);
        assert_eq!(folders.iter().count(), 3);
        folders.retain(|id| id != 1);
        assert_eq!(with_number(&folders), [2]);
        folders.insert(7, 4);
        assert_eq!(folders.iter().count(), 3);
    }
}
