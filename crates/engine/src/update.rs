use std::collections::HashMap;
use std::sync::Mutex;

use rayon::prelude::*;

use crate::folder::wide_path;
use crate::index::{Id, Index, NO_PARENT};
use crate::journal::Position;
use crate::kind::Kind;
use crate::scan::{Batch, Folder, Listing, Scan};

#[derive(Default)]
pub struct Changes {
    added: Vec<Batch>,
    removed: Vec<Id>,
    edited: Vec<Edit>,
    positions: Vec<Option<Position>>,
}

struct Edit {
    id: Id,
    size: u64,
    modified: u32,
}

impl Changes {
    /// The index still has to take empty changes, to know where to go on.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.edited.is_empty()
    }
}

/// The journal doesn't go back far enough, so only a new scan knows what changed.
#[derive(Debug)]
pub struct LostTrack;

/// The entries of one folder in the index, by name.
type Known<'a> = HashMap<&'a [u8], Id>;

impl Index {
    pub fn changes(&self) -> Result<Changes, LostTrack> {
        let mut changes = Changes::default();
        // Each changed folder, with the number of its root.
        let mut changed: HashMap<Id, usize> = HashMap::new();
        for (place, root) in self.roots.iter().enumerate() {
            let mut position = root.position;
            if let Some(position) = &mut position {
                let folders = position
                    .advance(&self.path(place as Id))
                    .map_err(|_| LostTrack)?;
                let ids = folders
                    .iter()
                    .flat_map(|number| root.folders.with_number(*number));
                changed.extend(ids.map(|id| (id, place)));
            }
            changes.positions.push(position);
        }
        if changed.is_empty() {
            return Ok(changes);
        }

        let mut known = self.entries_of(&changed);
        let scan = Scan::new(&self.rules, self.len() as Id);
        let found = Mutex::new(&mut changes);
        rayon::scope(|scope| {
            for (id, root) in &changed {
                let (scan, found) = (&scan, &found);
                let known = known.remove(id).unwrap_or_default();
                scope.spawn(move |scope| {
                    let folder = Folder {
                        id: *id,
                        root: *root,
                        path: wide_path(&self.path(*id)),
                        background: self.background[*id as usize],
                    };
                    let mut listing = Listing::default();
                    let compared = self.compare(scan, &folder, known, &mut listing);
                    // A folder that is gone itself shows up as a change in the one around it.
                    if let Some((removed, edited)) = compared {
                        scan.add(folder, listing, scope);
                        let mut found = found.lock().unwrap_or_else(|lock| lock.into_inner());
                        found.removed.extend(removed);
                        found.edited.extend(edited);
                    }
                });
            }
        });
        changes.added = scan.into_batches();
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

    /// Puts what is new into `listing`, and returns what was removed and edited.
    fn compare(
        &self,
        scan: &Scan,
        folder: &Folder,
        mut known: Known,
        listing: &mut Listing,
    ) -> Option<(Vec<Id>, Vec<Edit>)> {
        let folders = &self.roots[folder.root].folders;
        let mut edited = Vec::new();
        scan.list(folder, listing, |name, entry| {
            let Some(id) = known.get(name).copied() else {
                return true;
            };
            let is_folder = entry.kind == Kind::Folder;
            let is_same = is_folder == (self.kind(id) == Kind::Folder)
                && (!is_folder || folders.with_number(entry.file_id).any(|other| other == id));
            if !is_same {
                // Another one took its name. The old one stays in `known` and is removed.
                return true;
            }
            known.remove(name);
            if (entry.size, entry.modified) != (self.size(id), self.modified(id)) {
                edited.push(Edit {
                    id,
                    size: entry.size,
                    modified: entry.modified,
                });
            }
            false
        })
        .ok()?;
        Some((known.into_values().collect(), edited))
    }

    /// Nothing else may have changed the index since `changes` was made.
    pub fn apply(&mut self, changes: Changes) {
        for edit in changes.edited {
            self.sizes[edit.id as usize] = edit.size;
            self.modified[edit.id as usize] = edit.modified;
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
            self.forget_gone_folders();
        }
        self.append(changes.added);
        for (root, position) in self.roots.iter_mut().zip(changes.positions) {
            root.position = position;
        }
    }
}
