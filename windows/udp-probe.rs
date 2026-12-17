// One IPv4 STUN binding request. stdout is consumed privately by e2e.ps1.
// Do not print the mapped address in the test log.
use std::{
    io,
    net::UdpSocket,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
fn main() -> io::Result<()> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.set_read_timeout(Some(Duration::from_secs(6)))?;
    s.connect(std::env::args().nth(1).unwrap())?;
    let mut q = [0u8; 20];
    q[1] = 1;
    q[4..8].copy_from_slice(&0x2112a442u32.to_be_bytes());
    q[8..].copy_from_slice(
        &SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_le_bytes()[..12],
    );
    s.send(&q)?;
    let mut b = [0u8; 1024];
    let n = s.recv(&mut b)?;
    if n >= 20 && b[..2] == [1, 1] && b[4..20] == q[4..] {
        let mut p = 20;
        while p + 4 <= n {
            let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
            if p + 4 + len > n {
                break;
            }
            if b[p..p + 2] == [0, 32] && len == 8 && b[p + 5] == 1 {
                let ip = u32::from_be_bytes(b[p + 8..p + 12].try_into().unwrap()) ^ 0x2112a442;
                println!("{ip}");
                return Ok(());
            }
            p += 4 + len.next_multiple_of(4);
        }
    }
    Err(io::Error::other("No valid STUN binding response"))
}
