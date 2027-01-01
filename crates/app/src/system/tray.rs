//! The icon next to the clock.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HICON, IMAGE_ICON, LR_SHARED, LoadImageW, RegisterClassW,
    RegisterWindowMessageW, WINDOW_EX_STYLE, WM_APP, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
    WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use super::{Event, send};

const FROM_ICON: u32 = WM_APP + 1;

/// The number of the icon in `marker.rc`.
const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));

static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Explorer sends this when it starts again, and has then lost the icon.
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Shows the icon. The thread that calls this has to read its messages for as long as the icon is
/// there.
pub fn show() -> Result<()> {
    // SAFETY: the class and the window have static names, and `on_message` has the signature that
    // the class needs.
    let window = unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let program = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: program,
            lpszClassName: w!("Marker.Tray"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class.lpszClassName,
            w!("Marker"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(program),
            None,
        )?
    };
    WINDOW.store(window.0 as isize, Ordering::Relaxed);
    add_icon(window);
    Ok(())
}

fn facts(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..NOTIFYICONDATAW::default()
    }
}

fn add_icon(window: HWND) {
    let mut icon = NOTIFYICONDATAW {
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: FROM_ICON,
        ..facts(window)
    };
    for (to, from) in icon.szTip.iter_mut().zip("Marker".encode_utf16()) {
        *to = from;
    }
    // SAFETY: `icon` is complete and lives past the call. A shared icon is not ours to free.
    unsafe {
        if let Ok(program) = GetModuleHandleW(None)
            && let Ok(image) = LoadImageW(Some(program.into()), ICON, IMAGE_ICON, 32, 32, LR_SHARED)
        {
            icon.hIcon = HICON(image.0);
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &icon);
    }
}

/// Without this the icon stays until the mouse moves over it.
pub fn hide() {
    let window = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    // SAFETY: Windows looks the icon up by its window and number, and ignores one it doesn't know.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &facts(window)) };
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    match message {
        FROM_ICON => match long.0 as u32 {
            WM_LBUTTONUP => send(Event::Toggle),
            WM_RBUTTONUP => send(Event::TrayMenu),
            _ => {}
        },
        _ if TASKBAR_CREATED.get() == Some(&message) => add_icon(window),
        // SAFETY: these are the values Windows passed in.
        _ => return unsafe { DefWindowProcW(window, message, wide, long) },
    }
    LRESULT(0)
}
