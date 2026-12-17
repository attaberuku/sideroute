//! Shared visual layer for the installer and app. Real buttons, lists and edits
//! keep their native keyboard, focus, password and accessibility behavior.
use crate::{i18n::t, tray::wide};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{LibraryLoader::*, Registry::*},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{EM_GETRECT, EM_SETCUEBANNER, WM_MOUSELEAVE},
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
        Input::KeyboardAndMouse::{GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub const WIDTH: i32 = 552;
pub const M: i32 = 24;
pub const INNER: i32 = WIDTH - 2 * M;
pub const BODY: usize = 0;
pub const STRONG: usize = 1;
pub const HEADING: usize = 2;
pub const LARGE: usize = 3;
pub const SMALL: usize = 4;
pub const MONO: usize = 5;

#[derive(Clone, Copy)]
pub struct Colors {
    pub dark: bool,
    pub high: bool,
    pub bg: u32,
    pub panel: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub hover: u32,
    pub accent: u32,
    pub ink: u32,
    pub track: u32,
    pub button: u32,
}

/// Convert the design's RRGGBB notation to COLORREF.
pub const fn rgb(hex: u32) -> u32 {
    hex.swap_bytes() >> 8
}

fn palette() -> Colors {
    let mut light = 1u32;
    let mut size = 4;
    unsafe {
        let mut hc = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as _,
            ..Default::default()
        };
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&mut hc as *mut HIGHCONTRASTW).cast(),
            0,
        );
        if hc.dwFlags & HCF_HIGHCONTRASTON != 0 {
            let bg = GetSysColor(COLOR_WINDOW);
            let text = GetSysColor(COLOR_WINDOWTEXT);
            return Colors {
                dark: false,
                high: true,
                bg,
                panel: bg,
                text,
                muted: text,
                line: text,
                hover: bg,
                accent: GetSysColor(COLOR_HIGHLIGHT),
                ink: GetSysColor(COLOR_HIGHLIGHTTEXT),
                track: text,
                button: text,
            };
        }
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut light as *mut u32).cast(),
            &mut size,
        );
    }
    if light == 0 {
        Colors {
            dark: true,
            high: false,
            bg: rgb(0x131521),
            panel: rgb(0x1e2232),
            text: rgb(0xf4f5ff),
            muted: rgb(0xb5bdd2),
            line: rgb(0x383e55),
            hover: rgb(0x2b314a),
            accent: rgb(0xa6adff),
            ink: rgb(0x171a32),
            track: rgb(0x969eb5),
            button: rgb(0xb7c1ff),
        }
    } else {
        Colors {
            dark: false,
            high: false,
            bg: rgb(0xf5f6fc),
            panel: rgb(0xffffff),
            text: rgb(0x161c36),
            muted: rgb(0x545f7c),
            line: rgb(0xdce0ef),
            hover: rgb(0xedf0ff),
            accent: rgb(0x454cd8),
            ink: rgb(0xffffff),
            track: rgb(0x707a94),
            button: rgb(0x3741c2),
        }
    }
}

pub struct Style {
    pub dpi: i32,
    pub height: i32,
    pub c: Colors,
    pub fonts: [HFONT; 6],
    banner: HICON,
    logo: HICON,
    bg: HBRUSH,
    panel: HBRUSH,
}

impl Drop for Style {
    fn drop(&mut self) {
        unsafe {
            for obj in self.fonts.into_iter().chain([self.bg, self.panel]) {
                DeleteObject(obj);
            }
            for icon in [self.logo, self.banner] {
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
            }
        }
    }
}

thread_local! {
    // Only one visible top-level window per process (setup or chooser).
    static STYLE:RefCell<Option<Rc<Style>>> = const { RefCell::new(None) };
}

pub fn style() -> Rc<Style> {
    STYLE.with_borrow(|s| s.as_ref().unwrap().clone())
}
pub fn release() {
    STYLE.with_borrow_mut(|s| *s = None);
}
pub fn child(hwnd: HWND, id: usize) -> HWND {
    unsafe { GetDlgItem(hwnd, id as i32) }
}
pub fn focus(hwnd: HWND, id: usize) {
    unsafe {
        SetFocus(child(hwnd, id));
    }
}
pub fn text_of(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
pub fn caption(hwnd: HWND, id: usize, label: &str) {
    let h = child(hwnd, id);
    if text_of(h) != label {
        unsafe {
            SetWindowTextW(h, wide(label).as_ptr());
            InvalidateRect(h, null(), 0);
        }
    }
}
pub fn show(hwnd: HWND, id: usize, on: bool) {
    unsafe {
        ShowWindow(child(hwnd, id), if on { SW_SHOWNA } else { SW_HIDE });
    }
}
pub fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut r);
    }
    r
}
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub fn inset(mut r: RECT, n: i32) -> RECT {
    r.left += n;
    r.right -= n;
    r.top += n;
    r.bottom -= n;
    r
}
pub fn fill(dc: HDC, r: RECT, color: u32) {
    unsafe {
        SetDCBrushColor(dc, color);
        FillRect(dc, &r, GetStockObject(DC_BRUSH));
    }
}

/// The stock GDI RoundRect has jagged corners at 96 DPI. Fill the middle
/// in bulk and blend the two edge pixels of each scanline into the buffer.
pub fn round(dc: HDC, r: RECT, radius: i32, color: u32) {
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let n = radius.min(w / 2).min(h / 2);
    if n < 2 {
        fill(dc, r, color);
        return;
    }
    let bg = unsafe { GetPixel(dc, r.left + n, r.top) };
    let radius = n as f32;
    fill(dc, rect(r.left, r.top + n, w, h - 2 * n), color);
    for y in 0..n {
        let dy = radius - y as f32 - 0.5;
        let gap = radius - (radius * radius - dy * dy).sqrt();
        let x = gap.ceil() as i32;
        let coverage = ((x as f32 - gap) * 256.0) as u32;
        let mut edge = 0;
        for shift in [0, 8, 16] {
            let blend = ((color >> shift) & 255) * coverage + ((bg >> shift) & 255) * (256 - coverage);
            edge |= (blend >> 8) << shift;
        }
        for line in [r.top + y, r.bottom - 1 - y] {
            fill(dc, rect(r.left + x, line, w - 2 * x, 1), color);
            if x > 0 {
                unsafe {
                    SetPixelV(dc, r.left + x - 1, line, edge);
                    SetPixelV(dc, r.right - x, line, edge);
                }
            }
        }
    }
}

pub fn label(dc: HDC, mut r: RECT, font: HFONT, color: u32, text: &str, align: u32) {
    unsafe {
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(text).as_ptr(),
            -1,
            &mut r,
            align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old);
    }
}

pub fn buffer(dc: HDC, r: RECT, paint: impl FnOnce(HDC)) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        if bitmap.is_null() || mem.is_null() {
            paint(dc);
        } else {
            let old = SelectObject(mem, bitmap);
            SetViewportOrgEx(mem, -r.left, -r.top, null_mut());
            paint(mem);
            BitBlt(dc, r.left, r.top, w, h, mem, r.left, r.top, SRCCOPY);
            SelectObject(mem, old);
        }
        DeleteObject(bitmap);
        DeleteDC(mem);
    }
}

// Keep optional theme APIs out of the import table of an installer in Downloads.
fn title_bar(hwnd: HWND, dark: bool) {
    unsafe {
        let lib = LoadLibraryExW(wide("dwmapi.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return;
        }
        if let Some(proc) = GetProcAddress(lib, c"DwmSetWindowAttribute".as_ptr().cast()) {
            let set: unsafe extern "system" fn(HWND, u32, *const i32, u32) -> i32 = std::mem::transmute(proc);
            let enabled = dark as i32;
            if set(hwnd, 20, &enabled, 4) < 0 {
                set(hwnd, 19, &enabled, 4);
            }
        }
        windows_sys::Win32::Foundation::FreeLibrary(lib);
    }
}

fn scroll_theme(h: HWND, dark: bool) {
    unsafe {
        let lib = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return;
        }
        if let Some(proc) = GetProcAddress(lib, c"SetWindowTheme".as_ptr().cast()) {
            let set: unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32 = std::mem::transmute(proc);
            if dark {
                set(h, wide("DarkMode_Explorer").as_ptr(), null());
            } else {
                set(h, null(), null());
            }
        }
        windows_sys::Win32::Foundation::FreeLibrary(lib);
    }
}

fn work_area(hwnd: HWND, r: Option<RECT>) -> RECT {
    unsafe {
        let monitor = match r {
            Some(r) => MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    }
}

const FRAME: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;

pub fn create(class: &str, title: &str, proc: WNDPROC, preferred: i32) -> Result<HWND, String> {
    unsafe {
        let inst = GetModuleHandleW(null());
        let class = wide(class);
        let wc = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: inst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(inst, 1 as _),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_ptr(),
            wide(title).as_ptr(),
            FRAME,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return Err(t("Cannot open Sideroute.", "Sideroute açılamadı.").into());
        }
        configure(hwnd, GetDpiForSystem() as i32, preferred, None);
        Ok(hwnd)
    }
}

pub fn configure(hwnd: HWND, dpi: i32, preferred: i32, suggested: Option<RECT>) {
    let work = work_area(hwnd, suggested);
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    let s = |v: i32| (v * dpi + 48) / 96;
    let mut r = rect(0, 0, s(WIDTH), 0);
    unsafe {
        AdjustWindowRectExForDpi(&mut r, FRAME, 0, WS_EX_CONTROLPARENT, dpi as _);
    }
    let h = (height - (r.bottom - r.top) - s(8)) * 96 / dpi;
    let logical = h.clamp(300, preferred);
    let w = r.right - r.left;
    let h = r.bottom - r.top + s(logical);
    let x = suggested.map_or(work.left + (width - w) / 2, |r| {
        r.left.min(work.right - w).max(work.left)
    });
    let y = suggested.map_or(work.top + (height - h) / 2, |r| {
        r.top.min(work.bottom - h).max(work.top)
    });
    let c = palette();
    let font = |px, bold, face: &str| unsafe {
        CreateFontW(
            -s(px),
            0,
            0,
            0,
            if bold { 600 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            CLEARTYPE_QUALITY as _,
            DEFAULT_PITCH as _,
            wide(face).as_ptr(),
        )
    };
    let png = include_bytes!("../../../windows/assets/tunnel.png");
    let new = unsafe {
        Rc::new(Style {
            dpi,
            height: logical,
            c,
            fonts: [
                font(15, false, "Segoe UI"),
                font(15, true, "Segoe UI"),
                font(21, true, "Segoe UI"),
                font(25, true, "Segoe UI"),
                font(13, false, "Segoe UI"),
                font(14, false, "Consolas"),
            ],
            bg: CreateSolidBrush(c.bg),
            panel: CreateSolidBrush(c.panel),
            banner: CreateIconFromResourceEx(png.as_ptr(), png.len() as _, 1, 0x30000, 1008, 208, 0),
            logo: LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, s(34), s(34), 0),
        })
    };
    let old = STYLE.with_borrow_mut(|v| v.replace(new));
    title_bar(hwnd, c.dark);
    unsafe {
        if suggested.is_some() || old.is_none() {
            SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // Keep the old HFONTs alive until every child has switched.
        if let Some(prev) = old {
            let ui = style();
            let mut h = GetWindow(hwnd, GW_CHILD);
            while !h.is_null() {
                let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
                if let Some(i) = prev.fonts.iter().position(|&f| f == font) {
                    SendMessageW(h, WM_SETFONT, ui.fonts[i] as _, 1);
                }
                if GetWindowLongW(h, GWL_STYLE) as u32 & WS_VSCROLL != 0 {
                    scroll_theme(h, c.dark);
                }
                h = GetWindow(h, GW_HWNDNEXT);
            }
        }
        InvalidateRect(hwnd, null(), 1);
    }
}

#[derive(Clone, Copy, PartialEq)]
#[repr(usize)]
pub enum Face {
    Brand = 1,
    Banner,
    SetupBanner,
    Secondary,
    Primary,
    Options,
    Details,
    Check,
    Radio,
    Search,
    Edit,
    Danger,
    Progress,
}

impl Style {
    pub fn s(&self, v: i32) -> i32 {
        (v * self.dpi + 48) / 96
    }
    pub fn box_at(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        rect(self.s(x), self.s(y), self.s(w), self.s(h))
    }
    pub fn place(&self, parent: HWND, id: usize, x: i32, y: i32, w: i32, h: i32) {
        unsafe {
            MoveWindow(child(parent, id), self.s(x), self.s(y), self.s(w), self.s(h), 1);
        }
    }
    pub fn card(&self, dc: HDC, r: RECT, focused: bool) {
        let edge = if focused { self.c.accent } else { self.c.line };
        let border = self.s(if focused { 2 } else { 1 });
        round(dc, r, self.s(11), edge);
        round(dc, inset(r, border), self.s(11) - border, self.c.panel);
    }
    pub fn control_color(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let dc = wp as HDC;
        unsafe {
            let edit =
                msg != WM_CTLCOLORSTATIC || GetWindowLongW(lp as HWND, GWL_STYLE) & (ES_READONLY | ES_PASSWORD) != 0;
            SetTextColor(dc, self.c.text);
            SetBkColor(dc, if edit { self.c.panel } else { self.c.bg });
            (if edit { self.panel } else { self.bg }) as _
        }
    }
}

pub fn add(parent: HWND, id: usize, class: &str, text: &str, flags: u32, font: usize, face: Option<Face>) -> HWND {
    unsafe {
        let h = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | flags,
            0,
            0,
            0,
            0,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(h, WM_SETFONT, style().fonts[font] as _, 0);
        if flags & WS_VSCROLL != 0 && style().c.dark {
            scroll_theme(h, true);
        }
        if let Some(face) = face {
            SetWindowSubclass(h, Some(paint_control), face as usize, 0);
        }
        h
    }
}
pub fn button(hwnd: HWND, id: usize, text: &str, face: Face) -> HWND {
    add(hwnd, id, "BUTTON", text, WS_TABSTOP, STRONG, Some(face))
}
pub fn edit(hwnd: HWND, id: usize, placeholder: &str, secret: bool) -> HWND {
    let face = if secret { Face::Edit } else { Face::Search };
    let flags = ES_AUTOHSCROLL | if secret { ES_PASSWORD } else { 0 };
    add(hwnd, id + 100, "STATIC", placeholder, WS_VISIBLE, BODY, None);
    let h = add(hwnd, id, "EDIT", "", WS_TABSTOP | flags as u32, BODY, Some(face));
    // A zero-size, preceding static is the native Win32 label for an edit.
    // Paint the placeholder ourselves because theme cue colours vary.
    unsafe {
        SendMessageW(h, EM_SETCUEBANNER, 0, wide(placeholder).as_ptr() as _);
    }
    h
}
pub fn checked(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) == 1 }
}

// Use the full resolution artwork and downsample once. Stretching an
// icon directly produces stair-stepping at intermediate display scales.
fn artwork(dc: HDC, r: RECT, ui: &Style) {
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, 1008, 208);
        if !mem.is_null() && !bitmap.is_null() {
            let old = SelectObject(mem, bitmap);
            fill(mem, rect(0, 0, 1008, 208), ui.c.bg);
            DrawIconEx(mem, 0, 0, ui.banner, 1008, 208, 0, null_mut(), DI_NORMAL);
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            StretchBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, 1008, 208, SRCCOPY);
            SelectObject(mem, old);
        } else {
            fill(dc, r, rgb(0x3649d9));
        }
        DeleteObject(bitmap);
        DeleteDC(mem);
    }
}

fn paint_face(h: HWND, dc: HDC, r: RECT, id: usize) {
    let ui = style();
    let c = ui.c;
    let s = |v| ui.s(v);
    let text = text_of(h);
    let (w, ht) = (r.right, r.bottom);
    let mid = ht / 2;
    let face = |kind: Face| kind as usize == id;
    fill(dc, r, c.bg);
    if face(Face::Brand) {
        let side = s(34).min(ht);
        unsafe {
            DrawIconEx(dc, 0, (ht - side) / 2, ui.logo, side, side, 0, null_mut(), DI_NORMAL);
        }
        label(
            dc,
            rect(side + s(9), 0, w - side - s(9), ht),
            ui.fonts[HEADING],
            c.text,
            &text,
            DT_LEFT,
        );
        return;
    }
    if face(Face::Banner) || face(Face::SetupBanner) {
        let (title, sub) = text.split_once('\n').unwrap_or((&text, ""));
        let simple = c.high || ui.banner.is_null();
        if simple {
            round(dc, r, s(14), c.accent);
        } else {
            artwork(dc, r, &ui);
        }
        let ink = if simple { c.ink } else { 0xffffff };
        let font = if ht < s(86) { HEADING } else { LARGE };
        label(
            dc,
            rect(s(22), mid - s(30), w - s(35), s(34)),
            ui.fonts[font],
            ink,
            title,
            DT_LEFT,
        );
        let status = title == t("Connected", "Bağlı");
        let dot = if status && !simple { rgb(0x79ffcf) } else { ink };
        let x = if face(Face::Banner) {
            round(dc, rect(s(23), mid + s(12), s(9), s(9)), s(5), dot);
            s(40)
        } else {
            s(22)
        };
        label(
            dc,
            rect(x, mid + s(4), w - x - s(12), s(24)),
            ui.fonts[BODY],
            ink,
            sub,
            DT_LEFT,
        );
        return;
    }
    if face(Face::Progress) {
        let pos = unsafe { SendMessageW(h, windows_sys::Win32::UI::Controls::PBM_GETPOS, 0, 0) } as i32;
        round(dc, r, ht / 2, c.line);
        if pos > 0 {
            round(
                dc,
                rect(0, 0, w * pos / crate::setup::STEPS as i32, ht),
                ht / 2,
                c.accent,
            );
        }
        return;
    }
    let focused = unsafe { GetFocus() == h };
    let pressed = unsafe { SendMessageW(h, BM_GETSTATE, 0, 0) & 4 != 0 };
    let mut p = POINT::default();
    let hover = unsafe {
        GetCursorPos(&mut p);
        WindowFromPoint(p) == h
    };
    let option = face(Face::Options);
    let choice = face(Face::Check) || face(Face::Radio);
    let primary = face(Face::Primary) || face(Face::Danger);
    let surface = if pressed || hover {
        c.hover
    } else if choice || option {
        c.bg
    } else {
        c.panel
    };
    let mut inner = r;
    if focused {
        round(dc, r, s(9), if c.high { c.text } else { c.accent });
        round(dc, inset(r, s(2)), s(7), c.bg);
        inner = inset(r, s(4));
    }
    if choice {
        round(dc, inner, s(6), surface);
        let mark = rect(s(9), mid - s(9), s(18), s(18));
        let radius = if face(Face::Radio) { s(9) } else { s(4) };
        let on = checked(h);
        round(dc, mark, radius, if on { c.accent } else { c.muted });
        if !on {
            round(dc, inset(mark, s(2)), radius - s(1), surface);
        } else if face(Face::Radio) {
            round(dc, inset(mark, s(5)), s(4), c.ink);
        } else {
            label(dc, mark, ui.fonts[STRONG], c.ink, "✓", DT_CENTER);
        }
        label(
            dc,
            rect(s(37), 0, w - s(42), ht),
            ui.fonts[BODY],
            c.text,
            &text,
            DT_LEFT,
        );
        return;
    }
    let mut ink = c.button;
    if primary {
        let danger = face(Face::Danger) && !c.high;
        let color = if danger {
            if c.dark { rgb(0xffb4b4) } else { rgb(0xb41c38) }
        } else {
            c.accent
        };
        round(dc, inner, s(7), color);
        ink = c.ink;
    } else {
        if !option {
            round(dc, inner, s(8), c.line);
            inner = inset(inner, s(1));
        }
        round(dc, inner, s(7), surface);
    }
    let mut area = r;
    let details = face(Face::Details) && text != t("Back", "Geri");
    if option || details {
        let x = if option { s(10) } else { s(14) };
        if option {
            ink = c.muted;
            for (y, k) in [(-4, 5), (4, 12)] {
                let y = mid + s(y);
                fill(dc, rect(x, y, s(17), s(2)), ink);
                round(dc, rect(x + s(k) - s(3), y - s(2), s(6), s(6)), s(3), ink);
            }
            label(dc, rect(w - s(30), 0, s(20), ht), ui.fonts[SMALL], ink, "▾", DT_CENTER);
            area.right -= s(20);
        } else {
            for (k, v) in [(0, 6), (6, 14), (12, 9)] {
                round(dc, rect(x + s(k), mid + s(7) - s(v), s(2), s(v)), s(1), ink);
            }
        }
        area.left = x + s(24);
    }
    if pressed {
        area.top += s(2);
    }
    label(
        dc,
        area,
        ui.fonts[STRONG],
        ink,
        &text,
        if option || details { DT_LEFT } else { DT_CENTER },
    );
}

unsafe extern "system" fn paint_control(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize) -> LRESULT {
    unsafe {
        let edit = id == Face::Edit as usize || id == Face::Search as usize;
        if edit {
            let result = DefSubclassProc(h, msg, wp, lp);
            if msg == WM_PAINT && GetWindowLongW(h, GWL_STYLE) & ES_READONLY == 0 && GetWindowTextLengthW(h) == 0 {
                let ui = style();
                let mut r = RECT::default();
                SendMessageW(h, EM_GETRECT, 0, (&mut r as *mut RECT) as _);
                let dc = GetDC(h);
                fill(dc, r, ui.c.panel);
                let cue = if id == Face::Search as usize {
                    t("Find an app…", "Uygulama ara…")
                } else {
                    "sr1:…"
                };
                label(dc, r, ui.fonts[BODY], ui.c.muted, cue, DT_LEFT);
                ReleaseDC(h, dc);
            }
            if matches!(msg, WM_SETFOCUS | WM_KILLFOCUS) {
                InvalidateRect(GetParent(h), null(), 0);
            }
            return result;
        }
        if msg == WM_ERASEBKGND {
            return 1;
        }
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let r = client(h);
            buffer(dc, r, |dc| paint_face(h, dc, r, id));
            EndPaint(h, &ps);
            return 0;
        }
        if msg == WM_MOUSEMOVE {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        let result = DefSubclassProc(h, msg, wp, lp);
        if matches!(
            msg,
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_SETFOCUS | WM_KILLFOCUS | BM_SETSTATE | BM_SETCHECK | WM_SETTEXT
        ) {
            InvalidateRect(h, null(), 0);
        }
        result
    }
}
