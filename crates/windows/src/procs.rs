//! Finding programs (foreground window, by executable name) and closing their open connections so
//! they reconnect through the new route.

use std::collections::HashSet;
use std::net::Ipv4Addr;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP_STATE_DELETE_TCB, MIB_TCP_STATE_ESTAB, MIB_TCPROW_LH, MIB_TCPROW_LH_0,
    MIB_TCPROW_OWNER_PID, SetTcpEntry, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows_sys::Win32::Networking::WinSock::AF_INET;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetForegroundWindow, GetWindowThreadProcessId};

/// Programs that must never be redirected (the system, ourselves, the redirector).
const NEVER: &[&str] = &[
    "sideroute.exe",
    "proxifyre.exe",
    "explorer.exe",
    "svchost.exe",
    "lsass.exe",
    "csrss.exe",
    "winlogon.exe",
    "dwm.exe",
    "system",
    "services.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
];

pub fn allowed(exe: &str) -> bool {
    let name = exe.to_lowercase();
    name.len() > 4
        && name.ends_with(".exe")
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !NEVER.contains(&name.as_str())
}

pub fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let mut ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        if ok == 0
            && windows_sys::Win32::Foundation::GetLastError()
                == windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER
        {
            buf.resize(32768, 0);
            len = buf.len() as u32;
            ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        }
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Executable path of the program owning the foreground window. Store apps are hosted
/// by ApplicationFrameHost.exe; their real process owns one of its child windows.
pub fn foreground_app() -> Option<String> {
    window_image(unsafe { GetForegroundWindow() })
}

fn window_image(hwnd: HWND) -> Option<String> {
    unsafe {
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let path = image_path(pid)?;
        let name = crate::scope::file(&path).to_lowercase();
        if name != "applicationframehost.exe" {
            return Some(path);
        }
        unsafe extern "system" fn child(h: HWND, lp: LPARAM) -> i32 {
            let found = unsafe { &mut *(lp as *mut (u32, u32)) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            if pid != found.0 {
                found.1 = pid;
                return 0;
            }
            1
        }
        let mut found = (pid, 0u32);
        EnumChildWindows(hwnd, Some(child), &mut found as *mut _ as LPARAM);
        if found.1 != 0 { image_path(found.1) } else { None }
    }
}

/// Process IDs of every running process with this executable name.
pub fn pids_of(exe: &str) -> HashSet<u32> {
    all_processes()
        .into_iter()
        .filter(|p| matches_pid(exe, p.0, &p.2))
        .map(|p| p.0)
        .collect()
}

fn is_local(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
}

/// Closes the established internet (non-LAN) TCP connections of these processes. Returns how many.
/// UDP has no connections to close; programs pick up the new route on their next packets.
pub fn close_connections(pids: &HashSet<u32>) -> usize {
    if pids.is_empty() {
        return 0;
    }
    let mut size = 0u32;
    unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        )
    };
    let mut buf = vec![0u32; (size as usize).div_ceil(4) + 64];
    size = (buf.len() * 4) as u32;
    if unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut _,
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        )
    } != 0
    {
        return 0;
    }
    let count = buf[0] as usize;
    let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1) as *const MIB_TCPROW_OWNER_PID, count) };
    let mut closed = 0;
    for r in rows {
        if !pids.contains(&r.dwOwningPid) || r.dwState != MIB_TCP_STATE_ESTAB as u32 {
            continue;
        }
        if is_local(Ipv4Addr::from(u32::from_be(r.dwRemoteAddr))) {
            continue;
        }
        let row = MIB_TCPROW_LH {
            Anonymous: MIB_TCPROW_LH_0 {
                State: MIB_TCP_STATE_DELETE_TCB,
            },
            dwLocalAddr: r.dwLocalAddr,
            dwLocalPort: r.dwLocalPort,
            dwRemoteAddr: r.dwRemoteAddr,
            dwRemotePort: r.dwRemotePort,
        };
        if unsafe { SetTcpEntry(&row) } == 0 {
            closed += 1;
        }
    }
    closed
}

/// Executable paths of programs that currently have a visible, titled top-level window.
pub fn window_apps() -> Vec<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextLengthW, IsWindowVisible};
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> i32 {
        let list = unsafe { &mut *(lp as *mut Vec<String>) };
        if unsafe { IsWindowVisible(h) } != 0 && unsafe { GetWindowTextLengthW(h) } > 0 {
            if let Some(path) = window_image(h) {
                list.push(path);
            }
        }
        1
    }
    let mut names = Vec::<String>::new();
    unsafe { EnumWindows(Some(each), &mut names as *mut _ as LPARAM) };
    names.retain(|path| {
        let n = crate::scope::file(path).to_lowercase();
        crate::scope::local(path)
            && allowed(&n)
            && !matches!(
                n.as_str(),
                "applicationframehost.exe" | "update.exe" | "msedgewebview2.exe"
            )
    });
    names.sort();
    names.dedup();
    names
}

/// Running packet-manipulating anti-censorship tools (GoodbyeDPI, zapret). They rewrite TCP traffic
/// on every adapter, which breaks connections through the tunnel.
pub fn dpi_tools() -> Vec<&'static str> {
    ["goodbyedpi.exe", "winws.exe"]
        .into_iter()
        .filter(|n| !pids_of(n).is_empty())
        .collect()
}

/// (pid, parent pid, executable name in lower case) of every process.
pub fn all_processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push((
                e.th32ProcessID,
                e.th32ParentProcessID,
                String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase(),
            ));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

/// Parent IDs can be reused while the former process's children are alive.
/// Never persist an unrelated executable on the strength of a stale PID.
fn created(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let ok = GetProcessTimes(h, &mut start, &mut end, &mut kernel, &mut user);
        CloseHandle(h);
        (ok != 0).then_some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }
}

/// Processes started by programs named `exe` (children, grandchildren...): (pid, name).
pub fn descendants(exe: &str) -> Vec<(u32, String)> {
    let all = all_processes();
    let mut times = std::collections::HashMap::new();
    let mut time = |pid| *times.entry(pid).or_insert_with(|| created(pid));
    let roots: HashSet<u32> = all
        .iter()
        .filter(|p| matches_pid(exe, p.0, &p.2))
        .map(|p| p.0)
        .collect();
    let mut set = roots.clone();
    loop {
        let before = set.len();
        for p in &all {
            // pid 0/4 and reused parent ids would pull in the whole system
            if p.1 > 4
                && set.contains(&p.1)
                && !set.contains(&p.0)
                && !is_system_helper(&p.2)
                && time(p.1).zip(time(p.0)).is_some_and(|(parent, child)| parent <= child)
            {
                set.insert(p.0);
            }
        }
        if set.len() == before {
            break;
        }
    }
    all.into_iter()
        .filter(|p| set.contains(&p.0) && !roots.contains(&p.0))
        .map(|p| (p.0, p.2))
        .collect()
}

/// Helpers that belong to Windows rather than to the program that started them.
pub fn is_system_helper(exe: &str) -> bool {
    matches!(
        exe,
        "conhost.exe" | "werfault.exe" | "wermgr.exe" | "cmd.exe" | "powershell.exe" | "msedgewebview2.exe"
    ) || !allowed(exe)
}

// ProxiFyre 2.6.4 matches entries containing a backslash against the
// full image path. Never fall back to a bare updater name.
pub fn helper_path(path: &str) -> bool {
    crate::scope::local(path) && !is_system_helper(&crate::scope::file(path).to_lowercase())
}

pub fn matches_pid(rule: &str, pid: u32, name: &str) -> bool {
    if rule.contains('\\') {
        image_path(pid).is_some_and(|p| crate::scope::covers(rule, &p))
    } else {
        name.eq_ignore_ascii_case(rule)
    }
}

pub fn unique_image(name: &str) -> Option<String> {
    let mut paths = pids_of(name)
        .into_iter()
        .filter_map(image_path)
        .filter(|p| crate::scope::local(p));
    let first = paths.next()?;
    paths.all(|p| p.eq_ignore_ascii_case(&first)).then_some(first)
}

pub fn helpers(exe: &str) -> Vec<String> {
    descendants(exe)
        .into_iter()
        .filter_map(|(pid, name)| {
            let p = image_path(pid)?;
            (helper_path(&p) && p.rsplit('\\').next()?.to_lowercase() == name).then_some(p)
        })
        .collect()
}

/// Established internet TCP connections of these processes: (pid, remote address).
pub fn tcp_connections(pids: &HashSet<u32>) -> Vec<(u32, std::net::SocketAddrV4)> {
    let mut size = 0u32;
    unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        )
    };
    let mut buf = vec![0u32; (size as usize).div_ceil(4) + 64];
    size = (buf.len() * 4) as u32;
    if unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut _,
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        )
    } != 0
    {
        return Vec::new();
    }
    let rows =
        unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1) as *const MIB_TCPROW_OWNER_PID, buf[0] as usize) };
    rows.iter()
        .filter(|r| pids.contains(&r.dwOwningPid) && r.dwState == MIB_TCP_STATE_ESTAB as u32)
        .map(|r| {
            let ip = Ipv4Addr::from(u32::from_be(r.dwRemoteAddr));
            (
                r.dwOwningPid,
                std::net::SocketAddrV4::new(ip, u16::from_be(r.dwRemotePort as u16)),
            )
        })
        .filter(|(_, a)| !is_local(*a.ip()))
        .collect()
}

#[test]
fn executable_names_only() {
    for name in [
        "",
        ".exe",
        "SIDEROUTE.EXE",
        "Svchost.exe",
        "C:\\app.exe",
        "foo/bar.exe",
        "*.exe",
    ] {
        assert!(!allowed(name));
    }
    assert!(allowed("DISCORD.EXE"));
    assert!(allowed("Çağrı.exe"));
}
