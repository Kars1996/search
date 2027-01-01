use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::Kind;
use crate::fold::fold;

/// The place of a file or folder in the index.
pub type Id = u32;

/// Marks a drive or start folder, which has no parent in the index.
pub(crate) const NO_PARENT: Id = Id::MAX;

/// Ends each name in the text. No file name can contain it.
pub(crate) const END: u8 = 0;

/// Every name in one long text, with the facts about each in columns next to it. A search reads
/// `folded` from start to end, so the names must stay together in memory.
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
    pub(crate) background: Vec<bool>,
}

impl Index {
    pub fn len(&self) -> usize {
        self.parents.len()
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

    fn os_name(&self, id: Id) -> OsString {
        // SAFETY: `names` only holds the encoded bytes of whole `OsString`s, each between two
        // starts, and it never leaves this process.
        unsafe { OsString::from_encoded_bytes_unchecked(self.names[self.range(id)].to_vec()) }
    }

    pub fn name(&self, id: Id) -> String {
        String::from_utf8_lossy(&self.names[self.range(id)]).into_owned()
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
