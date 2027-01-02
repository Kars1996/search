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

/// The entries of one folder in the index, by name.
type Known<'a> = HashMap<&'a [u8], Id>;

impl Index {
    /// What changed according to the journals. A root whose journal doesn't go back far enough has
    /// none after this, until `changes_without_journal`.
    pub fn changes(&self) -> Changes {
        let mut changed = HashMap::new();
        let mut positions = Vec::new();
        for (place, root) in self.roots.iter().enumerate() {
            let advanced = root.position.and_then(|mut position| {
                let folders = position.advance(&self.path(place as Id)).ok()?;
                Some((position, folders))
            });
            positions.push(advanced.map(|(position, folders)| {
                let ids = folders
                    .iter()
                    .flat_map(|number| root.folders.with_number(*number));
                changed.extend(ids.map(|id| (id, place)));
                position
            }));
        }
        self.changes_in(changed, positions)
    }

    /// Looks in every folder of the roots without a journal, and follows their journal from here
    /// on if they have one now.
    pub fn changes_without_journal(&self) -> Changes {
        let mut changed = HashMap::new();
        let mut positions = Vec::new();
        for (place, root) in self.roots.iter().enumerate() {
            positions.push(root.position.or_else(|| {
                changed.extend(root.folders.iter().map(|(_, id)| (id, place)));
                // What changes while this looks comes after this place in the journal.
                Position::now(&self.path(place as Id))
            }));
        }
        self.changes_in(changed, positions)
    }

    /// Takes each changed folder with the number of its root.
    fn changes_in(&self, changed: HashMap<Id, usize>, positions: Vec<Option<Position>>) -> Changes {
        let mut changes = Changes {
            positions,
            ..Changes::default()
        };
        if changed.is_empty() {
            return changes;
        }

        let mut known = self.entries_of(&changed);
        let scan = Scan::new(&self.rules, self.len() as Id);
        let found = Mutex::new(&mut changes);
        rayon::scope(|scope| {
            for (id, root) in &changed {
                let (scan, found) = (&scan, &found);
                let known = known.remove(id).unwrap_or_default();
                scope.spawn(move |scope| {
                    let path = self.path(*id);
                    // The index has nothing inside a link, and what is there has its own place.
                    if known.is_empty() && path.is_symlink() {
                        return;
                    }
                    let folder = Folder {
                        id: *id,
                        root: *root,
                        path: wide_path(&path),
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
        changes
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
                && entry.hidden == self.hidden[id as usize]
                && (!is_folder || folders.with_number(entry.file_id).any(|other| other == id));
            if !is_same {
                // Another one took its name, or it became hidden, which also changes the rank of what
                // is inside. The old one stays in `known` and is removed.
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::symlink_dir;
    use std::path::Path;

    use super::*;
    use crate::{Query, scan};

    fn write(folder: &Path, name: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    fn names(index: &Index) -> Vec<String> {
        let found = index.search(&Query::default());
        let mut names: Vec<String> = found.into_iter().map(|id| index.name(id)).collect();
        names.sort();
        names
    }

    #[test]
    fn a_lost_journal_does_not_stop_the_other_drive() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(one.path(), "a.txt");
        write(one.path(), r"deep\b.txt");
        // Not every account may make links.
        let has_link = symlink_dir(one.path(), one.path().join(r"deep\link")).is_ok();
        let mut index = scan(&[one.path().into(), two.path().into()], &[]);
        let lost = index.roots[0].position.as_mut().unwrap();
        lost.journal = lost.journal.wrapping_add(1);

        write(one.path(), r"deep\new\c.txt");
        fs::remove_file(one.path().join("a.txt")).unwrap();
        write(two.path(), "d.txt");
        index.apply(index.changes());
        assert_eq!(names(&index), ["a.txt", "b.txt", "d.txt"]);
        assert!(!index.has_journals());

        index.apply(index.changes_without_journal());
        assert_eq!(names(&index), ["b.txt", "c.txt", "d.txt"], "{has_link}");
        assert!(index.has_journals());
        write(one.path(), r"deep\new\e.txt");
        index.apply(index.changes());
        assert_eq!(names(&index), ["b.txt", "c.txt", "d.txt", "e.txt"]);
    }
}
