//! One native wizard for setup, upgrades and removal. All work happens off the UI thread.
use crate::{
    i18n::t,
    setup::{self, Options, Pairing},
    state, tray,
    ui::*,
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Controls::{
            EM_SETSEL, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
            PBM_SETPOS, PBM_SETRANGE32,
        },
        Input::KeyboardAndMouse::{EnableWindow, GetFocus},
        WindowsAndMessaging::*,
    },
};

const HEIGHT: i32 = 408;
const STEP: u32 = WM_APP + 10;
const DONE: u32 = WM_APP + 11;
const BRAND: usize = 10;
const BANNER: usize = 11;
const SUMMARY: usize = 12;
const NOTE: usize = 13;
const KEEP: usize = 14;
const WARP: usize = 15;
const SERVER: usize = 16;
const CODE: usize = 17;
const AUTO: usize = 18;
const PURGE: usize = 19;
const PROGRESS: usize = 20;
const ERROR: usize = 21;
const OPTIONS: usize = 22;
const BACK: usize = 23;
const CANCEL: usize = 24;
const PRIMARY: usize = 25;
const REMOVE: usize = 26;

#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Welcome,
    Options,
    Progress,
    Error,
    Success,
}
#[derive(Default, Clone, Copy)]
struct Wizard {
    page: Page,
    paired: bool,
    upgrade: bool,
    remove: bool,
}
thread_local! {static STATE:Cell<Wizard>=Cell::default();}
fn state() -> Wizard {
    STATE.with(Cell::get)
}

fn build(h: HWND, w: Wizard) {
    add(h, BRAND, "STATIC", "Sideroute", 0, HEADING, Some(Face::Brand));
    add(h, BANNER, "STATIC", "", 0, LARGE, Some(Face::SetupBanner));
    add(h, SUMMARY, "STATIC", "", 0x80, STRONG, None); // SS_NOPREFIX
    add(h, NOTE, "STATIC", "", 0x80, BODY, None);
    let radio = |id, text, first| {
        add(
            h,
            id,
            "BUTTON",
            text,
            BS_AUTORADIOBUTTON as u32 | if first { WS_TABSTOP | WS_GROUP } else { 0 },
            BODY,
            Some(Face::Radio),
        )
    };
    if w.paired {
        radio(KEEP, t("Keep my current connection", "Mevcut bağlantımı koru"), true);
    }
    radio(
        WARP,
        t("Cloudflare WARP (free)", "Cloudflare WARP (ücretsiz)"),
        !w.paired,
    );
    radio(
        SERVER,
        t("My server · pairing code", "Kendi sunucum · eşleştirme kodu"),
        false,
    );
    edit(h, CODE, t("Pairing code", "Eşleştirme kodu"), true);
    let check = |id, text| {
        add(
            h,
            id,
            "BUTTON",
            text,
            BS_AUTOCHECKBOX as u32 | WS_TABSTOP | WS_GROUP,
            BODY,
            Some(Face::Check),
        )
    };
    check(
        AUTO,
        t("Start Sideroute when I sign in", "Oturum açtığımda Sideroute’u başlat"),
    );
    check(
        PURGE,
        t(
            "Also delete my pairing and keys",
            "Eşleştirmemi ve anahtarlarımı da sil",
        ),
    );
    let progress = add(
        h,
        PROGRESS,
        "msctls_progress32",
        t("Progress", "İlerleme"),
        0,
        BODY,
        Some(Face::Progress),
    );
    add(
        h,
        ERROR,
        "EDIT",
        "",
        WS_VSCROLL | WS_TABSTOP | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        SMALL,
        None,
    );
    button(h, OPTIONS, t("Advanced options", "Gelişmiş seçenekler"), Face::Options);
    button(h, BACK, t("Back", "Geri"), Face::Secondary);
    button(h, CANCEL, t("Cancel", "İptal"), Face::Secondary);
    button(h, PRIMARY, "", Face::Primary);
    button(h, REMOVE, t("Remove", "Kaldır"), Face::Danger);
    unsafe {
        SendMessageW(progress, PBM_SETRANGE32, 0, setup::STEPS as _);
        SendMessageW(child(h, if w.paired { KEEP } else { WARP }), BM_SETCHECK, 1, 0);
        SendMessageW(child(h, AUTO), BM_SETCHECK, 1, 0);
    }
}

fn layout(h: HWND) {
    let ui = style();
    let w = state();
    let page = w.page;
    let short = ui.height < 395 || (w.paired && page == Page::Options && ui.height < 430);
    let options = page == Page::Options;
    let welcome = page == Page::Welcome;
    let bottom = ui.height - if short { 46 } else { 60 };
    let brand = !short || !options;
    let header = if short { 48 } else { 68 };
    let band = if short { 70 } else { 104 };
    let start = if options {
        if short { 10 } else { header }
    } else {
        header + band + if short { 10 } else { 22 }
    };
    let at = |id, y, height| ui.place(h, id, M, y, INNER, height);
    at(BRAND, if short { 7 } else { 17 }, 34);
    at(BANNER, header, band);
    at(SUMMARY, start, if options { 24 } else { 42 });
    let mut y = start + if short { 26 } else { 34 };
    let row = if short { 30 } else { 37 };
    if w.paired {
        at(KEEP, y, row);
        y += row;
    }
    at(WARP, y, row);
    at(SERVER, y + row, row);
    y += 2 * row;
    ui.place(h, CODE, M + 17, y + 9, INNER - 34, 22);
    at(AUTO, y + 43, row);
    at(PURGE, bottom - 46, 38);
    at(PROGRESS, start + 50, 9);
    let note_y = start
        + if page == Page::Progress {
            78
        } else if options {
            y + row + 48 - start
        } else {
            46
        };
    at(
        NOTE,
        note_y,
        (bottom - note_y - if w.remove && welcome { 46 } else { 4 }).max(1),
    );
    ui.place(h, ERROR, M + 10, start + 52, INNER - 20, (bottom - start - 72).max(32));
    ui.place(h, OPTIONS, M - 4, bottom, 214, 38);
    ui.place(h, BACK, M, bottom, 104, 38);
    ui.place(h, CANCEL, WIDTH - M - 252, bottom, 100, 38);
    for id in [PRIMARY, REMOVE] {
        ui.place(h, id, WIDTH - M - 142, bottom, 142, 38);
    }
    let select = options || welcome;
    for (id, on) in [
        (BRAND, brand),
        (BANNER, !options),
        (SUMMARY, true),
        (NOTE, page != Page::Error),
        (KEEP, options && w.paired),
        (WARP, options),
        (SERVER, options),
        (CODE, options),
        (CODE + 100, options),
        (AUTO, options),
        (PURGE, welcome && w.remove),
        (PROGRESS, page == Page::Progress),
        (ERROR, page == Page::Error),
        (OPTIONS, welcome && !w.remove),
        (BACK, options || page == Page::Error),
        (CANCEL, select || page == Page::Error),
        (PRIMARY, page != Page::Progress && !(welcome && w.remove)),
        (REMOVE, welcome && w.remove),
    ] {
        show(h, id, on);
    }
    unsafe {
        EnableWindow(child(h, CODE), checked(child(h, SERVER)) as i32);
        InvalidateRect(h, null(), 1);
    }
}

fn page(h: HWND, next: Page, message: &str) {
    let w = Wizard { page: next, ..state() };
    STATE.with(|s| s.set(w));
    let keep = checked(child(h, KEEP));
    let own = checked(child(h, SERVER));
    let install = if w.upgrade {
        t("Update", "Güncelle")
    } else {
        t("Install", "Kur")
    };
    let setup_note = || {
        if crate::redirect::installed() {
            t("Setup uses the installed ProxiFyre. WARP terms apply if selected.",
              "Kurulu ProxiFyre kullanılır. WARP’ı seçersen kullanım koşulları geçerlidir.")
        } else {
            t("Setup downloads and installs ProxiFyre and its network filter driver.\r\nWARP terms apply if selected.",
              "ProxiFyre ve ağ filtresi sürücüsü indirilip kurulur.\r\nWARP’ı seçersen kullanım koşulları geçerlidir.")
        }
    };
    let (title, sub, summary, note, action) = match next {
        Page::Welcome if w.remove => (
            t("Remove Sideroute?", "Sideroute kaldırılsın mı?"),
            t("Apps will connect directly.", "Uygulamalar doğrudan bağlanacak."),
            t("Your app selections will be cleared.", "Uygulama seçimlerin silinecek."),
            t(
                "Keep your keys to use the same connection if you reinstall.",
                "Tekrar kurduğunda aynı bağlantıyı kullanmak için anahtarlarını saklayabilirsin.",
            ),
            "",
        ),
        Page::Welcome => (
            if w.upgrade {
                t("Update Sideroute", "Sideroute’u güncelle")
            } else {
                t("Welcome", "Hoş geldin")
            },
            t("A VPN for the apps you choose.", "Yalnızca seçtiğin uygulamalara VPN."),
            if keep && w.upgrade {
                t(
                    "Your connection and selected apps will stay the same.",
                    "Bağlantın ve seçtiğin uygulamalar korunacak.",
                )
            } else if keep {
                t("Use your saved connection.", "Kayıtlı bağlantını kullan.")
            } else if own {
                t("Connect using your server code.", "Sunucu kodunla bağlan.")
            } else {
                t(
                    "Use Cloudflare WARP for free. Choose your apps after setup.",
                    "Cloudflare WARP’ı ücretsiz kullan. Kurulumdan sonra uygulamalarını seç.",
                )
            },
            setup_note(),
            install,
        ),
        Page::Options => (
            "",
            "",
            t("Choose a connection", "Bağlantını seç"),
            setup_note(),
            install,
        ),
        Page::Progress => (
            if w.remove {
                t("Removing…", "Kaldırılıyor…")
            } else if w.upgrade {
                t("Updating…", "Güncelleniyor…")
            } else {
                t("Installing…", "Kuruluyor…")
            },
            t("Please keep this window open.", "Bu pencereyi açık tut."),
            if w.remove {
                t("Restoring direct connections…", "Doğrudan bağlantılar geri yükleniyor…")
            } else {
                t("Getting ready…", "Hazırlanıyor…")
            },
            "",
            "",
        ),
        Page::Success if w.remove => (
            t("Sideroute removed", "Sideroute kaldırıldı"),
            t("Apps now connect directly.", "Uygulamalar artık doğrudan bağlanıyor."),
            t(
                "ProxiFyre and Windows Packet Filter are still installed.",
                "ProxiFyre ve Windows Packet Filter hâlâ kurulu.",
            ),
            t(
                "If no other apps need them, remove them in Settings → Apps.",
                "Başka uygulamalar kullanmıyorsa bunları Ayarlar → Uygulamalar’dan kaldırabilirsin.",
            ),
            t("Close", "Kapat"),
        ),
        Page::Success => (
            t("Sideroute is ready", "Sideroute hazır"),
            t(
                "You can open it again from Start.",
                "Başlat menüsünden tekrar açabilirsin.",
            ),
            t(
                "Open an app, then turn on its switch in Sideroute.",
                "Bir uygulama aç, sonra Sideroute’ta o uygulamanın anahtarını aç.",
            ),
            message,
            t("Open Sideroute", "Sideroute’u aç"),
        ),
        Page::Error => (
            if w.remove {
                t("Couldn’t remove it", "Kaldırılamadı")
            } else {
                t("Setup paused", "Kurulum durdu")
            },
            t("You can try again.", "Tekrar deneyebilirsin."),
            if w.remove {
                t(
                    "Close any open Sideroute windows and try again.",
                    "Açık Sideroute pencerelerini kapatıp tekrar dene.",
                )
            } else {
                t(
                    "Check your connection. Go back to change your settings.",
                    "Bağlantını kontrol et. Ayarlarını değiştirmek için geri dön.",
                )
            },
            "",
            t("Try again", "Tekrar dene"),
        ),
    };
    caption(h, BANNER, &format!("{title}\n{sub}"));
    caption(h, SUMMARY, summary);
    caption(h, NOTE, note);
    caption(h, PRIMARY, action);
    caption(h, ERROR, if next == Page::Error { message } else { "" });
    layout(h);
    focus(
        h,
        match next {
            Page::Options => {
                if keep {
                    KEEP
                } else if own {
                    CODE
                } else {
                    WARP
                }
            }
            Page::Welcome if w.remove => CANCEL,
            Page::Progress => PROGRESS,
            _ => PRIMARY,
        },
    );
}

fn start(h: HWND) {
    let w = state();
    if w.page == Page::Progress {
        return;
    }
    let pairing = if checked(child(h, KEEP)) {
        Pairing::Keep
    } else if checked(child(h, SERVER)) {
        let code = text_of(child(h, CODE)).trim().to_owned();
        if code.parse::<sideroute_proto::PairingCode>().is_err() {
            page(h, Page::Options, "");
            caption(
                h,
                SUMMARY,
                t(
                    "Paste the complete code, including the sr1: prefix.",
                    "sr1: ile başlayan eşleştirme kodunun tamamını yapıştır.",
                ),
            );
            focus(h, CODE);
            unsafe {
                SendMessageW(child(h, CODE), EM_SETSEL, 0, -1);
            }
            return;
        }
        Pairing::Code(code)
    } else {
        Pairing::Warp
    };
    let opts = Options {
        pairing,
        autostart: checked(child(h, AUTO)),
    };
    let purge = checked(child(h, PURGE));
    page(h, Page::Progress, "");
    unsafe {
        SendMessageW(child(h, PROGRESS), PBM_SETPOS, if w.remove { 2 } else { 0 }, 0);
    }
    let handle = h as usize;
    std::thread::spawn(move || {
        let post = |msg: u32, n: usize, text: String| unsafe {
            let raw = Box::into_raw(Box::new(text));
            if PostMessageW(handle as HWND, msg, n, raw as _) == 0 {
                drop(Box::from_raw(raw));
            }
        };
        let result = if w.remove {
            setup::uninstall(purge).map(|_| String::new())
        } else {
            setup::install(&opts, &|n, text| post(STEP, n as _, text.into()))
                .and_then(|s| setup::start_tray().map(|_| s))
        };
        match result {
            Ok(s) => post(DONE, 1, s),
            Err(e) => post(DONE, 0, e),
        }
    });
}

fn command(h: HWND, id: usize) {
    let w = state();
    if w.page == Page::Progress {
        return;
    }
    match id {
        KEEP | WARP | SERVER => unsafe {
            EnableWindow(child(h, CODE), (id == SERVER) as i32);
            if id == SERVER {
                focus(h, CODE);
            }
        },
        OPTIONS => page(h, Page::Options, ""),
        BACK => page(
            h,
            if w.page == Page::Error && !w.remove {
                Page::Options
            } else {
                Page::Welcome
            },
            "",
        ),
        CANCEL | 2 => unsafe {
            DestroyWindow(h);
        },
        PRIMARY if w.page == Page::Success => {
            if !w.remove {
                if let Err(e) = tray::wait_present() {
                    caption(h, NOTE, &e);
                    return;
                }
            }
            unsafe {
                DestroyWindow(h);
            }
        }
        PRIMARY | REMOVE => start(h),
        1 => {
            // Enter on an edit or a standard push button
            let focused = unsafe { GetDlgCtrlID(GetFocus()) } as usize;
            if (OPTIONS..=REMOVE).contains(&focused) {
                command(h, focused);
            } else if !w.remove {
                command(h, PRIMARY);
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if wp >> 16 == 0 => {
            command(h, wp & 0xffff);
            0
        }
        STEP | DONE => {
            let text = unsafe { Box::from_raw(lp as *mut String) };
            if msg == DONE {
                page(h, if wp == 1 { Page::Success } else { Page::Error }, &text);
            } else {
                unsafe {
                    SendMessageW(child(h, PROGRESS), PBM_SETPOS, wp, 0);
                    InvalidateRect(child(h, PROGRESS), null(), 0);
                }
                caption(h, SUMMARY, &text);
                caption(h, NOTE, &format!("{} {wp} / {}", t("Step", "Adım"), setup::STEPS));
            }
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => style().control_color(msg, wp, lp),
        WM_ERASEBKGND => 1,
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let ui = style();
            let r = client(h);
            buffer(dc, r, |dc| {
                fill(dc, r, ui.c.bg);
                let page = state().page;
                if matches!(page, Page::Options | Page::Error) {
                    let edit = child(h, if page == Page::Error { ERROR } else { CODE });
                    let mut area = RECT::default();
                    GetWindowRect(edit, &mut area);
                    MapWindowPoints(null_mut(), h, (&mut area as *mut RECT).cast(), 2);
                    ui.card(dc, inset(area, -ui.s(8)), GetFocus() == edit);
                }
            });
            EndPaint(h, &ps);
            0
        },
        WM_DPICHANGED | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE if !child(h, BRAND).is_null() => {
            let r = (msg == WM_DPICHANGED).then(|| unsafe { *(lp as *const RECT) });
            configure(h, if r.is_some() { (wp & 0xffff) as _ } else { style().dpi }, HEIGHT, r);
            layout(h);
            0
        }
        WM_CLOSE => {
            if state().page != Page::Progress {
                unsafe {
                    DestroyWindow(h);
                }
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

pub fn run(remove: bool) -> Result<(), String> {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as _,
        dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&icc);
    }
    let title = if remove {
        t("Remove Sideroute", "Sideroute’u kaldır")
    } else {
        t("Sideroute setup", "Sideroute kurulumu")
    };
    let h = create("SiderouteSetup", title, Some(wndproc), HEIGHT)?;
    let w = Wizard {
        paired: !remove && state::load_config().is_ok(),
        upgrade: setup::is_installed(),
        remove,
        ..Default::default()
    };
    STATE.with(|s| s.set(w));
    build(h, w);
    page(h, Page::Welcome, "");
    unsafe {
        ShowWindow(h, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(h, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    release();
    Ok(())
}
