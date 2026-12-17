//! Per-program redirection through ProxiFyre (installed by the installer; it runs as the
//! `ProxiFyreService` Windows service and reads `app-config.json` next to `ProxiFyre.exe`).

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;

use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
    SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
    SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_START_PENDING, StartServiceW,
};

use crate::i18n::t;

const SERVICE: &str = "ProxiFyreService";

pub fn install_dir() -> PathBuf {
    let pf = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    pf.join("ProxiFyre")
}

/// An open handle to the ProxiFyre service, closed on drop.
struct Service(SC_HANDLE, SC_HANDLE);

impl Service {
    fn open() -> Option<Service> {
        let name: Vec<u16> = std::ffi::OsStr::new(SERVICE).encode_wide().chain(Some(0)).collect();
        unsafe {
            let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
            if scm.is_null() {
                return None;
            }
            let svc = OpenServiceW(scm, name.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP);
            if svc.is_null() {
                CloseServiceHandle(scm);
                return None;
            }
            Some(Service(scm, svc))
        }
    }

    fn state(&self) -> u32 {
        let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { QueryServiceStatus(self.1, &mut st) };
        st.dwCurrentState
    }

    fn wait_for(&self, want: u32) -> bool {
        (0..60).any(|_| {
            if self.state() == want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
            false
        })
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.1);
            CloseServiceHandle(self.0);
        }
    }
}

/// Service state for the troubleshooting report.
pub fn state_name() -> &'static str {
    match Service::open().map(|s| s.state()) {
        None => "not installed",
        Some(SERVICE_RUNNING) => "running",
        Some(SERVICE_STOPPED) => "stopped",
        Some(_) => "starting/stopping",
    }
}

pub fn installed() -> bool {
    Service::open().is_some()
}

fn stop_service() -> Result<(), String> {
    let Some(svc) = Service::open() else { return Ok(()) };
    if svc.state() == SERVICE_START_PENDING {
        svc.wait_for(SERVICE_RUNNING);
    }
    if svc.state() == SERVICE_STOPPED {
        return Ok(());
    }
    let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    if svc.state() != SERVICE_STOP_PENDING && unsafe { ControlService(svc.1, SERVICE_CONTROL_STOP, &mut st) } == 0 {
        let e = std::io::Error::last_os_error();
        if svc.state() != SERVICE_STOPPED { return Err(format!("ProxiFyre: {e}")); }
    }
    if svc.wait_for(SERVICE_STOPPED) { Ok(()) } else { Err(t("ProxiFyre did not stop. Restart Windows and retry.", "ProxiFyre durmadı. Windows’u yeniden başlatıp tekrar dene.").into()) }
}

fn start_service() -> Result<(), String> {
    let svc = Service::open().ok_or(t("Run setup again to install ProxiFyre.", "ProxiFyre için kurulumu tekrar çalıştır."))?;
    if unsafe { StartServiceW(svc.1, 0, std::ptr::null()) } == 0 {
        return Err(format!("ProxiFyre: {}", std::io::Error::last_os_error()));
    }
    if svc.wait_for(SERVICE_RUNNING) { Ok(()) } else {
        Err(t("ProxiFyre did not start. Restart Windows and run setup again.",
              "ProxiFyre başlamadı. Windows’u yeniden başlat ve kurulumu tekrar çalıştır.").into())
    }
}

fn config(apps: &[String], port: u16) -> serde_json::Value {
    serde_json::json!({
        "logLevel": "Error",
        "bypassLan": true,
        "proxies": [{
            "appNames": apps,
            "socks5ProxyEndpoint": format!("127.0.0.1:{port}"),
            "socks5Transport": "TCP",
            "supportedProtocols": ["TCP", "UDP"],
            // IPv6 of these programs is blocked instead of leaking past the IPv4-only tunnel
            "supportedAddressFamilies": ["IPv4"]
        }],
        "excludes": []
    })
}

// A third-party rule can point to the same endpoint. Require our complete
// serialized format, including the legacy v0.1.0 layout, before replacing it.
fn ours(path: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return false };
    let Ok(names) = serde_json::from_value::<Vec<String>>(value["proxies"][0]["appNames"].clone()) else { return false };
    serde_json::to_vec_pretty(&config(&names, crate::state::SOCKS_PORT)).is_ok_and(|expected| expected == bytes)
}

/// Only stop a service we configured. Restore a pre-existing configuration
/// when the last program goes direct, including after an interrupted session.
pub fn stop() -> Result<(), String> {
    let path = install_dir().join("app-config.json");
    let backup = install_dir().join("app-config.json.before-Sideroute");
    let resume = crate::state::dir().join("resume-proxifyre");
    if !ours(&path) { return Ok(()); }
    stop_service()?;
    if backup.exists() {
        std::fs::rename(&backup, &path).map_err(|e| e.to_string())?;
        if resume.exists() {
            start_service()?;
            std::fs::remove_file(resume).map_err(|e| e.to_string())?;
        }
    } else {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Routes exactly `apps` through the SOCKS5 server on `port` (stops redirection when empty).
pub fn apply(routes: &crate::state::Routes, guard: &mut Option<crate::restart::Guard>) -> Result<(), String> {
    let apps = routes.names();
    if !installed() {
        return Err(t("Run setup again to install ProxiFyre.", "ProxiFyre için kurulumu tekrar çalıştır.").into());
    }
    if apps.is_empty() {
        return stop();
    }
    let path = install_dir().join("app-config.json");
    // keep a configuration that was there before Sideroute took over
    let backup = install_dir().join("app-config.json.before-Sideroute");
    if path.exists() && !ours(&path) {
        if backup.exists() {
            return Err(t("ProxiFyre settings changed. Check its backup before retrying.",
                         "ProxiFyre ayarları değişti. Tekrar denemeden önce yedeğini kontrol et.").into());
        }
        std::fs::copy(&path, &backup).map_err(|e| format!("{}: {e}", path.display()))?;
        if state_name() == "running" {
            std::fs::write(crate::state::dir().join("resume-proxifyre"), []).map_err(|e| e.to_string())?;
        }
    }
    let config = config(&apps, crate::state::SOCKS_PORT);
    let bytes = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    if state_name() == "running" && std::fs::read(&path).is_ok_and(|v| v == bytes) {
        return Ok(());
    }
    // The caller retains the session through a possible rollback. Never
    // interrupt a working filter if installing the temporary blocks fails.
    if guard.is_none() {
        *guard = Some(crate::restart::Guard::acquire(routes)?);
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    stop_service()?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    start_service()?;
    crate::log::log(&format!("ProxiFyre: redirecting {} rules", apps.len()));
    Ok(())
}
