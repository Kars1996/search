//! Brings an index up to date with what changed on the drives since it was made.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use rayon::prelude::*;

use crate::folder::wide_path;
use crate::index::{Id, Index, NO_PARENT};
use crate::journal::Position;
use crate::kind::Kind;
use crate::scan::{Batch, Folder, Listing, Scan};

/// What changed, ready to go into the index it was made from.
#[derive(Default)]
pub struct Changes {
    added: Vec<Batch>,
    removed: Vec<Id>,
    /// The new size and date of a file.
    edited: Vec<(Id, u64, u32)>,
    positions: Vec<Option<Position>>,
}

impl Changes {
    /// Whether no file is different. The index still has to take it, to know where to go on.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.edited.is_empty()
    }
}

/// The journal doesn't go back far enough, so only a new scan knows what changed.
#[derive(Debug)]
pub struct LostTrack;

impl fmt::Display for LostTrack {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("the change journal no longer has every change")
    }
}

impl std::error::Error for LostTrack {}

/// The entries of one folder in the index, by name.
type Known<'a> = HashMap<&'a [u8], Id>;

impl Index {
    /// Looks up which folders changed and lists those again.
    pub fn changes(&self) -> Result<Changes, LostTrack> {
        let mut changes = Changes::default();
        // The root of each changed folder, in the place of its id.
        let mut changed: HashMap<Id, usize> = HashMap::new();
        for (root, facts) in self.roots.iter().enumerate() {
            let mut position = facts.position;
            if let Some(position) = &mut position {
                let folders = position
                    .advance(&self.path(root as Id))
                    .map_err(|_| LostTrack)?;
                let ids = folders
                    .iter()
                    .filter_map(|folder| facts.folders.get(folder));
                changed.extend(ids.map(|id| (*id, root)));
            }
            changes.positions.push(position);
        }
        if changed.is_empty() {
            return Ok(changes);
        }

        let known = self.entries_of(&changed);
        let scan = Scan::new(&self.skip, self.len() as Id);
        let found = Mutex::new((Vec::new(), Vec::new()));
        rayon::scope(|scope| {
            for (id, root) in &changed {
                let (scan, found) = (&scan, &found);
                let known = known.get(id).cloned().unwrap_or_default();
                scope.spawn(move |scope| {
                    let folder = Folder {
                        id: *id,
                        root: *root,
                        path: wide_path(&self.path(*id)),
                        is_root: self.parent(*id).is_none(),
                        background: self.background[*id as usize],
                    };
                    let mut listing = Listing::default();
                    let compared = self.compare(scan, &folder, known, &mut listing);
                    // A folder that is gone itself shows up as a change in the one around it.
                    if let Some((removed, edited)) = compared {
                        scan.add(folder, listing, scope);
                        let mut found = found.lock().unwrap_or_else(|lock| lock.into_inner());
                        found.0.extend(removed);
                        found.1.extend(edited);
                    }
                });
            }
        });
        changes.added = scan.into_batches();
        (changes.removed, changes.edited) =
            found.into_inner().unwrap_or_else(|lock| lock.into_inner());
        Ok(changes)
    }

    fn entries_of(&self, folders: &HashMap<Id, usize>) -> HashMap<Id, Known<'_>> {
        let mut is_wanted = vec![false; self.len()];
        for id in folders.keys() {
            is_wanted[*id as usize] = true;
        }
        let entries: Vec<(Id, Id)> = self
            .parents
            .par_iter()
            .enumerate()
            .filter(|(id, parent)| {
                **parent != NO_PARENT && is_wanted[**parent as usize] && !self.gone[*id]
            })
            .map(|(id, parent)| (*parent, id as Id))
            .collect();
        let mut known: HashMap<Id, Known> = HashMap::new();
        for (parent, id) in entries {
            known
                .entry(parent)
                .or_default()
                .insert(self.name_bytes(id), id);
        }
        known
    }

    /// Lists a folder, puts what is new into `listing`, and returns what was removed and edited.
    #[expect(clippy::type_complexity)]
    fn compare(
        &self,
        scan: &Scan,
        folder: &Folder,
        mut known: Known,
        listing: &mut Listing,
    ) -> Option<(Vec<Id>, Vec<(Id, u64, u32)>)> {
        let numbers = &self.roots[folder.root].folders;
        let mut edited = Vec::new();
        scan.list(folder, listing, |name, entry| {
            let Some(id) = known.get(name).copied() else {
                return true;
            };
            let is_folder = entry.kind == Kind::Folder;
            let is_same = is_folder == (self.kind(id) == Kind::Folder)
                && (!is_folder || numbers.get(&entry.file_id) == Some(&id));
            if !is_same {
                // Another one took its name. The old one stays in `known` and is removed.
                return true;
            }
            known.remove(name);
            if (entry.size, entry.modified) != (self.size(id), self.modified(id)) {
                edited.push((id, entry.size, entry.modified));
            }
            false
        })
        .ok()?;
        Some((known.into_values().collect(), edited))
    }

    /// Puts in what `changes` found. Nothing else may have changed the index in between.
    pub fn apply(&mut self, changes: Changes) {
        for (id, size, modified) in changes.edited {
            self.sizes[id as usize] = size;
            self.modified[id as usize] = modified;
        }
        let mut lost_folder = false;
        for id in changes.removed {
            self.gone[id as usize] = true;
            lost_folder |= self.kind(id) == Kind::Folder;
        }
        if lost_folder {
            // A parent has a lower id, so one pass reaches everything below a removed folder.
            for id in 0..self.len() {
                let parent = self.parents[id];
                if parent != NO_PARENT && self.gone[parent as usize] {
                    self.gone[id] = true;
                }
            }
            for root in &mut self.roots {
                root.folders.retain(|_, id| !self.gone[*id as usize]);
            }
        }
        self.append(changes.added);
        for (root, position) in self.roots.iter_mut().zip(changes.positions) {
            root.position = position;
        }
    }
}
