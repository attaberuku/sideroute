//! Notification-area app: keeps the tunnel and the SOCKS5 server running, shows the state in the
//! icon and its tooltip, offers a menu and the chosen hotkey (routes the program of the
//! active window through the tunnel, or back).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Instant, Duration, SystemTime};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use crate::shortcut;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    ShellExecuteW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, HICON, IDI_APPLICATION, LoadIconW, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_SHOWNORMAL,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_COMMAND,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMECRITICAL, PBT_APMRESUMESUSPEND, WM_POWERBROADCAST, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use crate::i18n::{t, t1};
use crate::socks::{self, Egress};
use crate::wg::Tunnel;
use crate::{app, diag, log, procs, state};

pub const CLASS: &str = "SiderouteTray";
const WM_TRAY: u32 = WM_APP + 1;
/// Posted by the command line only after successful pairing.
pub const WM_RELOAD: u32 = WM_APP + 2;
const WM_BALLOON: u32 = WM_APP + 3;
const WM_PRESENT: u32 = WM_APP + 5;
const WM_REFRESH: u32 = WM_APP + 4;

const ID_OPEN: usize = 8;
const ID_PAIR: usize = 9;
const ID_PAIR_CLIPBOARD: usize = 10;
const ID_WARP: usize = 11;
const ID_OFF: usize = 12;
const ID_QUIT: usize = 13;
const ID_REPORT: usize = 14;
const ID_UPDATE: usize = 15;
const ID_SHORTCUT: usize = 16;
const ID_APP: usize = 100; // index in the exact menu snapshot

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Health {
    Connecting,
    Connected,
    /// tunnel configured but no recent handshake
    NoAnswer,
    NotPaired,
    Error,
}

struct Shared {
    tunnel: Mutex<Option<Tunnel>>,
    egress: Egress,
    health: Mutex<(Health, String)>,
    hwnd: AtomicPtr<core::ffi::c_void>,
    menu_windows: Mutex<Vec<String>>,
    taskbar_created: u32,
}

const START: u8 = 1;
const PAIR: u8 = 2;
const RESUME: u8 = 4;
const CLI_PAIR: u8 = 8;
// Requests can arrive together or during a handshake. Consume them in one
// operation without losing the reason for any of them.
static RECONNECT: AtomicU8 = AtomicU8::new(START);
static QUITTING: AtomicBool = AtomicBool::new(false);
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

fn shared() -> &'static Arc<Shared> {
    SHARED.get().expect("tray not initialised")
}

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = OsStr::new(s).encode_wide().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

fn via() -> String {
    if state::load_warp().is_some() {
        "Cloudflare WARP".into()
    } else {
        state::load_config().map(|c| c.endpoint).unwrap_or_default()
    }
}

/// Icon and tooltip text for the current state.
fn look() -> (HICON, String) {
    let (health, detail) = shared().health.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let apps = state::apps();
    let line1 = match health {
        Health::Connecting => t("Sideroute: connecting...", "Sideroute: bağlanıyor...").to_string(),
        Health::Connected => t1("Sideroute: connected via {}", "Sideroute: {} üzerinden bağlı", &via()),
        Health::NoAnswer => t1("Sideroute: no answer from {}", "Sideroute: {} yanıt vermiyor", &via()),
        Health::NotPaired => t("Sideroute: not set up", "Sideroute: kurulmadı").to_string(),
        Health::Error => format!("Sideroute: {detail}"),
    };
    let line2 = if apps.is_empty() {
        t("No apps in the tunnel", "Tünelde uygulama yok").to_string()
    } else {
        t1("In the tunnel: {}", "Tünelde: {}", &apps.len().to_string())
    };
    // icon resources (windows/app.rc): 2 idle, 3 apps tunneled, 4 problem
    let i = match health {
        Health::Connected if !apps.is_empty() => 1,
        Health::NoAnswer | Health::Error => 2,
        _ => 0,
    };
    (tray_icons()[i] as HICON, format!("{line1}\n{line2}"))
}

/// The three tray icons at the notification area's size, loaded once.
fn tray_icons() -> &'static [usize; 3] {
    static ICONS: OnceLock<[usize; 3]> = OnceLock::new();
    ICONS.get_or_init(|| {
        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        [2u16, 3, 4].map(|id| {
            let mut icon: HICON = std::ptr::null_mut();
            unsafe { LoadIconMetric(hinst, id as usize as *const u16, LIM_SMALL, &mut icon) };
            if icon.is_null() {
                icon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
            }
            icon as usize
        })
    })
}

fn update_icon(hwnd: HWND, add: bool) {
    let (icon, tip) = look();
    let mut d = icon_data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = icon;
    copy_wide(&mut d.szTip, &tip);
    unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &d) };
}

/// Asks the UI thread to redraw the icon and tooltip.
fn refresh() {
    if let Some(s) = SHARED.get() {
        unsafe { PostMessageW(s.hwnd.load(Ordering::SeqCst), WM_REFRESH, 0, 0) };
    }
}

fn set_health(h: Health, detail: &str) {
    *shared().health.lock().unwrap_or_else(|p| p.into_inner()) = (h, detail.to_string());
    refresh();
}

/// Shows a notification (from any thread).
pub fn notify(title: &str, text: &str, error: bool) {
    let Some(s) = SHARED.get() else { return };
    let hwnd = s.hwnd.load(Ordering::SeqCst);
    let boxed = Box::new((title.to_string(), text.to_string(), error));
    unsafe { PostMessageW(hwnd, WM_BALLOON, 0, Box::into_raw(boxed) as LPARAM) };
}

fn balloon(hwnd: HWND, title: &str, text: &str, error: bool) {
    let mut d = icon_data(hwnd);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = if error { NIIF_ERROR } else { NIIF_INFO };
    copy_wide(&mut d.szInfoTitle, title);
    copy_wide(&mut d.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

fn handshake_age(t: &Tunnel) -> Option<u64> {
    t.stats().last_handshake.map(|h| SystemTime::now().duration_since(h).map(|d| d.as_secs()).unwrap_or(0))
}

/// Brings the tunnel up from the saved configuration and re-applies the program list.
fn connect() {
    let s = shared();
    set_health(Health::Connecting, "");
    *s.egress.write().unwrap_or_else(|p| p.into_inner()) = None;
    *s.tunnel.lock().unwrap_or_else(|p| p.into_inner()) = None; // drops (removes) the old adapter
    let mut cfg = match state::load_config() {
        Ok(c) => c,
        Err(e) => {
            log::log(&format!("configuration: {e}"));
            set_health(Health::NotPaired, "");
            notify(
                "Sideroute",
                t("Open Sideroute. Choose WARP or pair with your server in Advanced options.",
                  "Sideroute’u aç. Gelişmiş seçeneklerden WARP’ı seç veya sunucunla eşleştir."),
                false,
            );
            return;
        }
    };
    log::log("tunnel: starting");
    let result = state::private_key().and_then(|key| {
        let mut t = Tunnel::up(&cfg, &key)?;
        log::log(&format!("tunnel: adapter up (index {})", t.index));
        let wait = |t: &Tunnel| (0..30).take_while(|_| !QUITTING.load(Ordering::Acquire)).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            t.stats().last_handshake.is_some()
        });
        let mut ok = wait(&t);
        // WARP answers on several ports; some networks block the first one
        if !ok {
            if let Some(w) = state::load_warp() {
                let host = cfg.endpoint.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
                let current = cfg.endpoint.clone();
                for p in w.ports.iter().filter(|p| format!("{host}:{p}") != current).take(5) {
                    if QUITTING.load(Ordering::Acquire) { break; }
                    log::log(&format!("tunnel: no handshake, trying port {p}"));
                    cfg.endpoint = format!("{host}:{p}");
                    t.configure(&cfg, &key)?;
                    if wait(&t) {
                        ok = true;
                        if let Ok(_lock) = state::lock() {
                            if state::load_config().is_ok_and(|c| c.endpoint == current && c.server_public_key == cfg.server_public_key) {
                                let _ = state::save_config(&cfg, Some(&w));
                            }
                        }
                        break;
                    }
                }
            }
        }
        *s.egress.write().unwrap_or_else(|p| p.into_inner()) = Some((t.address, t.index));
        *s.tunnel.lock().unwrap_or_else(|p| p.into_inner()) = Some(t);
        Ok(ok)
    });
    match result {
        Ok(true) => {
            log::log("tunnel: handshake ok");
            set_health(Health::Connected, "");
        }
        Ok(false) => {
            log::log("tunnel: no handshake on any port");
            set_health(Health::NoAnswer, "");
            notify(
                "Sideroute",
                &t1("{} does not answer. Check your connection. Sideroute will retry.",
                    "{} yanıt vermiyor. Bağlantını kontrol et. Sideroute tekrar deneyecek.", &via()),
                true,
            );
        }
        Err(e) => {
            log::log(&format!("tunnel: error: {e}"));
            set_health(Health::Error, &e);
            notify(t("Sideroute: tunnel error", "Sideroute: tünel hatası"),
                   t("Check your network and close other VPNs. Retrying automatically. See Troubleshooting report for details.",
                     "Ağını kontrol et ve diğer VPN’leri kapat. Otomatik tekrar denenecek. Ayrıntılar için Sorun giderme raporunu aç."), true);
        }
    }
    refresh();
}

/// Query the routing table without opening a wildcard UDP socket.
fn network() -> Option<(u32, u32)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetBestInterface, GetBestRoute2};
    let ip = [192, 0, 2, 1];
    let dest = crate::wg::sockaddr_v4(ip.into(), 0);
    let mut index = 0;
    let mut route = Default::default();
    let mut source = Default::default();
    unsafe {
        if GetBestInterface(u32::from_ne_bytes(ip), &mut index) != 0 ||
            GetBestRoute2(std::ptr::null(), index, std::ptr::null(), &dest, 0, &mut route, &mut source) != 0 {
            return None;
        }
        Some((index, source.Ipv4.sin_addr.S_un.S_addr))
    }
}

/// The only worker allowed to replace the adapter. Restore filtering before
/// waiting for a handshake. Reconnects never tear down a healthy redirector.
fn monitor() {
    use crate::network::{Change, Network};
    let mut upstream = Network::default();
    let mut retry = Instant::now();
    let mut routing_error = String::new();
    let mut initial = true;
    let mut announced = false;
    while !QUITTING.load(Ordering::Acquire) {
        let result = if initial { app::restore() } else { app::reconcile() };
        initial = false;
        if let Err(e) = result {
            if routing_error != e {
                log::log(&format!("redirect: {e}"));
                notify(t("Cannot route apps", "Uygulamalar yönlendirilemiyor"), &e, true);
                routing_error = e;
            }
        } else {
            routing_error.clear();
        }
        let s = shared();
        let (index, age) = {
            let tunnel = s.tunnel.lock().unwrap_or_else(|p| p.into_inner());
            (tunnel.as_ref().map(|t| t.index), tunnel.as_ref().and_then(handshake_age))
        };
        let change = upstream.observe(network(), index);
        match change {
            Change::Lost => log::log("network: unavailable"),
            Change::Returned => log::log("network: returned"),
            Change::Interface => log::log("network: interface changed"),
            Change::Source => log::log("network: source changed"),
            Change::None => (),
        }
        let stale = age.is_none_or(|a| a > 200);
        if QUITTING.load(Ordering::Acquire) { break; }
        let requested = RECONNECT.swap(0, Ordering::AcqRel);
        let changed = change.reconnect(stale);
        if requested != 0 || changed ||
            (stale && Instant::now() >= retry && state::load_config().is_ok()) {
            if requested & START != 0 { log::log("connect reason: startup"); }
            if requested & PAIR != 0 { log::log("connect reason: pairing (tray)"); }
            if requested & CLI_PAIR != 0 { log::log("connect reason: pairing (command line)"); }
            if requested & RESUME != 0 { log::log("connect reason: resume"); }
            if changed && change != Change::Returned { log::log("connect reason: network change"); }
            if requested == 0 && (!changed || change == Change::Returned) { log::log("connect reason: stale handshake"); }
            connect();
            retry = Instant::now() + Duration::from_secs(30);
        } else if stale {
            if s.health.lock().unwrap_or_else(|p| p.into_inner()).0 == Health::Connected {
                set_health(Health::NoAnswer, "");
            }
        } else {
            if routing_error.is_empty() { set_health(Health::Connected, ""); }
        }
        if !routing_error.is_empty() { set_health(Health::Error, &routing_error); }
        if !announced && health() == Health::Connected && RECONNECT.load(Ordering::Acquire) == 0 {
            crate::setup::signal_ready();
            announced = true;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn spawn(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(f);
}

pub(crate) fn toggle(exe: String) {
    match app::toggle(&exe) {
        Ok(true) => log::log("App selected"),
        Ok(false) => log::log("App deselected"),
        Err(e) => notify("Sideroute", &e, true),
    }
    refresh();
}

fn clipboard_text(hwnd: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut out = None;
        if !h.is_null() {
            let p = GlobalLock(h as _) as *const u16;
            if !p.is_null() {
                let mut len = 0;
                let max = (GlobalSize(h as _) / 2).min(4096);
                while len < max && *p.add(len) != 0 {
                    len += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                GlobalUnlock(h as _);
            }
        }
        CloseClipboard();
        out
    }
}

pub(crate) fn pair(code: String) {
    match app::pair(&code) {
        Ok(msg) => {
            log::log("pairing saved");
            notify("Sideroute", &msg, false);
            RECONNECT.fetch_or(PAIR, Ordering::Release);
        }
        Err(e) => {
            log::log(&format!("pairing failed: {e}"));
            notify(t("Sideroute: pairing failed", "Sideroute: eşleştirme başarısız"),
                   t("Check your connection and try again. For your own server, copy a new pairing code.",
                     "Bağlantını kontrol edip tekrar dene. Kendi sunucun için yeni bir eşleştirme kodu kopyala."), true);
        }
    }
}

/// Writes the troubleshooting report next to the log and opens it in Notepad.
fn open_report() {
    notify("Sideroute", t("Preparing the report (takes a few seconds)...", "Rapor hazırlanıyor (birkaç saniye sürer)..."), false);
    let text = diag::report(true);
    let path = state::dir().join("report.txt");
    if std::fs::write(&path, text.replace('\n', "\r\n")).is_ok() {
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(&crate::setup::system32("notepad.exe")).as_ptr(), wide(&path.to_string_lossy()).as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
        };
    }
}

pub(crate) fn show_menu(hwnd: HWND, anchor: Option<HWND>) {
    let s = shared();
    let [tunneled, running] = crate::programs::lists();
    let mut windows = Vec::new();
    let (_, tip) = look();
    let mut status = tip.lines().next().unwrap_or("").to_string();
    if let Some(tn) = s.tunnel.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let st = tn.stats();
        status.push_str(&format!("  (\u{2193} {:.1} MB  \u{2191} {:.1} MB)", st.rx as f64 / 1e6, st.tx as f64 / 1e6));
    }
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(&status).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if anchor.is_none() {
            AppendMenuW(menu, MF_STRING, ID_OPEN, wide(t("Open Sideroute", "Sideroute’u aç")).as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let total = tunneled.len() + running.len();
            let mut running = running;
            running.sort_by_cached_key(|a| a.label.to_lowercase());
            for (selected, rows) in [(true, &tunneled), (false, &running)] {
                if rows.is_empty() || windows.len() >= 12 { continue; }
                let heading = if selected { t("Using Sideroute", "Sideroute kullananlar") }
                    else { crate::window::running_title(!tunneled.is_empty()) };
                AppendMenuW(menu, MF_GRAYED, 0, wide(heading).as_ptr());
                for row in rows.iter().take(12 - windows.len()) {
                    let flags = if selected { MF_CHECKED } else { MF_STRING };
                    let mut name: String = row.label.chars().take(48).collect();
                    if name.len() < row.label.len() { name.push('…'); }
                    AppendMenuW(menu, flags, ID_APP + windows.len(), wide(&name.replace('&', "&&")).as_ptr());
                    windows.push(row.exe.clone());
                }
            }
            if total == 0 {
                AppendMenuW(menu, MF_GRAYED, 0, wide(t("Open an app to see it here.", "Açtığın uygulamalar burada görünür.")).as_ptr());
            } else if total > windows.len() {
                AppendMenuW(menu, MF_STRING, ID_OPEN, wide(t("All apps…", "Tüm uygulamalar…")).as_ptr());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        }
        let root = menu;
        let menu = if anchor.is_none() {
            let sub = CreatePopupMenu();
            AppendMenuW(root, MF_POPUP, sub as usize, wide(t("Advanced options", "Gelişmiş seçenekler")).as_ptr());
            sub
        } else { root };
        let binding = shortcut::active().map(|k| format!("{}   {k}", shortcut::title()))
            .unwrap_or_else(|| format!("{}…", shortcut::title()));
        AppendMenuW(menu, MF_STRING, ID_SHORTCUT, wide(&binding).as_ptr());
        if anchor.is_some() {
            AppendMenuW(menu, MF_STRING, ID_PAIR, wide(t("Pair with my server…", "Sunucumla eşleştir…")).as_ptr());
        } else {
            AppendMenuW(menu, MF_STRING, ID_PAIR_CLIPBOARD, wide(t("Pair with my server (code from clipboard)", "Sunucumla eşleştir (panodaki kodla)")).as_ptr());
        }
        AppendMenuW(menu, MF_STRING, ID_WARP, wide(t("Use Cloudflare WARP", "Cloudflare WARP kullan")).as_ptr());
        AppendMenuW(menu, MF_STRING, ID_OFF, wide(t("Route all apps directly", "Tüm uygulamaları doğrudan bağla")).as_ptr());
        AppendMenuW(menu, MF_STRING, ID_REPORT, wide(t("Troubleshooting report", "Sorun giderme raporu")).as_ptr());
        AppendMenuW(menu, MF_STRING, ID_UPDATE, wide(t("Check for updates", "Güncellemeleri denetle")).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, ID_QUIT, wide(t("Quit (apps connect directly)", "Çık (uygulamalar doğrudan bağlanır)")).as_ptr());
        *s.menu_windows.lock().unwrap_or_else(|p| p.into_inner()) = windows;

        let mut pt = POINT { x: 0, y: 0 };
        if let Some(button) = anchor {
            let mut r = windows_sys::Win32::Foundation::RECT::default();
            windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(button, &mut r);
            pt.x = r.left;
            pt.y = r.top;
        } else {
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
        } // otherwise the menu does not close when clicking elsewhere
        TrackPopupMenu(root, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(root);
    }
}

fn command(hwnd: HWND, id: usize) {
    match id {
        ID_OPEN => crate::window::show(hwnd),
        ID_SHORTCUT => crate::window::shortcut_page(hwnd),
        ID_PAIR => crate::window::pair(hwnd),
        ID_PAIR_CLIPBOARD => match clipboard_text(hwnd).filter(|c| c.trim().to_lowercase().starts_with("sr1:")) {
            Some(code) => spawn(move || pair(code)),
            None => notify(
                "Sideroute",
                t("Copy the pairing code (sr1:...) shown by your server first, then choose this again.",
                  "Önce sunucunun gösterdiği eşleştirme kodunu (sr1:...) kopyala, sonra bunu tekrar seç."),
                true,
            ),
        },
        ID_WARP => spawn(|| pair("warp".into())),
        ID_OFF => spawn(|| {
            match app::off() {
                Ok(()) => notify(t("Selections cleared", "Seçimler temizlendi"), t("All apps connect directly.", "Tüm uygulamalar doğrudan bağlanıyor."), false),
                Err(e) => notify("Sideroute", &e, true),
            }
            refresh();
        }),
        ID_REPORT => spawn(open_report),
        ID_UPDATE => spawn(crate::update::check),
        ID_QUIT => {
            QUITTING.store(true, Ordering::Release);
            if let Err(e) = app::off_keep_list() {
                notify("Sideroute", &e, true);
            }
            unsafe { DestroyWindow(hwnd) };
        }
        i if i >= ID_APP => {
            let list = shared().menu_windows.lock().unwrap_or_else(|p| p.into_inner()).clone();
            if let Some(a) = list.get(i - ID_APP).cloned() {
                spawn(move || toggle(a));
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (lp & 0xffff) as u32;
            if matches!(ev, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                show_menu(hwnd, None);
            }
            0
        }
        WM_HOTKEY if shortcut::matches(wp) && !crate::window::recording() => {
            match procs::foreground_app() {
                Some(exe) => spawn(move || toggle(exe)),
                None => notify("Sideroute", t("No app window is active.", "Etkin bir uygulama penceresi yok."), true),
            }
            0
        }
        WM_POWERBROADCAST if matches!(wp as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMECRITICAL | PBT_APMRESUMESUSPEND) => {
            RECONNECT.fetch_or(RESUME, Ordering::Release);
            1
        }
        WM_RELOAD => {
            RECONNECT.fetch_or(CLI_PAIR, Ordering::Release);
            0
        }
        WM_PRESENT => {
            crate::window::show(hwnd);
            0
        }
        WM_REFRESH => {
            update_icon(hwnd, false);
            0
        }
        WM_BALLOON => {
            let b = unsafe { Box::from_raw(lp as *mut (String, String, bool)) };
            balloon(hwnd, &b.0, &b.1, b.2);
            0
        }
        WM_COMMAND => {
            command(hwnd, wp & 0xffff);
            0
        }
        WM_DESTROY => {
            let d = icon_data(hwnd);
            unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
            unsafe { PostQuitMessage(0) };
            0
        }
        m if m == shared().taskbar_created => {
            update_icon(hwnd, true); // Explorer restarted
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn present() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, AllowSetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let hwnd = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
        if hwnd.is_null() { return false; }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        AllowSetForegroundWindow(pid);
        PostMessageW(hwnd, WM_PRESENT, 0, 0) != 0
    }
}

pub fn wait_present() -> Result<(), String> {
    for _ in 0..80 {
        if present() { return Ok(()); }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(t("Could not open Sideroute. Try again from Start.", "Sideroute açılamadı. Başlat menüsünden tekrar dene.").into())
}

pub(crate) fn health() -> Health {
    shared().health.lock().unwrap_or_else(|p| p.into_inner()).0
}

pub fn run(open: bool) -> Result<(), String> {
    let mutex_name = wide("Global\\SiderouteTray");
    // Deliberately hold this handle until process exit, across all sessions.
    let instance = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    if instance.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return if open { wait_present() } else { Ok(()) };
    }
    log::init();
    log::log(&format!("Sideroute {} starting", env!("CARGO_PKG_VERSION")));
    let egress: Egress = Arc::new(RwLock::new(None));
    socks::start(state::SOCKS_PORT, egress.clone()).map_err(|e| format!("SOCKS5 port {}: {e}", state::SOCKS_PORT))?;
    let taskbar_created = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    let _ = SHARED.set(Arc::new(Shared {
        tunnel: Mutex::new(None),
        egress,
        health: Mutex::new((Health::Connecting, String::new())),
        hwnd: AtomicPtr::new(std::ptr::null_mut()),
        menu_windows: Mutex::new(Vec::new()),
        taskbar_created,
    }));

    let class = wide(CLASS);
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = Some(wndproc);
    wc.hInstance = hinst;
    wc.lpszClassName = class.as_ptr();
    unsafe { RegisterClassW(&wc) };
    let hwnd = unsafe {
        CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null())
    };
    if hwnd.is_null() {
        return Err("cannot create the tray window".into());
    }
    shared().hwnd.store(hwnd, Ordering::SeqCst);
    // Allow only this parameterless activation request across the UAC boundary.
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, MSGFLT_ALLOW};
        ChangeWindowMessageFilterEx(hwnd, WM_PRESENT, MSGFLT_ALLOW, std::ptr::null_mut());
    }
    update_icon(hwnd, true);
    match shortcut::start(hwnd) {
        Ok(true) => crate::window::ask_on_open(),
        Ok(false) => {}
        Err(message) => notify(shortcut::title(), message, true),
    }
    if open { crate::window::show(hwnd); }
    spawn(monitor);
    spawn(|| {
        let dpi = procs::dpi_tools();
        if !dpi.is_empty() {
            log::log(&format!("{} is running", dpi.join(", ")));
            notify(
                "Sideroute",
                &t1("{} is running. It alters network traffic and breaks connections through the tunnel; close it while you use Sideroute.",
                    "{} çalışıyor. Ağ trafiğini değiştirdiği için tünelden geçen bağlantıları bozar; Sideroute kullanırken kapat.",
                    &dpi.join(", ")),
                true,
            );
        }
    });

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            if crate::window::dialog(&msg) { continue; }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    QUITTING.store(true, Ordering::Release);
    log::log("Sideroute quitting");
    *shared().egress.write().unwrap_or_else(|p| p.into_inner()) = None;
    *shared().tunnel.lock().unwrap_or_else(|p| p.into_inner()) = None;
    Ok(())
}
