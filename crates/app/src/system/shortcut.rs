use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_ESCAPE,
    VK_F1, VK_F24, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, SetWindowsHookExW, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

use super::{Event, send};

/// Windows lists this number as unassigned.
const UNUSED_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);

/// The shortcut as `Shortcut::packed` gives it, where the hook can read it.
static CURRENT: AtomicU32 = AtomicU32::new(0);
static IS_RECORDING: AtomicBool = AtomicBool::new(false);
/// The key that Marker took and that is still down, or 0.
static HELD: AtomicU16 = AtomicU16::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// A Windows virtual key code.
    pub key: u16,
}

impl Default for Shortcut {
    fn default() -> Shortcut {
        Shortcut {
            win: true,
            ctrl: false,
            alt: false,
            shift: false,
            key: VK_SPACE.0,
        }
    }
}

impl Shortcut {
    /// This key with the modifiers that are down now.
    fn pressed(key: u16) -> Shortcut {
        // SAFETY: the call only reads the state of a key. The top bit says it is down.
        let is_down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0.into()) } < 0;
        Shortcut {
            win: is_down(VK_LWIN) || is_down(VK_RWIN),
            ctrl: is_down(VK_CONTROL),
            alt: is_down(VK_MENU),
            shift: is_down(VK_SHIFT),
            key,
        }
    }

    fn packed(self) -> u32 {
        [self.win, self.ctrl, self.alt, self.shift]
            .into_iter()
            .fold(u32::from(self.key), |packed, is_down| {
                packed << 1 | u32::from(is_down)
            })
    }

    /// Whether you can still type with this shortcut in use.
    fn is_usable(self) -> bool {
        let is_function_key = (VK_F1.0..=VK_F24.0).contains(&self.key);
        self.win || self.ctrl || self.alt || is_function_key
    }

    pub fn names(self) -> Vec<String> {
        let modifiers = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ];
        modifiers
            .into_iter()
            .filter(|(is_down, _)| *is_down)
            .map(|(_, name)| name.to_string())
            .chain([key_name(self.key)])
            .collect()
    }

    pub fn make_current(self) {
        CURRENT.store(self.packed(), Ordering::Relaxed);
    }
}

fn key_name(key: u16) -> String {
    let mut name = [0; 32];
    // SAFETY: the calls only look up a name, and get the length of the buffer.
    let length = unsafe {
        let code = MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX);
        let is_extended = code & 0xe000 != 0;
        let details = (code & 0xff) << 16 | u32::from(is_extended) << 24;
        GetKeyNameTextW(details as i32, &mut name)
    };
    match length {
        1.. => as_on_key(&String::from_utf16_lossy(&name[..length as usize])),
        _ => format!("Key {key}"),
    }
}

/// Windows gives names such as `SPACE`, next to ones such as `F12` and `Page Up`.
fn as_on_key(name: &str) -> String {
    let is_word = name.len() > 1 && name.chars().all(|letter| letter.is_ascii_uppercase());
    if is_word {
        name[..1].to_string() + &name[1..].to_lowercase()
    } else {
        name.to_string()
    }
}

/// Takes the next key press as an answer instead of passing it on.
pub fn record(is_recording: bool) {
    IS_RECORDING.store(is_recording, Ordering::Relaxed);
}

pub fn is_recording() -> bool {
    IS_RECORDING.load(Ordering::Relaxed)
}

/// Windows keeps Win+Space for itself, so `RegisterHotKey` refuses it and only a hook sees it. The
/// thread that calls this has to read its messages for as long as the hook is needed.
pub fn listen() -> windows::core::Result<()> {
    // SAFETY: `on_key` has the signature the hook needs.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) }.map(|_| ())
}

/// Runs for each key press in Windows. It looks for the shortcut, keeps nothing and passes every
/// other key on.
unsafe extern "system" fn on_key(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: with this code Windows passes a pointer to the details of the key.
        let key = unsafe { (*(details.0 as *const KBDLLHOOKSTRUCT)).vkCode } as u16;
        let is_down = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if takes(key, is_down) {
            return LRESULT(1);
        }
    }
    // SAFETY: these are the values Windows passed in.
    unsafe { CallNextHookEx(None, code, message, details) }
}

/// Handles a key if it is for Marker.
fn takes(key: u16, is_down: bool) -> bool {
    // Windows sends a key again and again while it is down.
    if HELD.load(Ordering::Relaxed) == key {
        if !is_down {
            HELD.store(0, Ordering::Relaxed);
        }
        return true;
    }
    if !is_down {
        return false;
    }
    if is_recording() {
        if is_modifier(key) {
            return false;
        }
        HELD.store(key, Ordering::Relaxed);
        finish_recording(Shortcut::pressed(key));
        return true;
    }
    // Most keys stop here, before anything looks at the modifiers.
    let current = CURRENT.load(Ordering::Relaxed);
    if current >> 4 != u32::from(key) || Shortcut::pressed(key).packed() != current {
        return false;
    }
    HELD.store(key, Ordering::Relaxed);
    press_unused_key();
    send(Event::Toggle);
    true
}

fn finish_recording(shortcut: Shortcut) {
    let is_escape = shortcut.key == VK_ESCAPE.0;
    if shortcut.is_usable() {
        record(false);
        press_unused_key();
        send(Event::Recorded(Some(shortcut)));
    } else if is_escape {
        record(false);
        send(Event::Recorded(None));
    }
}

fn is_modifier(key: u16) -> bool {
    let left_and_right = VK_LSHIFT.0..=VK_RMENU.0;
    let others = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_CAPITAL, VK_LWIN, VK_RWIN];
    left_and_right.contains(&key) || others.contains(&VIRTUAL_KEY(key))
}

/// Windows opens Start when Win goes up and it has seen no other key. It doesn't see the ones that
/// Marker takes.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_each_shortcut_differently() {
        let win_space = Shortcut::default();
        let ctrl_space = Shortcut {
            win: false,
            ctrl: true,
            ..win_space
        };
        assert_eq!(win_space.packed() >> 4, u32::from(VK_SPACE.0));
        assert_ne!(win_space.packed(), ctrl_space.packed());
    }

    #[test]
    fn takes_a_held_key_until_it_goes_up() {
        let key = VK_F24.0;
        let shortcut = Shortcut {
            win: false,
            key,
            ..Shortcut::default()
        };
        shortcut.make_current();
        assert!(takes(key, true));
        assert_eq!(HELD.load(Ordering::Relaxed), key);
        assert!(takes(key, true));
        assert!(takes(key, false));
        assert_eq!(HELD.load(Ordering::Relaxed), 0);
        assert!(!takes(key, false));
    }

    #[test]
    fn names_keys_like_the_keyboard_does() {
        for (name, shown) in [
            ("SPACE", "Space"),
            ("F12", "F12"),
            ("A", "A"),
            ("Page Up", "Page Up"),
        ] {
            assert_eq!(as_on_key(name), shown);
        }
    }

    #[test]
    fn needs_a_modifier_for_keys_you_type_with() {
        let plain = |key| Shortcut {
            win: false,
            key,
            ..Shortcut::default()
        };
        assert!(!plain(VK_SPACE.0).is_usable());
        assert!(plain(VK_F1.0).is_usable());
        let shift_a = Shortcut {
            shift: true,
            ..plain(0x41)
        };
        assert!(!shift_a.is_usable());
    }
}
