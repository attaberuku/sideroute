//! Application metadata. Read resources without executing code from the selected program.
use crate::{procs, state, tray::wide};
use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, PrivateExtractIconsW};

fn description(path: &[u16]) -> Option<String> {
    // Keep version.dll out of the installer's static import table (Downloads).
    use std::ffi::c_void;
    type Size = unsafe extern "system" fn(*const u16, *mut u32) -> u32;
    type Read = unsafe extern "system" fn(*const u16, u32, u32, *mut c_void) -> i32;
    type Query = unsafe extern "system" fn(*const c_void, *const u16, *mut *mut c_void, *mut u32) -> i32;
    static API: std::sync::OnceLock<Option<(Size, Read, Query)>> = std::sync::OnceLock::new();
    let (size, read, query) = API
        .get_or_init(|| unsafe {
            let lib = LoadLibraryExW(wide("version.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if lib.is_null() {
                return None;
            }
            Some((
                std::mem::transmute::<_, Size>(GetProcAddress(lib, c"GetFileVersionInfoSizeW".as_ptr().cast())?),
                std::mem::transmute::<_, Read>(GetProcAddress(lib, c"GetFileVersionInfoW".as_ptr().cast())?),
                std::mem::transmute::<_, Query>(GetProcAddress(lib, c"VerQueryValueW".as_ptr().cast())?),
            ))
        })
        .as_ref()?;
    let len = unsafe { size(path.as_ptr(), null_mut()) };
    if len == 0 || len > 4_194_304 {
        return None;
    }
    let mut data = vec![0u32; (len as usize).div_ceil(4)];
    if unsafe { read(path.as_ptr(), 0, len, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let lookup = |key: &str, binary: bool| {
        let mut p = null_mut();
        let mut n = 0;
        if unsafe { query(data.as_ptr().cast(), wide(key).as_ptr(), &mut p, &mut n) } == 0 || p.is_null() {
            return None;
        }
        let words = if binary { n / 2 } else { n } as usize;
        let offset = (p as usize).checked_sub(data.as_ptr() as usize)?;
        if offset % 2 != 0 || offset.checked_add(words * 2)? > len as usize {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(p.cast::<u16>(), words) })
    };
    for pair in lookup(r"\VarFileInfo\Translation", true)?.chunks_exact(2) {
        let key = format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", pair[0], pair[1]);
        if let Some(s) = lookup(&key, false) {
            let text = String::from_utf16_lossy(s);
            let text = text.trim_end_matches('\0').trim();
            if !text.is_empty() && !text.chars().any(char::is_control) {
                return Some(text.chars().take(100).collect());
            }
        }
    }
    None
}

struct Info {
    name: String,
    icon: HICON,
    path: String,
}
impl Drop for Info {
    fn drop(&mut self) {
        if !self.icon.is_null() {
            unsafe { DestroyIcon(self.icon) };
        }
    }
}
thread_local! {
    static CACHE: std::cell::RefCell<HashMap<String, Info>> = Default::default();
}

#[derive(Clone, PartialEq)]
pub struct Row {
    pub exe: String,
    pub label: String,
    pub icon: HICON,
}

pub fn lists() -> [Vec<Row>; 2] {
    let routes = state::Routes::load().unwrap_or_default();
    use crate::scope::{covers, file, rule};
    let mut running = Vec::new();
    let mut images = routes.images.clone();
    for path in procs::window_apps() {
        if let Some(key) = routes.apps.iter().find(|a| covers(a, &path)) {
            if !images.get(key).is_some_and(|p| std::path::Path::new(p).is_file()) {
                images.insert(key.clone(), path);
            }
            continue;
        }
        if routes.related.values().flatten().any(|p| covers(p, &path))
            || running
                .iter()
                .any(|p: &String| rule(p).eq_ignore_ascii_case(&rule(&path)))
        {
            continue;
        }
        running.push(path);
    }
    CACHE.with_borrow_mut(|cache| {
        cache.retain(|name, _| running.contains(name) || routes.apps.contains(name));
        for name in running.iter().chain(&routes.apps) {
            let path = images.get(name).unwrap_or(name).clone();
            if !crate::scope::local(&path) || !procs::allowed(file(&path)) {
                continue;
            }
            if cache.get(name).is_some_and(|info| info.path == path) {
                continue;
            }
            if !std::path::Path::new(&path).is_file() {
                continue;
            }
            let w = wide(&path);
            let mut icon = null_mut();
            unsafe {
                PrivateExtractIconsW(w.as_ptr(), 0, 32, 32, &mut icon, null_mut(), 1, 0);
            }
            let label = description(&w).unwrap_or_else(|| file(&path).trim_end_matches(".exe").to_string());
            cache.insert(
                name.clone(),
                Info {
                    name: label,
                    icon,
                    path,
                },
            );
        }
        let row = |exe: &String| {
            let info = cache.get(exe);
            let path = images.get(exe).unwrap_or(exe);
            let mut label = info.map_or_else(|| file(path).trim_end_matches(".exe").to_string(), |i| i.name.clone());
            if cache.iter().any(|(n, i)| n != exe && i.name == label) {
                let parent = path.rsplit('\\').nth(1).unwrap_or("");
                label.push_str(&format!(" ({parent})"));
            }
            Row {
                exe: exe.clone(),
                label,
                icon: info.map_or(null_mut(), |i| i.icon),
            }
        };
        [routes.apps.iter().map(row).collect(), running.iter().map(row).collect()]
    })
}
