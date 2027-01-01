use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use rayon::Scope;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileFullDirectoryInfo,
    GetFileInformationByHandleEx, OPEN_EXISTING,
};

use crate::fold::{fold, fold_into};
use crate::index::{END, Id, Index, NO_PARENT};
use crate::kind::Kind;

const BUFFER_BYTES: usize = 64 * 1024;

/// Seconds between 1601, where Windows starts counting, and 1970.
const EPOCH_GAP: i64 = 11_644_473_600;

/// Set on links and mount points. OneDrive folders are reparse points without it.
const IS_LINK: u32 = 0x2000_0000;

/// Folders at the top of a drive that belong to Windows or to installed apps.
const SYSTEM_FOLDERS: [&[u8]; 3] = [b"windows", b"program files", b"program files (x86)"];

/// Where apps keep their files inside your own folder.
const APP_FOLDER: &[u8] = b"appdata";

/// What one folder contains. Its entries take the ids from `first` on, in order.
struct Batch {
    first: Id,
    parent: Id,
    names: Vec<u8>,
    entries: Vec<Entry>,
}

struct Entry {
    name_bytes: u32,
    modified: u32,
    size: u64,
    kind: Kind,
    background: bool,
}

struct Folder {
    id: Id,
    /// Ends in a backslash.
    path: Vec<u16>,
    is_root: bool,
    background: bool,
}

struct Scan<'a> {
    skip: &'a [Vec<u8>],
    next: AtomicU32,
    batches: Mutex<Vec<Batch>>,
}

/// Reads every folder below `roots`, except folders with a name in `skip`. A folder that can't be
/// opened is left out, because Windows closes some to everyone but itself.
pub fn scan(roots: &[PathBuf], skip: &[&str]) -> Index {
    let skip: Vec<Vec<u8>> = skip.iter().map(|name| fold(name)).collect();
    let scan = Scan {
        skip: &skip,
        next: AtomicU32::new(roots.len() as Id),
        batches: Mutex::new(vec![root_batch(roots)]),
    };
    rayon::scope(|scope| {
        for (id, root) in roots.iter().enumerate() {
            let mut path: Vec<u16> = root.as_os_str().encode_wide().collect();
            if path.last() != Some(&u16::from(b'\\')) {
                path.push(u16::from(b'\\'));
            }
            let folder = Folder {
                id: id as Id,
                path,
                is_root: true,
                background: false,
            };
            let scan = &scan;
            scope.spawn(move |scope| scan.read(folder, scope));
        }
    });
    let batches = scan
        .batches
        .into_inner()
        .unwrap_or_else(|lock| lock.into_inner());
    join(batches)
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
                background: false,
            }
        })
        .collect();
    Batch {
        first: 0,
        parent: NO_PARENT,
        names,
        entries,
    }
}

impl<'scope> Scan<'scope> {
    fn read<'env: 'scope>(&'env self, folder: Folder, scope: &Scope<'env>) {
        let mut names = Vec::new();
        let mut entries = Vec::new();
        let mut folders_inside = Vec::new();
        let mut folded = Vec::new();
        // What was read before an error is still true, so it stays in.
        let _ = for_each_entry(&folder.path, |found| {
            let name = OsString::from_wide(found.name);
            let name = name.as_encoded_bytes();
            folded.clear();
            fold_into(name, &mut folded);

            let is_folder = found.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
            if is_folder && self.skip.contains(&folded) {
                return;
            }
            let background = folder.background
                || found.attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
                || folded.starts_with(b".")
                || is_folder && folded == APP_FOLDER
                || folder.is_root && is_folder && SYSTEM_FOLDERS.contains(&folded.as_slice());
            if is_folder && !found.is_link {
                folders_inside.push((entries.len() as Id, found.name.to_vec(), background));
            }
            names.extend_from_slice(name);
            entries.push(Entry {
                name_bytes: name.len() as u32,
                modified: found.modified,
                size: found.size,
                kind: if is_folder {
                    Kind::Folder
                } else {
                    Kind::of_file(&folded)
                },
                background,
            });
        });
        if entries.is_empty() {
            return;
        }

        let first = self.next.fetch_add(entries.len() as Id, Ordering::Relaxed);
        for (place, name, background) in folders_inside {
            let mut path = Vec::with_capacity(folder.path.len() + name.len() + 1);
            path.extend_from_slice(&folder.path);
            path.extend_from_slice(&name);
            path.push(u16::from(b'\\'));
            let child = Folder {
                id: first + place,
                path,
                is_root: false,
                background,
            };
            scope.spawn(move |scope| self.read(child, scope));
        }
        let batch = Batch {
            first,
            parent: folder.id,
            names,
            entries,
        };
        self.batches
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .push(batch);
    }
}

fn join(mut batches: Vec<Batch>) -> Index {
    batches.sort_unstable_by_key(|batch| batch.first);
    let count: usize = batches.iter().map(|batch| batch.entries.len()).sum();
    let bytes: usize = batches.iter().map(|batch| batch.names.len()).sum::<usize>() + count;
    let mut index = Index {
        names: Vec::with_capacity(bytes),
        folded: Vec::with_capacity(bytes),
        starts: Vec::with_capacity(count + 1),
        parents: Vec::with_capacity(count),
        sizes: Vec::with_capacity(count),
        modified: Vec::with_capacity(count),
        kinds: Vec::with_capacity(count),
        background: Vec::with_capacity(count),
    };
    index.starts.push(0);
    for batch in batches {
        let mut rest = batch.names.as_slice();
        for entry in batch.entries {
            let (name, after) = rest.split_at(entry.name_bytes as usize);
            rest = after;
            index.names.extend_from_slice(name);
            index.names.push(END);
            fold_into(name, &mut index.folded);
            index.folded.push(END);
            index.starts.push(index.names.len() as u32);
            index.parents.push(batch.parent);
            index.sizes.push(entry.size);
            index.modified.push(entry.modified);
            index.kinds.push(entry.kind);
            index.background.push(entry.background);
        }
    }
    index
}

struct Found<'a> {
    name: &'a [u16],
    attributes: u32,
    modified: u32,
    size: u64,
    is_link: bool,
}

struct OpenFolder(HANDLE);

impl OpenFolder {
    fn open(path: &[u16]) -> io::Result<OpenFolder> {
        // The prefix lifts the limit of 260 characters on a path.
        let mut wide: Vec<u16> = r"\\?\".encode_utf16().collect();
        wide.extend_from_slice(path);
        wide.push(0);
        // SAFETY: `wide` ends in a null and lives past the call. The other pointers may be null.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(OpenFolder(handle))
    }
}

impl Drop for OpenFolder {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nothing uses it after this.
        unsafe { CloseHandle(self.0) };
    }
}

thread_local! {
    /// `u64` so that the entries Windows writes are aligned.
    static BUFFER: RefCell<Vec<u64>> = RefCell::new(vec![0; BUFFER_BYTES / 8]);
}

/// Reads a folder with one call for each 64 KB of entries, where `std::fs::read_dir` makes one
/// for each 4 KB or so.
fn for_each_entry(path: &[u16], mut visit: impl FnMut(Found)) -> io::Result<()> {
    let folder = OpenFolder::open(path)?;
    BUFFER.with_borrow_mut(|buffer| {
        loop {
            // SAFETY: the buffer is as long as the call is told, and aligned for the entries.
            let read = unsafe {
                GetFileInformationByHandleEx(
                    folder.0,
                    FileFullDirectoryInfo,
                    buffer.as_mut_ptr().cast(),
                    BUFFER_BYTES as u32,
                )
            };
            if read == 0 {
                let error = io::Error::last_os_error();
                return match error.raw_os_error() {
                    Some(code) if code as u32 == ERROR_NO_MORE_FILES => Ok(()),
                    _ => Err(error),
                };
            }
            visit_buffer(buffer, &mut visit);
        }
    })
}

fn visit_buffer(buffer: &[u64], visit: &mut impl FnMut(Found)) {
    let mut at = buffer.as_ptr().cast::<u8>();
    loop {
        // SAFETY: Windows filled the buffer with entries, each `NextEntryOffset` after the one
        // before, and each followed by its name.
        let (entry, name) = unsafe {
            let entry = at.cast::<FILE_FULL_DIR_INFO>();
            let letters = (*entry).FileNameLength as usize / 2;
            let name = std::slice::from_raw_parts((&raw const (*entry).FileName).cast(), letters);
            (&*entry, name)
        };
        let dot = u16::from(b'.');
        if name != [dot] && name != [dot, dot] {
            let is_reparse = entry.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            visit(Found {
                name,
                attributes: entry.FileAttributes,
                modified: unix_seconds(entry.LastWriteTime),
                size: entry.EndOfFile as u64,
                // For a reparse point this field has the tag.
                is_link: is_reparse && entry.EaSize & IS_LINK != 0,
            });
        }
        if entry.NextEntryOffset == 0 {
            return;
        }
        // SAFETY: a next entry exists, as the offset isn't zero.
        at = unsafe { at.add(entry.NextEntryOffset as usize) };
    }
}

fn unix_seconds(filetime: i64) -> u32 {
    (filetime / 10_000_000 - EPOCH_GAP).clamp(0, i64::from(u32::MAX)) as u32
}
