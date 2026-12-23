//! Native program chooser. Closing the window leaves the tray and tunnel running.
use crate::{
    i18n::t,
    programs::{self, Row},
    shortcut::{self, Key, RECOMMENDED},
    tray::{self, Health, wide},
    ui::*,
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Controls::{
            CheckRadioButton, DRAWITEMSTRUCT, EM_GETFIRSTVISIBLELINE, EM_GETSEL, EM_LINESCROLL,
            EM_SETSEL, ODS_FOCUS, ShowScrollBar,
        },
        Input::KeyboardAndMouse::{
            GetCapture, GetFocus, GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::*,
    },
};

const HEIGHT: i32 = 640;
const BRAND: usize = 10;
const DETAILS: usize = 11;
const BANNER: usize = 12;
const WELCOME: usize = 13;
const TITLE: usize = 14;
const SAVED: usize = 15;
const RUNNING: usize = 16;
const OTHER: usize = 17;
const SEARCH: usize = 18;
const HINT: usize = 19;
const MORE: usize = 20;
const INFO: usize = 21;
const CONTENT: usize = 22;
const CODE: usize = 23;
const PAIR: usize = 24;
const SETUP: usize = 25;
const RECOMMEND: usize = 26;
const CUSTOM: usize = 27;
const NONE: usize = 28;
const RECORD: usize = 29;
const MESSAGE: usize = 30;
const SAVE: usize = 31;
static ASK: AtomicBool = AtomicBool::new(false);
const FINISHED: u32 = WM_APP + 32;
static BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Apps,
    Details,
    Pair,
    Shortcut,
}
#[derive(Default)]
struct Window {
    hwnd: HWND,
    tray: HWND,
    page: Page,
    recording: bool,
    custom: Option<Key>,
    lists: [Vec<Row>; 2],
    unpaired: bool,
}
thread_local! {static UI:RefCell<Window>=RefCell::new(Window::default());}
fn current() -> Page {
    UI.with_borrow(|u| u.page)
}

fn build(h: HWND) {
    add(
        h,
        BRAND,
        "STATIC",
        "Sideroute",
        0,
        HEADING,
        Some(Face::Brand),
    );
    button(h, DETAILS, t("Details", "Ayrıntılar"), Face::Details);
    add(h, BANNER, "STATIC", "", 0, LARGE, Some(Face::Banner));
    button(
        h,
        SETUP,
        t("Use Cloudflare WARP", "Cloudflare WARP kullan"),
        Face::Primary,
    );
    add(
        h,
        WELCOME,
        "STATIC",
        t(
            "Turn on a switch to use the VPN for just that app.",
            "VPN kullanmasını istediğin uygulamanın anahtarını aç.",
        ),
        0,
        BODY,
        None,
    );
    add(h, INFO, "STATIC", "", 0, STRONG, None);
    add(
        h,
        CONTENT,
        "EDIT",
        "",
        WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        MONO,
        Some(Face::Edit),
    );
    edit(h, CODE, t("Pairing code", "Eşleştirme kodu"), true);
    button(h, PAIR, t("Pair", "Eşleştir"), Face::Primary);
    let list = |id, name| {
        add(
            h,
            id,
            "LISTBOX",
            name,
            WS_TABSTOP
                | WS_VSCROLL
                | (LBS_HASSTRINGS | LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT | LBS_NOTIFY) as u32,
            BODY,
            None,
        )
    };
    let active = t("Using Sideroute", "Sideroute kullananlar");
    let running = running_title(false);
    add(h, TITLE, "STATIC", active, 0, STRONG, None);
    list(SAVED, active);
    edit(h, SEARCH, t("Find an app…", "Uygulama ara…"), false);
    add(h, OTHER, "STATIC", running, 0, STRONG, None);
    list(RUNNING, running);
    add(h, HINT, "STATIC", "", 1, BODY, None); // SS_CENTER
    for (id, name) in [
        (
            RECOMMEND,
            &*format!("{}   {}", RECOMMENDED, t("(recommended)", "(önerilen)")),
        ),
        (CUSTOM, t("My own shortcut", "Kendi kısayolum")),
        (NONE, t("No shortcut", "Kısayol kullanma")),
    ] {
        let flags = BS_AUTORADIOBUTTON as u32
            | if id == RECOMMEND {
                WS_TABSTOP | WS_GROUP
            } else {
                0
            };
        add(h, id, "BUTTON", name, flags, BODY, Some(Face::Radio));
    }
    add(
        h,
        RECORD,
        "BUTTON",
        "",
        WS_TABSTOP | WS_GROUP | BS_NOTIFY as u32,
        STRONG,
        Some(Face::Secondary),
    );
    add(h, MESSAGE, "STATIC", "", 0x80, BODY, None);
    button(h, SAVE, t("Save", "Kaydet"), Face::Primary);
    button(
        h,
        MORE,
        t("Advanced options", "Gelişmiş seçenekler"),
        Face::Options,
    );
}

struct Layout {
    short: bool,
    compact: bool,
    banner: i32,
    band: i32,
    row: i32,
    start: i32,
    count: i32,
    running: i32,
    bottom: i32,
    search: i32,
    unpaired: bool,
}
impl Layout {
    fn new(ui: &Style) -> Self {
        let compact = ui.height < 510;
        let short = ui.height < 395;
        let row = if short {
            42
        } else if compact {
            46
        } else {
            52
        };
        let banner = if short {
            6
        } else if compact {
            51
        } else {
            66
        };
        let band = if short {
            64
        } else if compact {
            86
        } else {
            104
        };
        let start = banner + band + if compact { 6 } else { 14 };
        let bottom = ui.height - if compact { 43 } else { 54 };
        let search = if compact { 34 } else { 42 };
        let (n, unpaired) = UI.with_borrow(|u| (u.lists[0].len() as i32, u.unpaired));
        let count = n.min(((bottom - start - search - 90) / row - 1).clamp(1, 3));
        let saved = if count > 0 {
            count * row + if compact { 40 } else { 54 }
        } else {
            if compact { 28 } else { 40 }
        };
        let running = start + saved + if compact { 26 } else { 30 };
        Self {
            short,
            compact,
            banner,
            band,
            row,
            start,
            count,
            running,
            bottom,
            search,
            unpaired,
        }
    }
}

pub fn running_title(has_saved: bool) -> &'static str {
    if has_saved {
        t("Other running apps", "Çalışan diğer uygulamalar")
    } else {
        t("Running apps", "Çalışan uygulamalar")
    }
}

fn layout(h: HWND) {
    let ui = style();
    let l = Layout::new(&ui);
    let page = current();
    let apps = page == Page::Apps;
    let shortcut = page == Page::Shortcut;
    let saved = l.count != 0;
    for id in [OTHER, RUNNING] {
        caption(h, id, running_title(saved));
    }
    let running = UI.with_borrow(|u| !u.lists[1].is_empty());
    let at = |id, y, height| ui.place(h, id, M, y, INNER, height);
    let top = if l.compact { 8 } else { 16 };
    ui.place(h, BRAND, M, top, 280, 34);
    let back = if l.short { l.bottom } else { top };
    ui.place(h, DETAILS, WIDTH - M - 118, back, 118, 35);
    at(BANNER, l.banner, l.band);
    at(WELCOME, l.start + 3, 24);
    ui.place(h, SETUP, M, l.start, 246, if l.compact { 28 } else { 36 });
    at(TITLE, l.start, 22);
    ui.place(
        h,
        SAVED,
        M + 4,
        l.start + if l.compact { 29 } else { 34 },
        INNER - 8,
        l.count * l.row,
    );
    at(OTHER, l.running - if l.compact { 26 } else { 30 }, 22);
    ui.place(
        h,
        SEARCH,
        M + 40,
        l.running + (l.search - 22) / 2,
        INNER - 54,
        22,
    );
    let y = l.running + l.search;
    let avail = l.bottom - y - if l.compact { 10 } else { 17 };
    // Fit complete rows to short work areas, including fractional DPI.
    let slots = ((avail + 6) / l.row).max(1);
    let item_height = (ui.s(avail) / slots).min(ui.s(l.row + 4));
    for id in [SAVED, RUNNING] {
        let px = if id == SAVED {
            ui.s(l.count * l.row) / l.count.max(1)
        } else {
            item_height
        };
        unsafe {
            SendMessageW(child(h, id), LB_SETITEMHEIGHT, 0, px.max(1) as _);
        }
    }
    ui.place(h, RUNNING, M + 4, y + 1, INNER - 8, avail.max(1));
    ui.place(
        h,
        HINT,
        M + 8,
        y + ((avail - 22) / 2).max(1),
        INNER - 16,
        23,
    );
    ui.place(h, MORE, M - 5, l.bottom, 212, 35);
    at(INFO, l.start, 26);
    let row = if l.compact { 32 } else { 46 };
    let top = l.start + if l.compact { 25 } else { 41 };
    for (i, id) in [RECOMMEND, CUSTOM, NONE].into_iter().enumerate() {
        ui.place(h, id, M, top + i as i32 * row, INNER - 198, row);
    }
    ui.place(h, RECORD, WIDTH - M - 194, top + row + 1, 194, row - 2);
    at(MESSAGE, top + 3 * row + 5, 46);
    ui.place(h, SAVE, WIDTH - M - 140, l.bottom, 140, 35);
    for id in [RECOMMEND, CUSTOM, NONE, RECORD, MESSAGE, SAVE] {
        crate::ui::show(h, id, shortcut);
    }
    ui.place(
        h,
        CONTENT,
        M + 12,
        l.start + 42,
        INNER - 24,
        (l.bottom - l.start - 62).max(30),
    );
    crate::ui::show(h, CODE + 100, page == Page::Pair);
    crate::ui::show(h, SEARCH + 100, apps);
    ui.place(h, CODE, M + 12, l.start + 43, INNER - 24, 22);
    ui.place(h, PAIR, WIDTH - M - 116, l.start + 88, 116, 36);
    for id in [SAVED, RUNNING] {
        let list = child(h, id);
        unsafe {
            let rows = SendMessageW(list, LB_GETCOUNT, 0, 0);
            let height = SendMessageW(list, LB_GETITEMHEIGHT, 0, 0);
            ShowScrollBar(
                list,
                SB_VERT,
                (rows * height > client(list).bottom as isize) as i32,
            );
            RedrawWindow(
                list,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME,
            );
        }
    }
    for (id, on) in [
        (BRAND, !l.short),
        (DETAILS, true),
        (BANNER, true),
        (SETUP, apps && l.unpaired && !saved),
        (WELCOME, apps && !saved && !l.unpaired),
        (TITLE, apps && saved),
        (SAVED, apps && saved),
        (OTHER, apps),
        (SEARCH, apps),
        (RUNNING, apps && running),
        (HINT, apps && !running),
        (INFO, !apps),
        (CONTENT, page == Page::Details),
        (CODE, page == Page::Pair),
        (PAIR, page == Page::Pair),
        (MORE, apps || page == Page::Details),
    ] {
        crate::ui::show(h, id, on);
    }
    unsafe {
        InvalidateRect(h, null(), 0);
    }
}

fn switch(h: HWND, page: Page) {
    stop_recording(h);
    UI.with_borrow_mut(|u| u.page = page);
    caption(
        h,
        DETAILS,
        if page == Page::Apps {
            t("Details", "Ayrıntılar")
        } else {
            t("Back", "Geri")
        },
    );
    caption(
        h,
        INFO,
        if page == Page::Shortcut {
            t(
                "These keys turn the VPN on or off for the app you’re using.",
                "Bu tuşlar o anda kullandığın uygulama için VPN’i açıp kapatır.",
            )
        } else if page == Page::Pair {
            t(
                "Paste the pairing code from your server.",
                "Sunucundan aldığın eşleştirme kodunu yapıştır.",
            )
        } else {
            t(
                "Processes and live connections",
                "Süreçler ve canlı bağlantılar",
            )
        },
    );
    caption(h, CODE, "");
    layout(h);
    refresh(h);
    focus(
        h,
        match page {
            Page::Apps => SEARCH,
            Page::Pair => CODE,
            Page::Shortcut => SAVE,
            Page::Details => CONTENT,
        },
    );
}

fn paint(h: HWND, dc: HDC) {
    let ui = style();
    let l = Layout::new(&ui);
    let c = ui.c;
    let s = |v| ui.s(v);
    let focused = unsafe { GetFocus() };
    fill(dc, client(h), c.bg);
    match current() {
        Page::Apps => {
            if l.count > 0 {
                ui.card(
                    dc,
                    ui.box_at(
                        M,
                        l.start + if l.compact { 25 } else { 30 },
                        INNER,
                        l.count * l.row + 8,
                    ),
                    false,
                );
            }
            let bottom = l.bottom - if l.compact { 5 } else { 12 };
            ui.card(
                dc,
                ui.box_at(M, l.running, INNER, bottom - l.running),
                focused == child(h, SEARCH),
            );
            let y = l.running + l.search;
            fill(dc, ui.box_at(M + 3, y, INNER - 6, 1), c.line);
            let x = M + 13;
            let y = l.running + l.search / 2 - 8;
            round(dc, ui.box_at(x, y, 13, 13), s(7), c.muted);
            round(dc, ui.box_at(x + 2, y + 2, 9, 9), s(5), c.panel);
            for i in 0..6 {
                round(dc, ui.box_at(x + 10 + i, y + 10 + i, 2, 2), s(1), c.muted);
            }
        }
        Page::Details => ui.card(
            dc,
            ui.box_at(M, l.start + 30, INNER, l.bottom - l.start - 38),
            focused == child(h, CONTENT),
        ),
        Page::Shortcut => (),
        Page::Pair => ui.card(
            dc,
            ui.box_at(M, l.start + 32, INNER, 44),
            focused == child(h, CODE),
        ),
    }
    if !l.short
        && current() == Page::Apps
        && let Some(binding) = shortcut::active()
    {
        let key = ui.box_at(WIDTH - M - 158, l.bottom + 4, 158, 27);
        round(dc, key, s(6), c.line);
        round(dc, inset(key, s(1)), s(5), c.bg);
        label(
            dc,
            key,
            ui.fonts[SMALL],
            c.muted,
            &binding.to_string().replace('+', " + "),
            DT_CENTER,
        );
    }
}

fn update_details(h: HWND) {
    let content = child(h, CONTENT);
    let mut begin = 0u32;
    let mut end = 0u32;
    unsafe {
        SendMessageW(
            content,
            EM_GETSEL,
            (&mut begin as *mut u32) as _,
            (&mut end as *mut u32) as _,
        );
        if begin != end {
            return;
        }
        let text = crate::diag::details().replace('\n', "\r\n");
        if text_of(content) == text {
            return;
        }
        let top = SendMessageW(content, EM_GETFIRSTVISIBLELINE, 0, 0);
        SendMessageW(content, WM_SETREDRAW, 0, 0);
        caption(h, CONTENT, &text);
        SendMessageW(content, EM_SETSEL, begin as _, end as _);
        let diff = top - SendMessageW(content, EM_GETFIRSTVISIBLELINE, 0, 0);
        SendMessageW(content, EM_LINESCROLL, 0, diff);
        SendMessageW(content, WM_SETREDRAW, 1, 0);
        InvalidateRect(content, null(), 1);
    }
}

fn update_list(h: HWND, i: usize, rows: Vec<Row>) -> bool {
    if UI.with_borrow(|u| u.lists[i] == rows) {
        return false;
    }
    let list = child(h, SAVED + i);
    let send = |msg, wp, lp| unsafe { SendMessageW(list, msg, wp, lp) };
    let top = send(LB_GETTOPINDEX, 0, 0) as usize;
    let selected = send(LB_GETCURSEL, 0, 0) as usize;
    let anchor = |index: usize| {
        UI.with_borrow(|u| {
            u.lists[i]
                .get(index)
                .and_then(|old| rows.iter().position(|r| r.exe == old.exe))
        })
        .unwrap_or(index.min(rows.len().saturating_sub(1)))
    };
    let first = if top == 0 { 0 } else { anchor(top) };
    let restore = anchor(selected);
    let changed = UI.with_borrow(|u| u.lists[i].len() != rows.len());
    if rows.is_empty() && unsafe { GetFocus() == list } {
        focus(h, SEARCH);
    }
    // WM_SETREDRAW also alters WS_VISIBLE. Only suppress painting on a visible list.
    let visible = unsafe { IsWindowVisible(list) != 0 };
    if visible {
        send(WM_SETREDRAW, 0, 0);
    }
    send(LB_RESETCONTENT, 0, 0);
    let state = if i == 0 {
        t("On", "Açık")
    } else {
        t("Off", "Kapalı")
    };
    for row in &rows {
        let accessible = wide(&format!("{} · {state}", row.label));
        send(LB_ADDSTRING, 0, accessible.as_ptr() as _);
    }
    UI.with_borrow_mut(|u| u.lists[i] = rows);
    if selected != usize::MAX {
        send(LB_SETCURSEL, restore, 0);
    }
    send(LB_SETTOPINDEX, first, 0);
    if visible {
        send(WM_SETREDRAW, 1, 0);
    }
    unsafe {
        InvalidateRect(list, null(), 1);
    }
    changed
}

fn refresh(h: HWND) {
    if BUSY.load(Ordering::Acquire) {
        caption(
            h,
            BANNER,
            t(
                "Working…\nUpdating your connection",
                "İşlem sürüyor…\nBağlantın güncelleniyor",
            ),
        );
        return;
    }
    let health = tray::health();
    let provider = if crate::state::load_warp().is_some() {
        "Cloudflare WARP"
    } else {
        t("My server", "Sunucum")
    };
    let (title, sub) = match health {
        Health::Connected => (t("Connected", "Bağlı"), provider),
        Health::Connecting => (t("Connecting…", "Bağlanıyor…"), provider),
        Health::NotPaired => (
            t("Set up a connection", "Bağlantı kur"),
            t(
                "Choose WARP or your own server.",
                "WARP veya kendi sunucunu seç.",
            ),
        ),
        Health::NoAnswer => (
            t("No response", "Yanıt yok"),
            t("Retrying automatically…", "Otomatik tekrar deneniyor…"),
        ),
        Health::Error => (
            t("Routing problem", "Bağlantı sorunu"),
            t(
                "Open the troubleshooting report.",
                "Sorun giderme raporunu aç.",
            ),
        ),
    };
    caption(h, BANNER, &format!("{title}\n{sub}"));
    match current() {
        Page::Details => return update_details(h),
        Page::Pair | Page::Shortcut => return,
        Page::Apps => {}
    }
    if !unsafe { GetCapture() }.is_null() {
        return;
    }
    let mut changed = UI.with_borrow_mut(|u| {
        let old = u.unpaired;
        u.unpaired = health == Health::NotPaired;
        old != u.unpaired
    });
    let mut lists = programs::lists();
    let fold = |s: &str| s.to_lowercase().replace("i\u{307}", "i");
    let query = fold(&text_of(child(h, SEARCH)));
    lists[1].retain(|row| fold(&row.exe).contains(&query) || fold(&row.label).contains(&query));
    lists[1].sort_by_cached_key(|r| fold(&r.label));
    for (i, rows) in lists.into_iter().enumerate() {
        changed |= update_list(h, i, rows);
    }
    caption(
        h,
        HINT,
        if query.is_empty() {
            t(
                "Open an app to see it here.",
                "Açtığın uygulamalar burada görünür.",
            )
        } else {
            t(
                "No matches. Try another name.",
                "Sonuç yok. Başka bir ad dene.",
            )
        },
    );
    if changed {
        layout(h);
    }
}

fn apply(h: HWND, action: impl FnOnce() + Send + 'static) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    refresh(h);
    let handle = h as usize;
    std::thread::spawn(move || {
        action();
        BUSY.store(false, Ordering::Release);
        unsafe {
            PostMessageW(handle as HWND, FINISHED, 0, 0);
        }
    });
}
fn activate(h: HWND, id: usize) {
    // A newly focused list has a caret even before its first selection.
    let index = unsafe { SendMessageW(child(h, id), LB_GETCARETINDEX, 0, 0) } as usize;
    if let Some(exe) = UI.with_borrow(|u| u.lists[id - SAVED].get(index).map(|r| r.exe.clone())) {
        apply(h, move || tray::toggle(exe));
        if id == RUNNING {
            caption(h, SEARCH, "");
        }
    }
}

fn draw(d: &DRAWITEMSTRUCT) {
    if d.itemID == u32::MAX || !(SAVED..=RUNNING).contains(&(d.CtlID as usize)) {
        return;
    }
    let ui = style();
    let on = d.CtlID as usize == SAVED;
    let Some(row) = UI.with_borrow(|u| u.lists[(!on) as usize].get(d.itemID as usize).cloned())
    else {
        return;
    };
    let r = d.rcItem;
    let c = ui.c;
    let s = |v| ui.s(v);
    buffer(d.hDC, r, |dc| {
        let focused = d.itemState & ODS_FOCUS != 0;
        let bg = if focused { c.hover } else { c.panel };
        fill(dc, r, c.panel);
        if focused {
            round(dc, r, s(8), c.accent);
            round(dc, inset(r, s(2)), s(6), bg);
        } else if d.itemID != 0 {
            fill(
                dc,
                rect(r.left + s(54), r.top, r.right - s(68), s(1)),
                c.line,
            );
        }
        let cy = (r.top + r.bottom) / 2;
        if !row.icon.is_null() {
            unsafe {
                DrawIconEx(
                    dc,
                    r.left + s(13),
                    cy - s(14),
                    row.icon,
                    s(28),
                    s(28),
                    0,
                    null_mut(),
                    DI_NORMAL,
                );
            }
        } else {
            let tile = rect(r.left + s(15), cy - s(10), s(23), s(20));
            round(dc, tile, s(4), c.muted);
            round(dc, inset(tile, s(2)), s(3), bg);
            fill(dc, rect(tile.left, tile.top + s(6), s(23), s(2)), c.muted);
        }
        label(
            dc,
            RECT {
                left: r.left + s(54),
                right: r.right - s(68),
                ..r
            },
            ui.fonts[BODY],
            c.text,
            &row.label,
            DT_LEFT,
        );
        let x = r.right - s(52);
        round(
            dc,
            rect(x, cy - s(11), s(38), s(22)),
            s(11),
            if on { c.accent } else { c.track },
        );
        round(
            dc,
            rect(x + s(if on { 19 } else { 3 }), cy - s(8), s(16), s(16)),
            s(8),
            if on { c.ink } else { c.panel },
        );
    });
}

pub fn ask_on_open() {
    ASK.store(true, Ordering::Release);
}

pub fn recording() -> bool {
    UI.with_borrow(|u| u.recording)
}

fn stop_recording(h: HWND) {
    if recording() {
        UI.with_borrow_mut(|u| u.recording = false);
        record_label(h);
        caption(h, MESSAGE, "");
    }
}

fn record_label(h: HWND) {
    let key = UI.with_borrow(|u| u.custom);
    caption(
        h,
        RECORD,
        &key.map_or_else(
            || t("Choose keys", "Tuşları seç").to_owned(),
            |k| k.to_string(),
        ),
    );
}

fn edit_shortcut(h: HWND, initial: bool) {
    let active = shortcut::active();
    let custom = active.filter(|k| *k != RECOMMENDED);
    UI.with_borrow_mut(|u| u.custom = custom);
    let choice = if initial || active == Some(RECOMMENDED) {
        RECOMMEND
    } else if custom.is_some() {
        CUSTOM
    } else {
        NONE
    };
    unsafe {
        CheckRadioButton(h, RECOMMEND as _, NONE as _, choice as _);
    }
    caption(
        h,
        SAVE,
        if initial {
            t("Continue", "Devam et")
        } else {
            t("Save", "Kaydet")
        },
    );
    caption(
        h,
        MESSAGE,
        t(
            "You can change this later in Advanced options.",
            "Daha sonra Gelişmiş seçeneklerden değiştirebilirsin.",
        ),
    );
    if initial && let Err(message) = shortcut::check(UI.with_borrow(|u| u.tray), RECOMMENDED) {
        caption(h, MESSAGE, message);
    }
    record_label(h);
    switch(h, Page::Shortcut);
}

pub fn shortcut_page(tray: HWND) {
    show(tray);
    let h = UI.with_borrow(|u| u.hwnd);
    if !h.is_null() {
        edit_shortcut(h, false);
    }
}

fn record(h: HWND) {
    unsafe {
        CheckRadioButton(h, RECOMMEND as _, NONE as _, CUSTOM as _);
    }
    UI.with_borrow_mut(|u| u.recording = true);
    caption(h, RECORD, t("Press keys…", "Tuşlara bas…"));
    caption(
        h,
        MESSAGE,
        t(
            "Hold Ctrl or Alt and press a letter, digit or F1–F11. If nothing happens, the keys may already be in use.",
            "Ctrl veya Alt ile bir harfe, rakama ya da F1–F11’e bas. Bir şey olmazsa bu tuşlar kullanımda olabilir.",
        ),
    );
    focus(h, RECORD);
}

fn record_key(h: HWND, vk: u16) {
    if matches!(vk, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN) {
        return;
    }
    let tray = UI.with_borrow(|u| u.tray);
    match shortcut::capture(vk).and_then(|key| shortcut::check(tray, key).map(|_| key)) {
        Ok(key) => {
            UI.with_borrow_mut(|u| u.custom = Some(key));
            stop_recording(h);
            focus(h, SAVE);
        }
        Err(e) => {
            UI.with_borrow_mut(|u| u.custom = None);
            caption(h, MESSAGE, e);
        }
    }
}

fn command(h: HWND, id: usize) {
    match id {
        DETAILS => switch(
            h,
            if current() == Page::Apps {
                Page::Details
            } else {
                Page::Apps
            },
        ),
        MORE => tray::show_menu(UI.with_borrow(|u| u.tray), Some(child(h, MORE))),
        RECOMMEND | NONE => {
            stop_recording(h);
            let tray = UI.with_borrow(|u| u.tray);
            let notice = if id == RECOMMEND {
                shortcut::check(tray, RECOMMENDED).err()
            } else {
                None
            };
            caption(h, MESSAGE, notice.unwrap_or(""));
        }
        CUSTOM | RECORD => record(h),
        SAVE => {
            stop_recording(h);
            let key = if checked(child(h, RECOMMEND)) {
                Some(RECOMMENDED)
            } else if checked(child(h, CUSTOM)) {
                let Some(k) = UI.with_borrow(|u| u.custom) else {
                    return record(h);
                };
                Some(k)
            } else {
                None
            };
            match shortcut::change(UI.with_borrow(|u| u.tray), key, true) {
                Ok(()) => switch(h, Page::Apps),
                Err(e) => caption(h, MESSAGE, e),
            }
        }
        SETUP => apply(h, || tray::pair("warp".into())),
        PAIR => {
            let code = text_of(child(h, CODE)).trim().to_owned();
            if code.parse::<sideroute_proto::PairingCode>().is_err() {
                caption(
                    h,
                    INFO,
                    t(
                        "Paste the complete code, including the sr1: prefix.",
                        "sr1: ile başlayan kodun tamamını yapıştır.",
                    ),
                );
                focus(h, CODE);
                unsafe {
                    SendMessageW(child(h, CODE), EM_SETSEL, 0, -1);
                }
            } else {
                switch(h, Page::Apps);
                apply(h, move || tray::pair(code));
            }
        }
        1 => {
            let focused = unsafe { GetDlgCtrlID(GetFocus()) } as usize;
            if current() == Page::Shortcut && !matches!(focused, DETAILS | RECORD) {
                command(h, SAVE);
            } else if focused == CODE {
                command(h, PAIR);
            } else if matches!(focused, DETAILS | MORE | SETUP | PAIR | RECORD) {
                command(h, focused);
            }
        }
        2 if current() != Page::Apps => switch(h, Page::Apps),
        2 if !text_of(child(h, SEARCH)).is_empty() => caption(h, SEARCH, ""),
        2 => unsafe {
            PostMessageW(h, WM_CLOSE, 0, 0);
        },
        _ => {}
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp & 0xffff == 0 => {
            stop_recording(h);
            unsafe { DefWindowProcW(h, msg, wp, lp) }
        }
        WM_CLOSE => {
            stop_recording(h);
            unsafe {
                DestroyWindow(h);
            }
            0
        }
        WM_NCDESTROY => {
            release();
            unsafe { DefWindowProcW(h, msg, wp, lp) }
        }
        WM_DESTROY => {
            UI.with_borrow_mut(|u| *u = Window::default());
            0
        }
        WM_TIMER | FINISHED => {
            refresh(h);
            0
        }
        WM_COMMAND => {
            let id = wp & 0xffff;
            match (id, (wp >> 16) as u32) {
                (SEARCH, EN_CHANGE) => {
                    unsafe {
                        InvalidateRect(child(h, SEARCH), null(), 1);
                    }
                    refresh(h);
                }
                (RECORD, BN_KILLFOCUS) => stop_recording(h),
                (_, 0) => command(h, id),
                _ => {}
            }
            0
        }
        WM_DRAWITEM => {
            draw(unsafe { &*(lp as *const DRAWITEMSTRUCT) });
            1
        }
        WM_CTLCOLORSTATIC if unsafe { GetDlgCtrlID(lp as HWND) } == HINT as i32 => {
            style().control_color(WM_CTLCOLOREDIT, wp, lp)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            style().control_color(msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            buffer(dc, client(h), |dc| paint(h, dc));
            EndPaint(h, &ps);
            0
        },
        WM_DPICHANGED | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE
            if !child(h, BRAND).is_null() =>
        {
            let r = (msg == WM_DPICHANGED).then(|| unsafe { *(lp as *const RECT) });
            configure(
                h,
                if r.is_some() {
                    (wp & 0xffff) as _
                } else {
                    style().dpi
                },
                HEIGHT,
                r,
            );
            layout(h);
            0
        }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

// Selection alone (including arrow keys) never changes a route.
pub fn dialog(msg: &MSG) -> bool {
    let h = UI.with_borrow(|u| u.hwnd);
    if h.is_null() || unsafe { IsWindowVisible(h) } == 0 {
        return false;
    }
    if msg.message == WM_KEYDOWN && msg.wParam == 27 {
        command(h, 2);
        return true;
    }
    if current() == Page::Shortcut
        && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
        && !matches!(msg.wParam, 9 | 13 | 32 | 37..=40)
    {
        if recording()
            && msg.hwnd == child(h, RECORD)
            && msg.hwnd == unsafe { GetFocus() }
            && msg.lParam & (1 << 30) == 0
        {
            record_key(h, msg.wParam as u16);
        }
        return true;
    }
    if msg.message == WM_KEYDOWN
        && msg.wParam == b'F' as usize
        && unsafe { GetKeyState(VK_CONTROL as _) } < 0
    {
        if current() != Page::Apps {
            switch(h, Page::Apps);
        }
        focus(h, SEARCH);
        unsafe {
            SendMessageW(child(h, SEARCH), EM_SETSEL, 0, -1);
        }
        return true;
    }
    for id in [SAVED, RUNNING] {
        if msg.hwnd == child(h, id) {
            if msg.message == WM_KEYDOWN && matches!(msg.wParam, 13 | 32) {
                if msg.lParam & (1 << 30) == 0 {
                    activate(h, id);
                }
                return true;
            }
            if msg.message == WM_LBUTTONUP {
                let hit = unsafe { SendMessageW(msg.hwnd, LB_ITEMFROMPOINT, 0, msg.lParam) };
                let mut item = RECT::default();
                unsafe {
                    DispatchMessageW(msg);
                }
                let y = (msg.lParam >> 16) as i16 as i32;
                if hit >> 16 == 0
                    && hit == unsafe { SendMessageW(msg.hwnd, LB_GETCURSEL, 0, 0) }
                    && unsafe {
                        SendMessageW(
                            msg.hwnd,
                            LB_GETITEMRECT,
                            hit as _,
                            (&mut item as *mut RECT) as _,
                        )
                    } != -1
                    && (item.top..item.bottom).contains(&y)
                {
                    activate(h, id);
                }
                return true;
            }
        }
    }
    unsafe { IsDialogMessageW(h, msg) != 0 }
}

pub fn show(tray: HWND) {
    let mut h = UI.with_borrow(|u| u.hwnd);
    if h.is_null() {
        h = match create("SideroutePrograms", "Sideroute", Some(proc), HEIGHT) {
            Ok(h) => h,
            Err(e) => {
                tray::notify("Sideroute", &e, true);
                return;
            }
        };
        UI.with_borrow_mut(|u| {
            u.hwnd = h;
            u.tray = tray;
        });
        build(h);
        layout(h);
    }
    if ASK.swap(false, Ordering::AcqRel) {
        // Closing the optional step leaves the shortcut disabled.
        if let Err(message) = shortcut::change(tray, None, true) {
            tray::notify(shortcut::title(), message, true);
        }
        edit_shortcut(h, true);
    }
    refresh(h);
    unsafe {
        ShowWindow(h, SW_RESTORE);
        SetForegroundWindow(h);
        SetTimer(h, 1, 1000, None);
    }
}
pub fn pair(tray: HWND) {
    show(tray);
    let h = UI.with_borrow(|u| u.hwnd);
    if !h.is_null() {
        switch(h, Page::Pair);
    }
}
