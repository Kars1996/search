use std::cell::RefCell;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdBothDirectoryInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx, OPEN_EXISTING,
};

use crate::fold::fold;

const BUFFER_BYTES: usize = 64 * 1024;

/// Seconds between 1601, where Windows starts counting, and 1970.
const EPOCH_GAP: i64 = 11_644_473_600;

/// Set on links and mount points. OneDrive folders are reparse points without it.
const IS_LINK: u32 = 0x2000_0000;

/// Ends in a backslash, as the calls here want it.
pub fn wide_path(path: &Path) -> Vec<u16> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.last() != Some(&u16::from(b'\\')) {
        wide.push(u16::from(b'\\'));
    }
    wide
}

/// The form in which folders are compared, without a backslash at the end.
pub fn folded_path(path: &[u16]) -> Vec<u8> {
    fold(String::from_utf16_lossy(path).trim_end_matches('\\'))
}

pub struct Found<'a> {
    pub name: &'a [u16],
    pub attributes: u32,
    pub modified: u32,
    pub size: u64,
    pub is_link: bool,
    /// Stays the same when the file gets another name.
    pub file_id: u64,
}

pub struct OpenFolder(pub HANDLE);

impl OpenFolder {
    /// Takes a path that ends in a backslash.
    pub fn open(path: &[u16]) -> io::Result<OpenFolder> {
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

    pub fn file_id(&self) -> io::Result<u64> {
        let mut facts = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open, and `facts` lives past the call.
        if unsafe { GetFileInformationByHandle(self.0, &mut facts) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(u64::from(facts.nFileIndexHigh) << 32 | u64::from(facts.nFileIndexLow))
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

/// Asks Windows for 64 KB of entries at a time, which takes fewer calls than `std::fs::read_dir`.
pub fn for_each_entry(path: &[u16], mut visit: impl FnMut(Found)) -> io::Result<()> {
    let folder = OpenFolder::open(path)?;
    BUFFER.with_borrow_mut(|buffer| {
        loop {
            // SAFETY: the buffer is as long as the call is told, and aligned for the entries.
            let read = unsafe {
                GetFileInformationByHandleEx(
                    folder.0,
                    FileIdBothDirectoryInfo,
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
            let entry = at.cast::<FILE_ID_BOTH_DIR_INFO>();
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
                file_id: entry.FileId as u64,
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
