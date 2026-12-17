//! Explicit, read-only check. Only open our fixed releases URL after confirmation.
use std::os::windows::process::CommandExt;
use std::process::Command;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONINFORMATION, MB_YESNO, MessageBoxW, SW_SHOWNORMAL};

use crate::i18n::{t, t1};
use crate::tray::{notify, wide};

const RELEASES: &str = "https://github.com/attaberuku/sideroute/releases/";

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.trim_start_matches('v').split('.');
    let mut result = [0; 3];
    for item in &mut result {
        *item = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn latest() -> Option<String> {
    // HEAD follows GitHub's latest stable release redirect without an API token.
    let output = Command::new(crate::setup::system32("curl.exe"))
        .args(["-q", "--proto", "=https", "-fsSIL", "--max-time", "12", "-o", "NUL", "-w", "%{url_effective}"])
        .arg(format!("{RELEASES}latest"))
        .creation_flags(0x08000000)
        .output().ok()?;
    if !output.status.success() { return None; }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let tag = text.strip_prefix(RELEASES)?.strip_prefix("tag/")?;
    version(tag)?;
    Some(tag.into())
}

pub fn check() {
    let Some(tag) = latest() else {
        notify("Sideroute", t("Could not check GitHub. Check your connection and try again.",
                             "GitHub'a ulaşılamadı. Bağlantını kontrol edip tekrar dene."), true);
        return;
    };
    if version(&tag) <= version(env!("CARGO_PKG_VERSION")) {
        notify("Sideroute", t("You have the latest version.", "En güncel sürümü kullanıyorsun."), false);
        return;
    }
    let msg = t1("Sideroute {} is available. Open the download page?",
                 "Sideroute {} çıktı. İndirme sayfası açılsın mı?", &tag);
    unsafe {
        if MessageBoxW(std::ptr::null_mut(), wide(&msg).as_ptr(), wide("Sideroute").as_ptr(), MB_YESNO | MB_ICONINFORMATION) == IDYES {
            ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(&format!("{RELEASES}latest")).as_ptr(),
                          std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        }
    }
}

#[test]
fn stable_numeric_versions() {
    assert!(version("v0.10.1") > version("0.9.9"));
    assert_eq!(version("v1.0.0-beta"), None);
    assert_eq!(version("v1.0.0/more"), None);
}
