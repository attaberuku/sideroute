//! Moving a task doesn't change sk_cgrp_data. Override the original cgroup
//! on existing Internet sockets, including unbound UDP (absent from ss).
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;

// These marks are only inputs to nft. Using the routing mark directly
// would select the VPN even for LAN traffic before the output hook.
pub const VIA: u32 = 0x6176;
pub const DIRECT: u32 = 0x6177;

fn fd(result: libc::c_long) -> io::Result<OwnedFd> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: both pidfd syscalls return a new, owned descriptor.
        Ok(unsafe { OwnedFd::from_raw_fd(result as i32) })
    }
}

fn option(socket: &OwnedFd, key: i32) -> io::Result<u32> {
    let mut value = 0u32;
    let mut size = size_of_val(&value) as libc::socklen_t;
    // SAFETY: value and size are writable for the entire call.
    let rc = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            key,
            (&raw mut value).cast(),
            &mut size,
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(value)
    }
}

pub fn process(pid: u32) -> io::Result<OwnedFd> {
    // SAFETY: pidfd_open takes only scalar arguments.
    fd(unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) })
}

pub fn retag(process: &OwnedFd, number: i32, owner: u32, tunnel: bool) -> io::Result<()> {
    // SAFETY: pidfd_getfd takes only scalar arguments. Check the duplicated
    // socket itself since the process may have reused or inherited the fd.
    let socket =
        fd(unsafe { libc::syscall(libc::SYS_pidfd_getfd, process.as_raw_fd(), number, 0) })?;
    let meta = fs::metadata(format!("/proc/self/fd/{}", socket.as_raw_fd()))?;
    if meta.uid() != owner
        || !matches!(
            option(&socket, libc::SO_DOMAIN)? as i32,
            libc::AF_INET | libc::AF_INET6
        )
        || !matches!(
            option(&socket, libc::SO_PROTOCOL)? as i32,
            libc::IPPROTO_UDP | libc::IPPROTO_TCP
        )
    {
        return Ok(());
    }
    let mark = if tunnel { VIA } else { DIRECT };
    // SAFETY: mark is a u32 and the fd remains open throughout the call.
    let rc = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_MARK,
            (&raw const mark).cast(),
            size_of_val(&mark) as libc::socklen_t,
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
