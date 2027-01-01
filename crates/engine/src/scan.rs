use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use rayon::Scope;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
};

use crate::fold::{fold, fold_into};
use crate::folder::{OpenFolder, for_each_entry, wide_path};
use crate::index::{Id, Index, NO_PARENT, Root};
use crate::journal::Position;
use crate::kind::Kind;
use crate::rules::{Place, Rule, Rules};

/// What one folder contains. Its entries take the ids from `first` on, in order.
pub struct Batch {
    pub first: Id,
    pub parent: Id,
    pub root: usize,
    pub names: Vec<u8>,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    pub name_bytes: u32,
    pub modified: u32,
    pub size: u64,
    pub kind: Kind,
    /// Whether Windows hides it, or its name starts with a dot.
    pub hidden: bool,
    /// Whether it comes after every other result.
    pub background: bool,
    pub file_id: u64,
}

pub struct Folder {
    pub id: Id,
    pub root: usize,
    /// Ends in a backslash.
    pub path: Vec<u16>,
    pub background: bool,
}

/// What is new in a folder, before it has ids.
#[derive(Default)]
pub struct Listing {
    names: Vec<u8>,
    entries: Vec<Entry>,
    /// The place in `entries` and the name of each folder to read next.
    folders: Vec<(Id, Vec<u16>)>,
}

/// Collects what folders contain, from several threads at once.
pub struct Scan<'a> {
    rules: &'a Rules,
    next: AtomicU32,
    batches: Mutex<Vec<Batch>>,
}

/// Reads every folder below `roots`, except what `rules` skips. A folder that can't be
/// opened is left out, because Windows closes some to everyone but itself.
pub fn scan(roots: &[PathBuf], rules: &[Rule]) -> Index {
    let rules = Rules::new(rules);
    let scan = Scan::new(&rules, roots.len() as Id);
    let mut index = Index::new(
        // What changes during the scan comes after this place in the journal.
        roots
            .iter()
            .map(|root| Root::new(Position::now(root)))
            .collect(),
        Rules::new(rules.list()),
    );
    index.append(vec![root_batch(roots)]);
    rayon::scope(|scope| {
        for (id, root) in roots.iter().enumerate() {
            let path = wide_path(root);
            if let Ok(file_id) = OpenFolder::open(&path).and_then(|folder| folder.file_id()) {
                index.roots[id].folders.insert(file_id, id as Id);
            }
            let folder = Folder {
                id: id as Id,
                root: id,
                path,
                background: false,
            };
            let scan = &scan;
            scope.spawn(move |scope| scan.read(folder, scope));
        }
    });
    index.append(scan.into_batches());
    index
}

fn folded_path(path: &[u16]) -> Vec<u8> {
    fold(String::from_utf16_lossy(path).trim_end_matches('\\'))
}

fn root_batch(roots: &[PathBuf]) -> Batch {
    let mut names = Vec::new();
    let entries = roots
        .iter()
        .map(|root| {
            let bytes = root.as_os_str().as_encoded_bytes();
            let bytes = bytes.strip_suffix(b"\\").unwrap_or(bytes);
            names.extend_from_slice(bytes);
            Entry {
                name_bytes: bytes.len() as u32,
                modified: 0,
                size: 0,
                kind: Kind::Folder,
                hidden: false,
                background: false,
                file_id: 0,
            }
        })
        .collect();
    Batch {
        first: 0,
        parent: NO_PARENT,
        root: 0,
        names,
        entries,
    }
}

impl<'scope> Scan<'scope> {
    /// New entries take the ids from `next` on.
    pub fn new(rules: &'scope Rules, next: Id) -> Scan<'scope> {
        Scan {
            rules,
            next: AtomicU32::new(next),
            batches: Mutex::default(),
        }
    }

    pub fn into_batches(self) -> Vec<Batch> {
        self.batches
            .into_inner()
            .unwrap_or_else(|lock| lock.into_inner())
    }

    fn read<'env: 'scope>(&'env self, folder: Folder, scope: &Scope<'env>) {
        let mut listing = Listing::default();
        // What was read before an error is still true, so it stays in.
        let _ = self.list(&folder, &mut listing, |_, _| true);
        self.add(folder, listing, scope);
    }

    /// Lists a folder and keeps the entries that `is_new` says yes to.
    pub fn list(
        &self,
        folder: &Folder,
        listing: &mut Listing,
        mut is_new: impl FnMut(&[u8], &Entry) -> bool,
    ) -> io::Result<()> {
        let mut folded = Vec::new();
        for_each_entry(&folder.path, |found| {
            let name = OsString::from_wide(found.name);
            let name = name.as_encoded_bytes();
            folded.clear();
            fold_into(name, &mut folded);

            let is_folder = found.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
            let place = if is_folder {
                self.rules.place_of(&folded, || folded_path(&folder.path))
            } else {
                None
            };
            let hidden = found.attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
                || folded.starts_with(b".");
            let background = match place {
                Some(Place::Skip) => return,
                Some(place) => place == Place::Last,
                None => folder.background || hidden,
            };
            let entry = Entry {
                name_bytes: name.len() as u32,
                modified: found.modified,
                size: found.size,
                kind: if is_folder {
                    Kind::Folder
                } else {
                    Kind::of_file(&folded)
                },
                hidden,
                background,
                file_id: found.file_id,
            };
            if !is_new(name, &entry) {
                return;
            }
            if is_folder && !found.is_link {
                let place = listing.entries.len() as Id;
                listing.folders.push((place, found.name.to_vec()));
            }
            listing.names.extend_from_slice(name);
            listing.entries.push(entry);
        })
    }

    /// Gives a listing its ids and reads the folders in it.
    pub fn add<'env: 'scope>(&'env self, folder: Folder, listing: Listing, scope: &Scope<'env>) {
        let Listing {
            names,
            entries,
            folders,
        } = listing;
        if entries.is_empty() {
            return;
        }
        let first = self.next.fetch_add(entries.len() as Id, Ordering::Relaxed);
        for (place, name) in folders {
            let mut path = Vec::with_capacity(folder.path.len() + name.len() + 1);
            path.extend_from_slice(&folder.path);
            path.extend_from_slice(&name);
            path.push(u16::from(b'\\'));
            let child = Folder {
                id: first + place,
                root: folder.root,
                path,
                background: entries[place as usize].background,
            };
            scope.spawn(move |scope| self.read(child, scope));
        }
        let batch = Batch {
            first,
            parent: folder.id,
            root: folder.root,
            names,
            entries,
        };
        self.batches
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .push(batch);
    }
}
