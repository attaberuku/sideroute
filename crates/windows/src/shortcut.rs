//! A single Win32 virtual key and modifiers. Keep the old registration until
//! both the new registration and its on-disk replacement have succeeded.
const ALT: u32 = 1;
const CTRL: u32 = 2;
const SHIFT: u32 = 4;
pub const RECOMMENDED: Key = Key(CTRL | SHIFT, 0x79); // F10
pub const LEGACY: Key = Key(CTRL | ALT, b'V' as u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(u32, u32);

impl Key {
    fn valid(self) -> bool {
        let Self(mods, vk) = self;
        mods & (CTRL | ALT) != 0
            && mods & !(CTRL | ALT | SHIFT) == 0
            && matches!(vk, 0x30..=0x39 | 0x41..=0x5a | 0x70..=0x7a)
            && !(mods == ALT && vk == 0x73) // Alt+F4
    }

    fn parse(text: &str) -> Option<Self> {
        let (prefix, key) = text.rsplit_once('+')?;
        let mut mods = 0;
        for name in prefix.split('+') {
            let flag = match name {
                "Ctrl" => CTRL,
                "Alt" => ALT,
                "Shift" => SHIFT,
                _ => return None,
            };
            if mods & flag != 0 {
                return None;
            }
            mods |= flag;
        }
        let vk = match key.as_bytes() {
            [k] if k.is_ascii_uppercase() || k.is_ascii_digit() => *k as u32,
            _ => 0x6f + key.strip_prefix('F')?.parse::<u8>().ok()? as u32,
        };
        let result = Key(mods, vk);
        result.valid().then_some(result)
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (flag, label) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.0 & flag != 0 {
                f.write_str(label)?;
            }
        }
        if self.1 >= 0x70 {
            write!(f, "F{}", self.1 - 0x6f)
        } else {
            write!(f, "{}", self.1 as u8 as char)
        }
    }
}

#[derive(Default)]
struct Binding {
    id: i32,
    key: Option<Key>,
}

impl Binding {
    fn change<E>(
        &mut self,
        key: Option<Key>,
        register: impl FnOnce(i32, Key) -> Result<(), E>,
        save: impl FnOnce() -> Result<(), E>,
        release: impl Fn(i32),
    ) -> Result<(), E> {
        if key == self.key {
            return save();
        }
        let next = if self.id == 1 { 2 } else { 1 };
        if let Some(k) = key {
            register(next, k)?;
        }
        if let Err(e) = save() {
            if key.is_some() {
                release(next);
            }
            return Err(e);
        }
        if self.key.is_some() {
            release(self.id);
        }
        self.key = key;
        self.id = next;
        Ok(())
    }
}

#[cfg(windows)]
pub use native::*;

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{i18n::t, state};
    use std::{cell::RefCell, fs, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    };

    thread_local! { static ACTIVE: RefCell<Binding> = RefCell::default(); }
    const FILE: &str = "shortcut.txt";

    pub fn setup(upgrade: bool, quiet: bool, disable: bool) -> Result<(), String> {
        if disable {
            return state::write(FILE, b"none");
        }
        if state::dir()
            .join(FILE)
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Ok(());
        }
        let choice = if upgrade {
            LEGACY.to_string()
        } else if quiet {
            RECOMMENDED.to_string()
        } else {
            "ask".into()
        };
        state::write(FILE, choice.as_bytes())
    }

    pub fn remove() -> Result<(), String> {
        for file in [FILE, "shortcut.txt.tmp"] {
            if let Err(e) = fs::remove_file(state::dir().join(file))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    pub fn start(hwnd: HWND) -> Result<bool, &'static str> {
        let setting = fs::read_to_string(state::dir().join(FILE)).map_err(|_| save_error())?;
        match setting.as_str() {
            "ask" => Ok(true),
            "none" => Ok(false),
            _ => {
                let key = Key::parse(&setting).ok_or_else(save_error)?;
                change(hwnd, Some(key), false)?;
                Ok(false)
            }
        }
    }

    pub fn active() -> Option<Key> {
        ACTIVE.with_borrow(|b| b.key)
    }
    pub fn matches(id: usize) -> bool {
        ACTIVE.with_borrow(|b| b.key.is_some() && b.id as usize == id)
    }
    pub fn title() -> &'static str {
        t("VPN shortcut", "VPN kısayolu")
    }
    pub fn conflict() -> &'static str {
        t(
            "This shortcut is already in use. Press another combination.",
            "Bu kısayol kullanımda. Başka bir tuş birleşimi dene.",
        )
    }
    fn save_error() -> &'static str {
        t(
            "Could not save the shortcut. Check Advanced options.",
            "Kısayol kaydedilemedi. Gelişmiş seçenekleri kontrol et.",
        )
    }
    fn register(h: HWND, id: i32, k: Key) -> Result<(), &'static str> {
        if unsafe { RegisterHotKey(h, id, k.0 | MOD_NOREPEAT, k.1) } == 0 {
            Err(conflict())
        } else {
            Ok(())
        }
    }
    pub fn check(h: HWND, k: Key) -> Result<(), &'static str> {
        if active() != Some(k) {
            register(h, 3, k)?;
            unsafe {
                UnregisterHotKey(h, 3);
            }
        }
        Ok(())
    }
    pub fn change(h: HWND, key: Option<Key>, persist: bool) -> Result<(), &'static str> {
        ACTIVE.with_borrow_mut(|b| {
            b.change(
                key,
                |id, k| register(h, id, k),
                || {
                    if persist {
                        let value = key.map_or_else(|| "none".to_owned(), |k| k.to_string());
                        state::write(FILE, value.as_bytes()).map_err(|_| save_error())?;
                    }
                    Ok(())
                },
                |id| unsafe {
                    UnregisterHotKey(h, id);
                },
            )
        })
    }

    // Windows swallows even raw input for another program's global shortcut.
    // Only while the user is recording, intercept a chord before dispatch.
    // Never inspect input to other windows or perform I/O in this callback.
    pub const RECORDED: u32 = WM_APP + 33;
    thread_local! {
        static RECORDER: std::cell::Cell<(HWND,HHOOK)> = const { std::cell::Cell::new((null_mut(), null_mut())) };
    }
    pub fn listen(window: Option<HWND>) -> bool {
        let (_, previous) = RECORDER.replace((null_mut(), null_mut()));
        if !previous.is_null() {
            unsafe {
                UnhookWindowsHookEx(previous);
            }
        }
        if let Some(h) = window {
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(chord), null_mut(), 0) };
            if hook.is_null() {
                return false;
            }
            RECORDER.set((h, hook));
        }
        true
    }

    unsafe extern "system" fn chord(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let (h, _) = RECORDER.get();
        if code != HC_ACTION as i32
            || !matches!(wp as u32, WM_KEYDOWN | WM_SYSKEYDOWN)
            || h.is_null()
            || unsafe { GetForegroundWindow() } != h
        {
            return unsafe { CallNextHookEx(null_mut(), code, wp, lp) };
        }
        let vk = unsafe { (*(lp as *const KBDLLHOOKSTRUCT)).vkCode } as u16;
        if matches!(
            vk,
            VK_LCONTROL
                | VK_RCONTROL
                | VK_LMENU
                | VK_RMENU
                | VK_LSHIFT
                | VK_RSHIFT
                | VK_LWIN
                | VK_RWIN
                | VK_ESCAPE
                | VK_TAB
                | VK_RETURN
        ) {
            return unsafe { CallNextHookEx(null_mut(), code, wp, lp) };
        }
        let down = |vk: u16| unsafe { GetAsyncKeyState(vk as _) < 0 };
        let mods = [
            (VK_CONTROL, CTRL),
            (VK_SHIFT, SHIFT),
            (VK_MENU, ALT),
            (VK_LWIN, 8),
            (VK_RWIN, 8),
        ]
        .into_iter()
        .filter(|(vk, _)| down(*vk))
        .fold(0, |m, (_, flag)| m | flag);
        let flags = if down(VK_RMENU) { 16 } else { mods };
        unsafe {
            PostMessageW(h, RECORDED, flags as _, vk as _);
        }
        1
    }

    pub fn capture(wp: WPARAM, lp: LPARAM) -> Result<Key, &'static str> {
        let k = Key(wp as u32, lp as u32);
        if wp == 16 {
            Err(t(
                "AltGr is for typing. Use left Alt or Ctrl.",
                "AltGr yazı yazmak içindir. Sol Alt veya Ctrl kullan.",
            ))
        } else if !k.valid() {
            Err(t(
                "Use Ctrl or Alt with a letter, digit or F1–F11. Avoid system shortcuts.",
                "Ctrl veya Alt ile bir harf, rakam ya da F1–F11 kullan. Sistem kısayollarından kaçın.",
            ))
        } else {
            Ok(k)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_and_display() {
        for key in [LEGACY, RECOMMENDED, Key(5, 0x4a), Key(2, 0x39)] {
            assert_eq!(Key::parse(&key.to_string()), Some(key));
        }
        for bad in [
            "A",
            "Shift+A",
            "Alt+F4",
            "Win+V",
            "Ctrl+F12",
            "Ctrl+F0",
            "Ctrl+Ctrl+V",
            "Ctrl+Tab",
            "Ctrl+ı",
            "Ctrl+p",
        ] {
            assert_eq!(Key::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn failed_replacement_never_releases_the_old_key() {
        let mut b = Binding {
            id: 1,
            key: Some(LEGACY),
        };
        assert!(
            b.change(
                Some(RECOMMENDED),
                |_, _| Err("busy"),
                || panic!(),
                |_| panic!()
            )
            .is_err()
        );
        assert!(
            b.change(
                Some(RECOMMENDED),
                |_, _| Ok(()),
                || Err("disk"),
                |id| assert_eq!(id, 2)
            )
            .is_err()
        );
        assert_eq!((b.id, b.key), (1, Some(LEGACY)));
        b.change(
            None,
            |_, _| panic!(),
            || Ok::<_, ()>(()),
            |id| assert_eq!(id, 1),
        )
        .unwrap();
        assert_eq!(b.key, None);
    }
}
