//! The journal that Windows keeps of every change on a drive. Reading it this way needs no admin
//! rights, and leaves out the names of files that this account can't see.

use std::collections::HashSet;
use std::io;
use std::mem::size_of;
use std::path::Path;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0,
    USN_JOURNAL_DATA_V0, USN_RECORD_V2,
};

use crate::folder::{OpenFolder, wide_path};

const BUFFER_BYTES: usize = 256 * 1024;

/// A place in the journal of one drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Windows gives a journal another number when it starts a new one.
    pub journal: u64,
    pub next: i64,
}

fn open_drive_of(path: &Path) -> io::Result<OpenFolder> {
    OpenFolder::open(&wide_path(path.ancestors().last().unwrap_or(path)))
}

fn call<I, O>(drive: HANDLE, code: u32, input: Option<&I>, output: &mut [O]) -> io::Result<usize> {
    let mut written = 0;
    // SAFETY: both lengths are those of the values behind the pointers, which live past the call.
    let worked = unsafe {
        DeviceIoControl(
            drive,
            code,
            input.map_or(std::ptr::null(), |input| (&raw const *input).cast()),
            input.map_or(0, |_| size_of::<I>() as u32),
            output.as_mut_ptr().cast(),
            size_of_val(output) as u32,
            &mut written,
            std::ptr::null_mut(),
        )
    };
    if worked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(written as usize)
}

fn facts(drive: &OpenFolder) -> io::Result<USN_JOURNAL_DATA_V0> {
    let mut facts = [USN_JOURNAL_DATA_V0::default()];
    call::<(), _>(drive.0, FSCTL_QUERY_USN_JOURNAL, None, &mut facts)?;
    Ok(facts[0])
}

impl Position {
    /// The end of the journal of the drive that `path` is on.
    pub fn now(path: &Path) -> Option<Position> {
        let facts = facts(&open_drive_of(path).ok()?).ok()?;
        Some(Position {
            journal: facts.UsnJournalID,
            next: facts.NextUsn,
        })
    }

    /// Moves to the end and returns the numbers of the folders in which something changed.
    ///
    /// Fails when the journal no longer goes back this far.
    pub fn advance(&mut self, path: &Path) -> io::Result<HashSet<u64>> {
        let drive = open_drive_of(path)?;
        let facts = facts(&drive)?;
        if facts.UsnJournalID != self.journal || self.next < facts.FirstUsn {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut folders = HashSet::new();
        // `u64` so that the records Windows writes are aligned.
        let mut buffer = vec![0u64; BUFFER_BYTES / 8];
        while self.next < facts.NextUsn {
            let input = READ_USN_JOURNAL_DATA_V0 {
                StartUsn: self.next,
                ReasonMask: u32::MAX,
                ReturnOnlyOnClose: 0,
                Timeout: 0,
                BytesToWaitFor: 0,
                UsnJournalID: self.journal,
            };
            let code = FSCTL_READ_UNPRIVILEGED_USN_JOURNAL;
            let written = call(drive.0, code, Some(&input), &mut buffer)?;
            let next = buffer[0] as i64;
            if next <= self.next {
                break;
            }
            self.next = next;
            add_folders(&buffer, written, &mut folders);
        }
        Ok(folders)
    }
}

/// Reads the records after the first number, which is the place where the next read starts.
fn add_folders(buffer: &[u64], written: usize, folders: &mut HashSet<u64>) {
    let mut at = size_of::<u64>();
    while at + size_of::<USN_RECORD_V2>() <= written {
        // SAFETY: Windows wrote whole records up to `written`, each `RecordLength` after the last
        // one and aligned to 8 bytes.
        let record = unsafe { &*buffer.as_ptr().byte_add(at).cast::<USN_RECORD_V2>() };
        folders.insert(record.ParentFileReferenceNumber);
        at += (record.RecordLength as usize).max(size_of::<u64>());
    }
}
