//! Synchronous GitHub requests. Keep Windows certificate validation and reject
//! HTTPS downgrades, including redirects to the release asset host.
use std::ffi::c_void;
use std::io::{self, Write};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::core::w;

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn handle(raw: *mut c_void) -> io::Result<Handle> {
    check((!raw.is_null()) as i32)?;
    Ok(Handle(raw))
}

fn request(path: &str, output: Option<&Path>) -> io::Result<String> {
    let path = crate::tray::wide(path);
    let timeout = if output.is_some() { 120_000 } else { 12_000 };
    let started = Instant::now();
    unsafe {
        let session = handle(WinHttpOpen(
            w!("Sideroute"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(
            session.0, timeout, timeout, timeout, timeout,
        ))?;
        let conn = handle(WinHttpConnect(session.0, w!("github.com"), 443, 0))?;
        let method = if output.is_some() {
            w!("GET")
        } else {
            w!("HEAD")
        };
        let req = handle(WinHttpOpenRequest(
            conn.0,
            method,
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        check(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&raw const policy).cast(),
            4,
        ))?;
        check(WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut status = 0u32;
        let mut size = 4;
        check(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        if let Some(path) = output {
            let mut file = std::fs::File::create(path)?;
            let mut buf = [0u8; 32768];
            let mut total = 0u64;
            loop {
                if started.elapsed() > Duration::from_millis(timeout as u64) {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                let mut read = 0;
                check(WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                ))?;
                if read == 0 {
                    break;
                }
                total += u64::from(read);
                if total > 16 * 1024 * 1024 {
                    return Err(io::Error::other("Installer too large"));
                }
                file.write_all(&buf[..read as usize])?;
            }
            Ok(String::new())
        } else {
            let mut url = [0u16; 2048];
            size = size_of_val(&url) as u32;
            check(WinHttpQueryOption(
                req.0,
                WINHTTP_OPTION_URL,
                url.as_mut_ptr().cast(),
                &mut size,
            ))?;
            Ok(String::from_utf16_lossy(&url[..size as usize / 2])
                .trim_end_matches('\0')
                .into())
        }
    }
}

pub fn download(path: &str, output: &Path) -> io::Result<()> {
    for attempt in 0..3 {
        match request(path, Some(output)) {
            Ok(_) => return Ok(()),
            Err(e) if attempt == 2 => return Err(e),
            Err(_) => continue,
        }
    }
    unreachable!()
}

pub fn latest() -> io::Result<String> {
    request("/attaberuku/sideroute/releases/latest", None)
}
