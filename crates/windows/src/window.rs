//! Native program chooser. The hidden tray window owns the lifetime of the process.
use crate::{
    i18n::t,
    programs::{self, Row},
    tray::{self, wide},
    wizard::{font, text_of},
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{
        Controls::{DRAWITEMSTRUCT, EM_GETRECT, ODS_SELECTED},
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SAVED: usize = 20;
const RUNNING: usize = 21;
const SEARCH: usize = 22;
const MORE: usize = 23;
const DETAILS: usize = 27;
const CONTENT: usize = 28;
const TITLE1: usize = 29;
const TITLE2: usize = 30;
const STATUS: usize = 24;
const EMPTY: usize = 25;
const HINT: usize = 26;
static BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Window {
    hwnd: HWND,
    tray: HWND,
    dpi: i32,
    dark: bool,
    bg: HBRUSH,
    panel: HBRUSH,
    fonts: [HFONT; 3],
    lists: [Vec<Row>; 2],
}
thread_local! { static UI:RefCell<Window>=RefCell::new(Window::default()); }

fn dark() -> bool {
    let mut light = 1u32;
    let mut size = 4;
    unsafe {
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
    light == 0
}
fn colors(dark: bool) -> (u32, u32, u32, u32) {
    // COLORREF uses BGR order.
    if dark {
        (0x302c29, 0x221f1d, 0xf7f5f3, 0xf5cea0)
    } else {
        (0xfaf7f5, 0xffffff, 0x33271a, 0xb95d15)
    }
}
fn child(hwnd: HWND, id: usize) -> HWND {
    unsafe { GetDlgItem(hwnd, id as i32) }
}
fn caption(hwnd: HWND, id: usize, text: &str) {
    let h = child(hwnd, id);
    if text_of(h) != text {
        unsafe {
            SetWindowTextW(h, wide(text).as_ptr());
        }
    }
}

fn refresh(hwnd: HWND) {
    if BUSY.load(Ordering::Acquire) {
        caption(hwnd, STATUS, t("Changing route…", "Yönlendirme değiştiriliyor…"));
        return;
    }
    caption(hwnd, STATUS, &tray::status());
    if unsafe { IsWindowVisible(child(hwnd, CONTENT)) } != 0 {
        let content = crate::diag::details().replace('\n', "\r\n");
        caption(hwnd, CONTENT, &content);
        return;
    }
    let mut lists = programs::lists();
    let query = text_of(child(hwnd, SEARCH)).to_lowercase();
    lists[1].retain(|row| row.exe.to_lowercase().contains(&query) || row.label.to_lowercase().contains(&query));
    for (i, rows) in lists.into_iter().enumerate() {
        let h = child(hwnd, SAVED + i);
        let empty = rows.is_empty();
        if UI.with_borrow(|ui| ui.lists[i] == rows)
            && unsafe { IsWindowVisible(h) != 0 } == !empty
            && unsafe { IsWindowVisible(child(hwnd, EMPTY + i)) != 0 } == empty
        {
            continue;
        }
        unsafe {
            SendMessageW(h, LB_RESETCONTENT, 0, 0);
            for row in &rows {
                SendMessageW(h, LB_ADDSTRING, 0, wide(&row.label).as_ptr() as LPARAM);
            }
            UI.with_borrow_mut(|ui| ui.lists[i] = rows);
            ShowWindow(h, if empty { SW_HIDE } else { SW_SHOW });
            ShowWindow(child(hwnd, EMPTY + i), if empty { SW_SHOW } else { SW_HIDE });
            InvalidateRect(h, null(), 1);
        }
    }
    caption(
        hwnd,
        HINT,
        if query.is_empty() {
            t("Open an app to see it here.", "Burada görmek için bir uygulama aç.")
        } else {
            t("No matching apps", "Eşleşen uygulama yok")
        },
    );
}

fn activate(hwnd: HWND, id: usize) {
    let h = child(hwnd, id);
    let index = unsafe { SendMessageW(h, LB_GETCURSEL, 0, 0) } as usize;
    let Some(exe) = UI.with_borrow(|ui| ui.lists[id - SAVED].get(index).map(|r| r.exe.clone())) else {
        return;
    };
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    refresh(hwnd);
    std::thread::spawn(move || {
        tray::toggle(exe);
        BUSY.store(false, Ordering::Release);
    });
}

fn draw(d: &DRAWITEMSTRUCT) {
    if d.itemID == u32::MAX || !(SAVED..=RUNNING).contains(&(d.CtlID as usize)) {
        return;
    }
    UI.with_borrow(|ui| unsafe {
        let on = d.CtlID as usize == SAVED;
        let Some(row) = ui.lists[(!on) as usize].get(d.itemID as usize) else {
            return;
        };
        let s = |v: i32| v * ui.dpi / 96;
        let dc = d.hDC;
        let mut r = d.rcItem;
        let (_, panel, fg, accent) = colors(ui.dark);
        let selected = d.itemState & ODS_SELECTED != 0;
        let bg = if selected {
            if ui.dark { 0x554130 } else { 0xfcebdc }
        } else {
            panel
        };
        SetDCBrushColor(dc, bg);
        FillRect(dc, &r, GetStockObject(DC_BRUSH));
        SetBkMode(dc, TRANSPARENT as i32);
        if !row.icon.is_null() {
            DrawIconEx(
                dc,
                r.left + s(10),
                r.top + s(9),
                row.icon,
                s(24),
                s(24),
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
        let old = SelectObject(dc, ui.fonts[1]);
        SetTextColor(dc, if on { accent } else { fg });
        let mut action = r;
        action.left = r.right - s(80);
        let label = if on {
            t("●  On", "●  Açık")
        } else {
            t("○  Off", "○  Kapalı")
        };
        DrawTextW(
            dc,
            wide(label).as_ptr(),
            -1,
            &mut action,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SetTextColor(dc, fg);
        SelectObject(dc, ui.fonts[0]);
        r.left += s(44);
        r.right -= s(82);
        let flags = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
        DrawTextW(dc, wide(&row.label).as_ptr(), -1, &mut r, flags);
        SelectObject(dc, old);
    });
}

// The system cue banner ignores WM_CTLCOLOREDIT and is too dim on the dark panel.
unsafe extern "system" fn dark_search(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if msg == WM_PAINT && GetWindowTextLengthW(hwnd) == 0 {
            let mut rect = RECT::default();
            SendMessageW(hwnd, EM_GETRECT, 0, (&mut rect as *mut RECT) as _);
            let dc = GetDC(hwnd);
            let old = SelectObject(dc, SendMessageW(hwnd, WM_GETFONT, 0, 0) as _);
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, 0xcac4be);
            DrawTextW(
                dc,
                wide(t("Find an app…", "Uygulama ara…")).as_ptr(),
                -1,
                &mut rect,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            ReleaseDC(hwnd, dc);
        }
        result
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if unsafe { IsWindowVisible(child(hwnd, CONTENT)) } != 0 {
                unsafe {
                    SendMessageW(hwnd, WM_COMMAND, DETAILS, 0);
                }
            }
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
                KillTimer(hwnd, 1);
            }
            0
        }
        WM_TIMER => {
            refresh(hwnd);
            0
        }
        WM_COMMAND => {
            let id = wp & 0xffff;
            match (id, (wp >> 16) as u32) {
                (DETAILS, 0) => unsafe {
                    let open = IsWindowVisible(child(hwnd, CONTENT)) == 0;
                    for id in [SAVED, RUNNING, EMPTY, HINT, SEARCH, TITLE1, TITLE2] {
                        ShowWindow(child(hwnd, id), if open { SW_HIDE } else { SW_SHOW });
                    }
                    for id in [CONTENT, MORE] {
                        ShowWindow(child(hwnd, id), if open { SW_SHOW } else { SW_HIDE });
                    }
                    caption(
                        hwnd,
                        DETAILS,
                        if open {
                            t("Back", "Geri")
                        } else {
                            t("Details", "Ayrıntılar")
                        },
                    );
                    refresh(hwnd);
                },
                (MORE, 0) => tray::show_menu(UI.with_borrow(|ui| ui.tray), true),
                (SEARCH, EN_CHANGE) => {
                    unsafe {
                        InvalidateRect(child(hwnd, SEARCH), null(), 1);
                    }
                    refresh(hwnd);
                }
                (2, 0) => unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                },
                _ => {}
            }
            0
        }
        WM_DRAWITEM => {
            draw(unsafe { &*(lp as *const DRAWITEMSTRUCT) });
            1
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => UI.with_borrow(|ui| {
            let (bg, panel, fg, _) = colors(ui.dark);
            let normal = msg == WM_CTLCOLORSTATIC;
            unsafe {
                SetTextColor(wp as _, fg);
                SetBkColor(wp as _, if normal { bg } else { panel });
            }
            (if normal { ui.bg } else { ui.panel }) as LRESULT
        }),
        WM_ERASEBKGND => {
            let mut r = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut r);
                FillRect(wp as _, &r, UI.with_borrow(|ui| ui.bg));
            }
            1
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// Let the list box handle keyboard navigation. Only an explicit click,
// Enter or Space changes routing.
pub fn dialog(msg: &MSG) -> bool {
    let hwnd = UI.with_borrow(|ui| ui.hwnd);
    if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) } == 0 {
        return false;
    }
    for id in [SAVED, RUNNING] {
        if msg.hwnd == child(hwnd, id) {
            if msg.message == WM_KEYDOWN && matches!(msg.wParam, 13 | 32) {
                activate(hwnd, id);
                return true;
            }
            if msg.message == WM_LBUTTONUP {
                let hit = unsafe { SendMessageW(msg.hwnd, LB_ITEMFROMPOINT, 0, msg.lParam) };
                unsafe {
                    DispatchMessageW(msg);
                }
                if hit >> 16 == 0 && hit == unsafe { SendMessageW(msg.hwnd, LB_GETCURSEL, 0, 0) } {
                    activate(hwnd, id);
                }
                return true;
            }
        }
    }
    unsafe { IsDialogMessageW(hwnd, msg) != 0 }
}

fn create(tray: HWND) -> HWND {
    unsafe {
        let inst = GetModuleHandleW(null());
        let class = wide("SideroutePrograms");
        let icon = LoadIconW(inst, 1 as _);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let dpi = GetDpiForSystem() as i32;
        let s = |v: i32| v * dpi / 96;
        let mut work = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        let height = ((work.bottom - work.top) * 96 / dpi - 54).clamp(400, 600);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut r = RECT {
            left: 0,
            top: 0,
            right: s(494),
            bottom: s(height),
        };
        AdjustWindowRectExForDpi(&mut r, style, 0, WS_EX_CONTROLPARENT, dpi as u32);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_ptr(),
            wide("Sideroute").as_ptr(),
            style,
            (work.left + work.right - w) / 2,
            (work.top + work.bottom - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return hwnd;
        }
        let dark = dark();
        let (bg, panel, _, _) = colors(dark);
        let fonts = [font(11, 400, dpi), font(10, 600, dpi), font(18, 600, dpi)];
        UI.with_borrow_mut(|ui| {
            *ui = Window {
                hwnd,
                tray,
                dpi,
                dark,
                bg: CreateSolidBrush(bg),
                panel: CreateSolidBrush(panel),
                fonts,
                ..Default::default()
            }
        });
        let add = |class: &str, text: &str, id: usize, x, y, width, height, flags: u32, f: usize| {
            let h = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_VISIBLE | WS_CHILD | flags,
                s(x),
                s(y),
                s(width),
                s(height),
                hwnd,
                id as _,
                inst,
                null(),
            );
            SendMessageW(h, WM_SETFONT, fonts[f] as _, 1);
            h
        };
        let logo = add("STATIC", "", 0, 20, 20, 36, 36, 3, 0);
        SendMessageW(logo, STM_SETICON, icon as _, 0);
        add("STATIC", "Sideroute", 0, 68, 10, 290, 32, 0, 2);
        add("STATIC", "", STATUS, 68, 47, 305, 24, 0, 1);
        add(
            "BUTTON",
            t("Details", "Ayrıntılar"),
            DETAILS,
            375,
            16,
            99,
            32,
            WS_TABSTOP,
            1,
        );
        ShowWindow(
            add("BUTTON", t("More ▾", "Diğer ▾"), MORE, 20, 76, 155, 32, WS_TABSTOP, 1),
            SW_HIDE,
        );
        ShowWindow(
            add(
                "EDIT",
                "",
                CONTENT,
                20,
                118,
                454,
                height - 136,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
                1,
            ),
            SW_HIDE,
        );
        add(
            "STATIC",
            t("Using Sideroute", "Sideroute kullananlar"),
            TITLE1,
            20,
            78,
            454,
            23,
            0,
            1,
        );
        let split = if height < 490 { 84 } else { 126 };
        let y = 104 + split;
        add(
            "STATIC",
            t("Other running apps", "Çalışan diğer uygulamalar"),
            TITLE2,
            20,
            y + 16,
            454,
            22,
            0,
            1,
        );
        let search = add(
            "EDIT",
            "",
            SEARCH,
            20,
            y + 43,
            454,
            30,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            0,
        );
        if !dark || SetWindowSubclass(search, Some(dark_search), 1, 0) == 0 {
            SendMessageW(
                search,
                0x1501,
                1,
                wide(t("Find an app…", "Uygulama ara…")).as_ptr() as _,
            );
        }
        for (id, top, ht) in [(SAVED, 104, split), (RUNNING, y + 82, height - y - 100)] {
            add(
                "STATIC",
                if id == SAVED {
                    t(
                        "Choose an app below to use Sideroute.",
                        "Sideroute ile bağlanmak için aşağıdan bir uygulama seç.",
                    )
                } else {
                    ""
                },
                EMPTY + id - SAVED,
                25,
                top + 12,
                445,
                48,
                0,
                0,
            );
            let list = add(
                "LISTBOX",
                "",
                id,
                20,
                top,
                454,
                ht,
                WS_TABSTOP | WS_VSCROLL | (LBS_HASSTRINGS | LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT) as u32,
                0,
            );
            SendMessageW(list, LB_SETITEMHEIGHT, 0, s(42) as _);
        }
        hwnd
    }
}

pub fn show(tray: HWND) {
    let mut hwnd = UI.with_borrow(|ui| ui.hwnd);
    if hwnd.is_null() {
        hwnd = create(tray);
    }
    if hwnd.is_null() {
        tray::notify("Sideroute", t("Cannot open window", "Pencere açılamadı"), true);
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, 1, 1000, None);
    }
    refresh(hwnd);
}
