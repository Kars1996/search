//! What Marker asks of Windows that GPUI has no call for.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{Bounds, Result, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE,
    WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateRectRgn, DIB_RGB_COLORS,
    DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, HBITMAP, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, ReleaseDC, SetWindowRgn,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Image_HorizontalSize, PKEY_Image_VerticalSize, PKEY_Video_FrameHeight,
    PKEY_Video_FrameWidth,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, GetMessageW, GetWindowRect, HC_ACTION, HWND_NOTOPMOST,
    HWND_TOPMOST, KBDLLHOOKSTRUCT, MSG, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos,
    SetWindowsHookExW, ShowWindow, SystemParametersInfoW, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};

/// The value of `DRIVE_FIXED`, which the `windows` crate keeps in another module.
const DRIVE_FIXED: u32 = 3;

/// A key that no keyboard has and no program uses.
const UNUSED_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);

/// Every drive inside the computer, such as `C:\`.
pub fn drives() -> Vec<PathBuf> {
    // SAFETY: the call takes nothing.
    let letters = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|place| letters & (1 << place) != 0)
        .map(|place| format!("{}:\\", char::from(b'A' + place)))
        .filter(|drive| {
            // SAFETY: the text ends in a null and lives past the call.
            unsafe { GetDriveTypeW(&HSTRING::from(drive.as_str())) == DRIVE_FIXED }
        })
        .map(PathBuf::from)
        .collect()
}

pub fn shows_animations() -> bool {
    let mut shows = BOOL(1);
    // SAFETY: the setting is one `BOOL`, and `shows` has room for it.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut shows).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || shows.as_bool()
}

/// The window Marker draws in. It covers the screen and is see-through around the pill.
#[derive(Clone, Copy)]
pub struct Overlay(HWND);

impl Overlay {
    pub fn of(window: &Window) -> Option<Overlay> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return None;
        };
        let overlay = Overlay(HWND(handle.hwnd.get() as *mut _));
        overlay.drop_frame();
        Some(overlay)
    }

    /// Windows 11 draws a line and round corners around each window. It also shrinks a window that
    /// opens or closes, on top of the fade that Marker draws.
    fn drop_frame(self) {
        let corners = DWMWCP_DONOTROUND;
        let border = DWMWA_COLOR_NONE;
        let is_still = BOOL(1);
        // SAFETY: each pointer is to a value of the size that is passed. Windows 10 lacks some
        // of these and returns an error, which changes nothing there.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.0,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                size_of_val(&corners) as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.0,
                DWMWA_BORDER_COLOR,
                (&raw const border).cast(),
                size_of_val(&border) as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.0,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const is_still).cast(),
                size_of_val(&is_still) as u32,
            );
        }
    }

    /// Covers the screen the mouse is on, without the taskbar.
    pub fn show(self) {
        self.keep_all();
        let mut mouse = POINT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: both structs live past the calls, and `cbSize` is set as the call wants.
        unsafe {
            let _ = GetCursorPos(&mut mouse);
            let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let area = info.rcWork;
                let _ = SetWindowPos(
                    self.0,
                    Some(HWND_TOPMOST),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_SHOWWINDOW,
                );
            }
        }
    }

    /// Keeps only the part that shows the panel, in dots from the top left of the window. Clicks
    /// next to it then reach the programs behind, and other windows can cover it.
    pub fn keep_only(self, part: Bounds<i32>) {
        let mut frame = RECT::default();
        let mut inside = POINT::default();
        // SAFETY: both structs live past the calls. Windows owns the region once it is set.
        unsafe {
            let _ = GetWindowRect(self.0, &mut frame);
            let _ = ClientToScreen(self.0, &mut inside);
            let left = inside.x - frame.left + part.left();
            let top = inside.y - frame.top + part.top();
            let region = CreateRectRgn(left, top, left + part.size.width, top + part.size.height);
            SetWindowRgn(self.0, Some(region), true);
        }
        self.stack(HWND_NOTOPMOST);
    }

    /// Undoes `keep_only`.
    pub fn keep_all(self) {
        // SAFETY: no region is the normal state of a window.
        unsafe { SetWindowRgn(self.0, None, true) };
        self.stack(HWND_TOPMOST);
    }

    fn stack(self, place: HWND) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: the call only changes which windows this one is above.
        let _ = unsafe { SetWindowPos(self.0, Some(place), 0, 0, 0, 0, flags) };
    }

    pub fn hide(self) {
        // SAFETY: hiding a window is safe, also when it is hidden or gone.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }
}

static WAKE: OnceLock<UnboundedSender<()>> = OnceLock::new();

/// Tells when to open, for the shortcut and for a second start of the program.
///
/// Returns nothing when Marker already runs. That copy has then been told to open.
pub fn wake_ups() -> Result<Option<UnboundedReceiver<()>>> {
    // SAFETY: the name ends in a null. `GetLastError` has to come right after the call.
    let (event, runs_already) = unsafe {
        let event = CreateEventW(None, false, false, w!("Local\\Marker.Open"))?;
        (event, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if runs_already {
        // SAFETY: the handle is open until the second call.
        unsafe {
            SetEvent(event)?;
            CloseHandle(event)?;
        }
        return Ok(None);
    }

    let (sender, receiver) = unbounded();
    let _ = WAKE.set(sender);
    let event = event.0 as usize;
    std::thread::spawn(move || {
        let event = windows::Win32::Foundation::HANDLE(event as *mut _);
        // SAFETY: nothing closes the handle while the program runs.
        while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
            wake();
        }
    });
    std::thread::spawn(listen_for_shortcut);
    Ok(Some(receiver))
}

fn wake() {
    if let Some(sender) = WAKE.get() {
        let _ = sender.unbounded_send(());
    }
}

/// Windows keeps Win+Space for itself, so `RegisterHotKey` refuses it and only a hook sees it.
fn listen_for_shortcut() {
    // SAFETY: `on_key` has the signature the hook needs, and this thread reads messages for as
    // long as the hook lives.
    unsafe {
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).is_err() {
            return;
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {}
    }
}

/// Runs for each key press in Windows. It looks for Win+Space, keeps nothing and passes every
/// other key on.
unsafe extern "system" fn on_key(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
    // SAFETY: with this code Windows passes a pointer to the details of the key.
    let is_space = code == HC_ACTION as i32
        && unsafe { (*(details.0 as *const KBDLLHOOKSTRUCT)).vkCode } == u32::from(VK_SPACE.0);
    if is_space && only_win_is_down() {
        if matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            press_unused_key();
            wake();
        }
        return LRESULT(1);
    }
    // SAFETY: these are the values Windows passed in.
    unsafe { CallNextHookEx(None, code, message, details) }
}

fn only_win_is_down() -> bool {
    // SAFETY: the call only reads the state of a key. The top bit says it is down.
    let is_down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0.into()) } < 0;
    (is_down(VK_LWIN) || is_down(VK_RWIN))
        && ![VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(is_down)
}

/// Windows opens Start when Win goes up and it has seen no other key. It doesn't see the space.
fn press_unused_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: UNUSED_KEY,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    };
    let press = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    // SAFETY: both items are complete keyboard inputs of the size that is passed.
    unsafe { SendInput(&press, size_of::<INPUT>() as i32) };
}

/// A picture with four bytes for each dot: blue, green, red and alpha.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// Runs something that needs COM, which each thread starts and ends for itself.
fn with_com<T>(run: impl FnOnce() -> T) -> T {
    // SAFETY: each start that worked has its end on the same thread, after `run` let go of its items.
    let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = run();
    if started {
        // SAFETY: see above.
        unsafe { CoUninitialize() };
    }
    result
}

fn shell_item<T: Interface>(path: &Path) -> Option<T> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the text ends in a null and lives past the call.
    unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None) }.ok()
}

/// How wide and high a picture or video is.
pub fn pixel_size(path: &Path) -> Option<(u32, u32)> {
    with_com(|| {
        let item: IShellItem2 = shell_item(path)?;
        [
            (PKEY_Image_HorizontalSize, PKEY_Image_VerticalSize),
            (PKEY_Video_FrameWidth, PKEY_Video_FrameHeight),
        ]
        .into_iter()
        .find_map(|(width, height)| {
            // SAFETY: both keys live past the calls.
            unsafe { Some((item.GetUInt32(&width).ok()?, item.GetUInt32(&height).ok()?)) }
        })
    })
}

/// The picture Explorer shows for a file, at most `side` dots wide and high.
pub fn thumbnail(path: &Path, side: i32) -> Option<Pixels> {
    with_com(|| {
        let item: IShellItemImageFactory = shell_item(path)?;
        let limit = SIZE { cx: side, cy: side };
        // SAFETY: the bitmap is ours to delete once it is copied.
        unsafe {
            let bitmap = item.GetImage(limit, SIIGBF_THUMBNAILONLY).ok()?;
            let pixels = copy_bitmap(bitmap);
            let _ = DeleteObject(bitmap.into());
            pixels
        }
    })
}

fn copy_bitmap(bitmap: HBITMAP) -> Option<Pixels> {
    let mut facts = BITMAP::default();
    // SAFETY: `facts` is as large as the call is told.
    let read = unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut facts).cast()),
        )
    };
    if read == 0 || facts.bmWidth <= 0 || facts.bmHeight <= 0 {
        return None;
    }
    let (width, height) = (facts.bmWidth as u32, facts.bmHeight as u32);
    let mut bytes = vec![0; (width * height * 4) as usize];
    let mut layout = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: facts.bmWidth,
            // A negative height puts the top row first.
            biHeight: -facts.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: `bytes` has room for every row at 32 bits a dot, and the screen is given back.
    let rows = unsafe {
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height,
            Some(bytes.as_mut_ptr().cast()),
            &mut layout,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        rows
    };
    if rows == 0 {
        return None;
    }
    // A file without transparency can come back with every alpha at zero.
    let (dots, _) = bytes.as_chunks_mut::<4>();
    if dots.iter().all(|dot| dot[3] == 0) {
        dots.iter_mut().for_each(|dot| dot[3] = 255);
    }
    Some(Pixels {
        width,
        height,
        bytes,
    })
}
