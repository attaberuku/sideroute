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
    pub helpers: String,
}

pub fn lists() -> [Vec<Row>; 2] {
    let routes = state::Routes::load().unwrap_or_default();
    let mut running = procs::window_apps();
    let all = procs::all_processes();
    let path_for = |name: &str| all.iter().filter(|p| p.2 == name).find_map(|p| procs::image_path(p.0));
    running.retain(|name| {
        if routes.apps.contains(name) || name == "update.exe" {
            return false;
        }
        !path_for(name).is_some_and(|path| routes.related.values().flatten().any(|p| p.eq_ignore_ascii_case(&path)))
    });
    CACHE.with_borrow_mut(|cache| {
        cache.retain(|name, _| running.contains(name) || routes.apps.contains(name));
        for name in running.iter().chain(&routes.apps) {
            let Some(path) = path_for(name).or_else(|| routes.images.get(name).cloned()) else {
                continue;
            };
            if path.as_bytes().get(1..3) != Some(b":\\")
                || !path.rsplit('\\').next().is_some_and(|n| n.to_lowercase() == *name)
            {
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
            let label = description(&w).unwrap_or_else(|| name.trim_end_matches(".exe").to_string());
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
            let mut label = info.map_or_else(|| exe.trim_end_matches(".exe").to_string(), |i| i.name.clone());
            if cache.iter().any(|(n, i)| n != exe && i.name == label) {
                label.push_str(&format!(" ({exe})"));
            }
            let helpers = routes
                .related
                .get(exe)
                .into_iter()
                .flatten()
                .filter_map(|p| p.rsplit('\\').next())
                .map(|n| n.trim_end_matches(".exe"))
                .collect::<Vec<_>>()
                .join(", ");
            Row {
                exe: exe.clone(),
                label,
                icon: info.map_or(null_mut(), |i| i.icon),
                helpers,
            }
        };
        [routes.apps.iter().map(row).collect(), running.iter().map(row).collect()]
    })
}
