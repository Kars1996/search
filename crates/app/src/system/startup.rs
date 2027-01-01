//! Whether Windows starts Marker when you sign in. The registry of your account keeps it.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

/// Starts Marker without opening it.
pub const IN_BACKGROUND: &str = "--background";

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Marker");

pub fn starts_with_windows() -> bool {
    // SAFETY: the names end in a null. Without a buffer the call only tells whether it is there.
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    };
    found == ERROR_SUCCESS
}

pub fn start_with_windows(starts: bool) -> Result<()> {
    if !starts {
        // SAFETY: the names end in a null.
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) };
        return match result {
            ERROR_FILE_NOT_FOUND => Ok(()),
            result => result.ok(),
        };
    }
    let program = std::env::current_exe()?;
    let command = HSTRING::from(format!("\"{}\" {IN_BACKGROUND}", program.display()));
    // The length is in bytes and counts the null at the end.
    let bytes = (command.len() + 1) * size_of::<u16>();
    // SAFETY: an `HSTRING` has a null after its text, and `bytes` counts up to it.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            bytes as u32,
        )
    }
    .ok()
}
