//! sideroute-helper: the root part of the Linux client.
//!
//! Installed as `/usr/local/bin/sideroute-helper`. The installer lets the user run `up`, `down`,
//! `status` and `kill-sockets` through sudo without a password; `pair` and `unpair` still ask for one.
//!
//! ```text
//! up            bring up the tunnel, routing and nftables rules for every user's tunnel slice
//! down          remove rules, routes and the interface
//! status        tunnel state (handshake, traffic)
//! kill-sockets PID...   close the internet connections of these processes so they reconnect
//! pair [CODE]   pair with a server (code from stdin if omitted); the code `warp` registers a
//!               free Cloudflare WARP device instead, no server needed
//! unpair        forget the server
//! ```
//!
//! Tunneled apps live in `user.slice/user-UID.slice/user@UID.service/app.slice/app-sideroute.slice`.
//! nftables marks every socket of that cgroup (`socket cgroupv2`), the mark selects a routing table
//! whose default route is the WireGuard interface, and an `unreachable` fallback route makes the
//! traffic fail instead of leaking when the tunnel is gone.

mod sockets;
use sockets::{DIRECT, VIA};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

use sideroute_client::{HELPER, IFACE, MARK, RULE_PRIORITY, TABLE, request_pairing, warp_delete, warp_register};
use sideroute_proto::{PairResponse, PairingCode, is_wg_key, warp};

const NFT_TABLE: &str = "sideroute";

fn command(prog: &str, args: &[&str]) -> Command {
    let mut c = Command::new(prog);
    // sudo already sanitizes the environment; be explicit anyway (and keep output parseable)
    c.args(args).env("LC_ALL", "C").env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    c
}

fn run(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = command(prog, args).stdin(Stdio::null()).output().map_err(|e| format!("{prog}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("{prog} {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn run_stdin(prog: &str, args: &[&str], input: &[u8]) -> Result<String, String> {
    let mut ch = command(prog, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    ch.stdin.take().ok_or("stdin")?.write_all(input).map_err(|e| e.to_string())?;
    let out = ch.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("{prog}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Whether the tunnel interface exists (asked via netlink: sysfs may belong to another namespace).
fn link_exists() -> bool {
    run("ip", &["link", "show", "dev", IFACE]).is_ok()
}

fn sysctl(key: &str, value: &str) -> Result<(), String> {
    fs::write(format!("/proc/sys/{key}"), value).map_err(|e| format!("sysctl {key}: {e}"))
}

/// The calling user when run through sudo.
fn sudo_uid() -> Option<u32> {
    env::var("SUDO_UID").or_else(|_| env::var("PKEXEC_UID")).ok()?.parse().ok()
}

fn config_dir() -> PathBuf {
    // test override; ignored when invoked through sudo
    match (sudo_uid(), env::var("SIDEROUTE_CONFIG_DIR")) {
        (None, Ok(d)) => PathBuf::from(d),
        _ => PathBuf::from("/etc/sideroute"),
    }
}

fn config_path() -> PathBuf {
    config_dir().join("client.json")
}

fn key_path() -> PathBuf {
    config_dir().join("private.key")
}

/// Present when the tunnel goes to Cloudflare WARP instead of an own server.
fn warp_path() -> PathBuf {
    config_dir().join("warp.json")
}

/// Checks everything that came from the server before it reaches `wg`, `ip` or nftables.
fn validate(c: &PairResponse) -> Result<(), String> {
    let bad = |what: &str| Err(format!("server sent an invalid {what}"));
    if !is_wg_key(&c.server_public_key) {
        return bad("public key");
    }
    let (host, port) = c.endpoint.rsplit_once(':').ok_or("server sent an invalid endpoint")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || !host.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | ':')) || port.parse::<u16>().unwrap_or(0) == 0 || host.contains(':') || host.len() > 253 {
        return bad("endpoint");
    }
    let (a, l) = c.client_address.split_once('/').ok_or("server sent an invalid address")?;
    if !a.parse::<Ipv4Addr>().is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast()) || l != "32" || c.allowed_ips != ["0.0.0.0/0"] {
        return bad("address");
    }
    if c.dns.is_empty() || c.dns.iter().any(|d| d.parse::<Ipv4Addr>().is_err()) {
        return bad("DNS server list");
    }
    if !(576..=1420).contains(&c.mtu) || c.persistent_keepalive > 600 {
        return bad("MTU or keepalive");
    }
    Ok(())
}

fn load() -> Result<PairResponse, String> {
    let raw = fs::read(config_path()).map_err(|_| "not paired with a server yet (run: sideroute pair)".to_string())?;
    let c: PairResponse = serde_json::from_slice(&raw).map_err(|e| format!("{}: {e}", config_path().display()))?;
    validate(&c)?;
    Ok(c)
}

fn write_private(path: &PathBuf, data: &[u8]) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let dir = path.parent().ok_or("bad path")?;
    fs::create_dir_all(dir).map_err(err)?;
    fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(err)?;
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(err)?;
    f.write_all(data).map_err(err)?;
    f.sync_all().map_err(err)?;
    fs::rename(&tmp, path).map_err(err)
}

fn endpoint_v4(c: &PairResponse) -> Result<(Ipv4Addr, u16), String> {
    let (host, port) = c.endpoint.rsplit_once(':').ok_or("bad endpoint")?;
    let port: u16 = port.parse().map_err(|_| "bad endpoint port")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {host}: {e}"))?
        .find_map(|a| match a.ip() {
            IpAddr::V4(v) => Some((v, port)),
            IpAddr::V6(_) => None,
        })
        .ok_or_else(|| format!("{host} has no IPv4 address"))
}

fn valid_cgroup(p: &str) -> bool {
    !p.is_empty()
        && !p.contains("..")
        && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | ':' | '-' | '/'))
        && fs::metadata(format!("/sys/fs/cgroup/{p}")).is_ok_and(|m| m.is_dir())
}

/// Every user's tunnel slice that currently exists.
fn tunnel_cgroups() -> Vec<String> {
    let mut v = Vec::new();
    let Ok(users) = fs::read_dir("/sys/fs/cgroup/user.slice") else { return v };
    for u in users.flatten() {
        let name = u.file_name().to_string_lossy().to_string();
        let Some(uid) = name.strip_prefix("user-").and_then(|s| s.strip_suffix(".slice")) else { continue };
        let Ok(uid) = uid.parse::<u32>() else { continue };
        let p = sideroute_client::tunnel_cgroup(uid);
        if valid_cgroup(&p) {
            v.push(p);
        }
    }
    v
}

fn nft_ruleset(c: &PairResponse, endpoint: (Ipv4Addr, u16), cgroups: &[String]) -> String {
    let (ep_ip, ep_port) = endpoint;
    let dns = &c.dns[0];
    let mut matches = format!("        meta mark {DIRECT:#x} return\n        meta mark {VIA:#x} goto selected\n");
    for p in cgroups {
        let lvl = p.split('/').count();
        matches.push_str(&format!("        socket cgroupv2 level {lvl} \"{p}\" goto selected\n"));
    }
    format!(
        r#"table inet {NFT_TABLE} {{}}
delete table inet {NFT_TABLE}
table inet {NFT_TABLE} {{
    set local4 {{
        type ipv4_addr; flags interval
        elements = {{ 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 224.0.0.0/4, 255.255.255.255 }}
    }}
    chain selected {{
        meta nfproto ipv6 ip6 daddr != {{ ::1, fe80::/10, fc00::/7 }} reject
        meta nfproto ipv4 meta l4proto {{ tcp, udp }} th dport 53 meta mark set {MARK:#x}
        ip daddr != @local4 meta mark set {MARK:#x}
    }}
    chain mark_output {{
        type route hook output priority -310; policy accept;
        meta mark 0x6175 ip daddr {ep_ip} udp dport {ep_port} return
        meta mark 0x6175 return
{matches}    }}
    # A pre-existing direct UDP tuple has already skipped masquerade.
    # Isolate its tunneled translation, including the reply direction.
    chain zone_output {{
        type filter hook output priority raw; policy accept;
        meta mark {MARK:#x} meta l4proto udp ct zone set 7174
    }}
    chain zone_input {{
        type filter hook prerouting priority raw; policy accept;
        iifname "{IFACE}" meta l4proto udp ct zone set 7174
    }}
    chain dns_redirect {{
        type nat hook output priority dstnat; policy accept;
        meta mark {MARK:#x} meta nfproto ipv4 meta l4proto {{ tcp, udp }} th dport 53 dnat ip to {dns}
    }}
    chain guard {{
        type filter hook postrouting priority 110; policy accept;
        meta mark 0x6175 return
        meta mark {MARK:#x} oifname != "{IFACE}" drop
    }}
    chain nat_tunnel {{
        type nat hook postrouting priority srcnat; policy accept;
        oifname "{IFACE}" masquerade
    }}
    chain clamp_mss {{
        type filter hook postrouting priority mangle; policy accept;
        oifname "{IFACE}" tcp flags & (syn | rst) == syn tcp option maxseg size set rt mtu
    }}
}}
"#
    )
}

fn setup_interface(c: &PairResponse, endpoint: (Ipv4Addr, u16)) -> Result<(), String> {
    let routes = run("ip", &["-4", "route", "show", "table", "all"])?;
    if routes.lines().any(|line| {
        line.contains(&format!(" table {TABLE} ")) && !line.contains(&format!("dev {IFACE} "))
            && !line.starts_with("unreachable default ")
    }) {
        return Err(format!("routing table {TABLE} is used by another network"));
    }
    if !link_exists() {
        run("ip", &["link", "add", IFACE, "type", "wireguard"]).map_err(|e| format!("{e}\nis the wireguard kernel module available?"))?;
    }
    let ep = format!("{}:{}", endpoint.0, endpoint.1);
    let key = key_path();
    for k in run("wg", &["show", IFACE, "peers"])?.lines().filter(|k| *k != c.server_public_key) {
        run("wg", &["set", IFACE, "peer", k, "remove"])?;
    }
    run(
        "wg",
        &[
            "set", IFACE, "fwmark", "0x6175", "private-key", &key.to_string_lossy(), "peer", &c.server_public_key, "endpoint", &ep,
            "allowed-ips", &c.allowed_ips.join(","), "persistent-keepalive", &c.persistent_keepalive.to_string(),
        ],
    )?;
    for line in run("ip", &["-4", "-o", "address", "show", "dev", IFACE])?.lines() {
        if let Some(addr) = line.split_whitespace().nth(3).filter(|a| *a != c.client_address) {
            run("ip", &["address", "del", addr, "dev", IFACE])?;
        }
    }
    run("ip", &["address", "replace", &c.client_address, "dev", IFACE])?;
    run("ip", &["link", "set", IFACE, "mtu", &c.mtu.to_string(), "up"])?;
    let table = TABLE.to_string();
    run("ip", &["route", "replace", "default", "dev", IFACE, "table", &table])?;
    // kill switch: when the interface is gone, marked traffic fails instead of using the normal route
    run("ip", &["route", "replace", "unreachable", "default", "metric", "4000", "table", &table])?;
    let rule = format!("fwmark {MARK:#x} lookup {TABLE}");
    if !run("ip", &["-4", "rule", "show"])?.contains(&rule) {
        run("ip", &["-4", "rule", "add", "fwmark", &format!("{MARK:#x}"), "lookup", &table, "priority", &RULE_PRIORITY.to_string()])?;
    }

    sysctl(&format!("net/ipv4/conf/{IFACE}/rp_filter"), "2")?;
    // DNS to 127.0.0.53 is redirected into the tunnel; packets with a 127.0.0.1 source may only
    // leave through an interface that allows it (enabled on the tunnel interface only)
    sysctl(&format!("net/ipv4/conf/{IFACE}/route_localnet"), "1")?;
    Ok(())
}

fn up(extra_cgroup: Option<String>) -> Result<(), String> {
    let c = load()?;
    if !key_path().exists() {
        return Err("private key missing; pair again (sideroute pair)".into());
    }
    let endpoint = endpoint_v4(&c)?;

    let mut cgroups = tunnel_cgroups();
    if let Some(uid) = sudo_uid() {
        cgroups.retain(|p| *p == sideroute_client::tunnel_cgroup(uid));
    }
    if let Some(p) = extra_cgroup {
        let p = p.trim_start_matches('/').to_string();
        if !valid_cgroup(&p) {
            return Err(format!("invalid cgroup: {p}"));
        }
        cgroups.push(p);
    }
    if let Some(uid) = sudo_uid() {
        if !cgroups.contains(&sideroute_client::tunnel_cgroup(uid)) {
            return Err("start the user tunnel slice first".into());
        }
    }
    setup_interface(&c, endpoint)?;
    run_stdin("nft", &["-f", "-"], nft_ruleset(&c, endpoint, &cgroups).as_bytes())?;
    println!("up: {IFACE} -> {}:{} ({} tunnel group(s))", endpoint.0, endpoint.1, cgroups.len());
    Ok(())
}

fn down() -> Result<(), String> {
    // The holder is harmless. Other live scopes must retain their kill switch,
    // even if a second session requests teardown.
    for group in tunnel_cgroups() {
        let dir = fs::read_dir(format!("/sys/fs/cgroup/{group}")).map_err(|e| e.to_string())?;
        for entry in dir.flatten() {
            if entry.path().is_dir() && entry.file_name() != sideroute_client::HOLDER
                && fs::read_to_string(entry.path().join("cgroup.events")).is_ok_and(|s| s.contains("populated 1")) {
                return Err("tunnel still in use; route all programs directly first".into());
            }
        }
    }
    if link_exists() {
        run("ip", &["link", "del", IFACE])?;
    }
    let rule = format!("fwmark {MARK:#x} lookup {TABLE}");
    while run("ip", &["-4", "rule", "show"])?.lines().any(|l| l.starts_with(&format!("{RULE_PRIORITY}:")) && l.contains(&rule)) {
        run("ip", &["-4", "rule", "del", "priority", &RULE_PRIORITY.to_string(), "fwmark", &format!("{MARK:#x}"), "lookup", &TABLE.to_string()])?;
    }
    let _ = run("ip", &["route", "del", "unreachable", "default", "metric", "4000", "table", &TABLE.to_string()]);
    if run("nft", &["list", "table", "inet", NFT_TABLE]).is_ok() {
        run("nft", &["delete", "table", "inet", NFT_TABLE])?;
    }
    println!("down");
    Ok(())
}

fn status() -> Result<(), String> {
    let Ok(c) = load() else {
        println!("paired: no");
        return Ok(());
    };
    let provider = if warp_path().exists() { "Cloudflare WARP" } else { "server" };
    println!("paired: yes ({provider} {}, address {})", c.endpoint, c.client_address);
    if !link_exists() {
        println!("tunnel: down");
        return Ok(());
    }
    let installed = run("ip", &["-4", "rule", "show"])?.contains(&format!("fwmark {MARK:#x} lookup {TABLE}"))
        && run("nft", &["list", "table", "inet", NFT_TABLE]).is_ok();
    println!("policy: {}", if installed { "installed" } else { "missing" });
    let hs: u64 = run("wg", &["show", IFACE, "latest-handshakes"])?
        .split_whitespace()
        .nth(1)
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    match hs {
        0 => println!("tunnel: up, no handshake yet (server unreachable?)"),
        t if now.saturating_sub(t) > 180 => println!("tunnel: up, last handshake {}s ago (server unreachable?)", now - t),
        t => println!("tunnel: connected (handshake {}s ago)", now.saturating_sub(t)),
    }
    let tr: Vec<u64> = run("wg", &["show", IFACE, "transfer"])?.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if let [rx, tx] = tr[..] {
        println!("traffic: {:.1} MiB received, {:.1} MiB sent", rx as f64 / 1048576.0, tx as f64 / 1048576.0);
    }
    Ok(())
}

/// Override the creation cgroup on existing sockets and reconnect public TCP.
/// Inspection is read-only and uses the same owner and inode checks.
fn kill_sockets(pids: &[String]) -> Result<(), String> {
    let caller = sudo_uid();
    let inspect = pids.first().is_some_and(|s| s == "--inspect");
    let mut owners = std::collections::BTreeMap::new();
    let mut unresolved = HashSet::new();
    let mut inodes = HashSet::new();
    for p in pids {
        let Ok(pid) = p.parse::<u32>() else { continue };
        let Ok(meta) = fs::metadata(format!("/proc/{pid}")) else { continue };
        if caller.is_some_and(|u| meta.uid() != u) {
            continue; // only the caller's own processes
        }
        let process = sockets::process(pid);
        let tunnel = sideroute_client::cgroup_of(pid).is_ok_and(|cg|
            cg.starts_with(&format!("{}/", sideroute_client::tunnel_cgroup(meta.uid()))));
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        for fd in fds.flatten() {
            if let Ok(t) = fs::read_link(fd.path()) {
                let t = t.to_string_lossy();
                if let Some(n) = t.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
                    if inspect {
                        owners.entry(n.to_string()).or_insert_with(HashSet::new).insert(pid);
                    } else {
                        let number = fd.file_name().to_str().and_then(|v| v.parse().ok());
                        if !matches!((&process, number), (Ok(proc), Some(num))
                            if sockets::retag(proc, num, meta.uid(), tunnel).is_ok())
                        {
                            // Ignore unrelated Unix sockets and races with close().
                            // Report descriptors still visible in the UDP table.
                            unresolved.insert(n.to_string());
                        }
                    }
                    inodes.insert(n.to_string());
                }
            }
        }
    }
    if inodes.is_empty() {
        if !inspect { println!("closed 0 connection(s)"); }
        return Ok(());
    }
    let out = run("ss", &["-Htunae"])?;
    let split = |s: &str| -> Option<(String, String)> {
        let (a, p) = s.rsplit_once(':')?;
        Some((a.trim_matches(['[', ']']).split('%').next()?.to_string(), p.to_string()))
    };
    let mut closed = 0;
    let mut stale_udp = false;
    for line in out.lines() {
        let Some(ino) = line.split_whitespace().find_map(|t| t.strip_prefix("ino:")) else { continue };
        if !inodes.contains(ino) {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 6 { continue; }
        if f[0] == "udp" && unresolved.contains(ino) {
            stale_udp = true;
        }
        if inspect {
            let mark = f.iter().find_map(|s| u32::from_str_radix(s.strip_prefix("fwmark:0x")?, 16).ok());
            let marked = match mark {
                Some(VIA) => true,
                Some(DIRECT) => false,
                _ => f.iter().any(|v| v.starts_with("cgroup:") && v.contains("/app-sideroute.slice/")),
            };
            for pid in &owners[ino] {
                println!("{pid} {} {} {} {marked}", f[0], f[4], f[5]);
            }
            continue;
        }
        if f[0] != "tcp" || f[5].ends_with(":*") {
            continue; // listening / unconnected
        }
        let (Some((la, lp)), Some((ra, rp))) = (split(f[4]), split(f[5])) else { continue };
        let Ok(ip) = ra.parse::<IpAddr>() else { continue };
        let local = match ip {
            IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local() || (v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64),
            IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
        };
        if local {
            continue;
        }
        let b = |s: &str| if s.contains(':') { format!("[{s}]") } else { s.to_string() };
        let (sp, dp) = (format!(":{lp}"), format!(":{rp}"));
        if run("ss", &["-K", "-t", "src", &b(&la), "sport", "=", &sp, "dst", &b(&ra), "dport", "=", &dp]).is_ok() {
            closed += 1;
        }
    }
    if stale_udp {
        return Err("could not switch some existing UDP sockets. Fully quit the application and reopen it".into());
    }
    if !inspect { println!("closed {closed} connection(s)"); }
    Ok(())
}

fn save_config(c: &PairResponse) -> Result<(), String> {
    let mut j = serde_json::to_vec_pretty(c).map_err(|e| e.to_string())?;
    j.push(b'\n');
    write_private(&config_path(), &j)
}

fn latest_handshake() -> u64 {
    run("wg", &["show", IFACE, "latest-handshakes"])
        .ok()
        .and_then(|o| o.split_whitespace().nth(1).and_then(|t| t.parse().ok()))
        .unwrap_or(0)
}

/// WARP answers on several UDP ports; some networks block 2408. Try them in turn until a
/// handshake succeeds and keep the one that works.
fn probe_warp_ports(c: &mut PairResponse, ports: &[u16]) -> Result<(), String> {
    let was_up = link_exists();
    let (host, _) = c.endpoint.rsplit_once(':').ok_or("bad endpoint")?;
    let host = host.to_string();
    let mut ok = false;
    for &p in ports {
        c.endpoint = format!("{host}:{p}");
        // a fresh interface per port: WireGuard keeps retrying the old endpoint otherwise
        if link_exists() {
            run("ip", &["link", "del", IFACE])?;
        }
        setup_interface(c, endpoint_v4(c)?)?;
        if (0..30).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            latest_handshake() > 0
        }) {
            println!("WARP reachable on UDP port {p}");
            ok = true;
            break;
        }
    }
    if !ok {
        c.endpoint = format!("{host}:{}", ports[0]);
    }
    if !was_up {
        down()?;
    }
    if !ok {
        return Err(format!("no answer from Cloudflare WARP on UDP ports {ports:?}; this network may block it"));
    }
    Ok(())
}

fn pair(code: Option<&String>) -> Result<(), String> {
    let code = match code {
        Some(c) => c.clone(),
        None => {
            let mut s = String::new();
            std::io::stdin().take(4096).read_to_string(&mut s).map_err(|e| e.to_string())?;
            s
        }
    };
    let use_warp = code.trim().eq_ignore_ascii_case("warp");
    let parsed: Option<PairingCode> = if use_warp { None } else { Some(code.parse()?) };
    // keep an existing key: pairing again with the same server keeps the same address
    if !key_path().exists() {
        let k = run("wg", &["genkey"])?;
        write_private(&key_path(), format!("{k}\n").as_bytes())?;
    }
    let public = run_stdin("wg", &["pubkey"], &fs::read(key_path()).map_err(|e| e.to_string())?)?;

    // a previous WARP registration is replaced either way
    let old_warp: Option<warp::Account> = fs::read(warp_path()).ok().and_then(|r| serde_json::from_slice(&r).ok());
    let (mut resp, registration) = match parsed {
        Some(code) => {
            let name = fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_default();
            let r = request_pairing(&code, &public, &name)?;
            (r, None)
        }
        None => {
            let (r, account) = warp_register(&public)?;
            (r, Some(account))
        }
    };
    validate(&resp)?;
    save_config(&resp)?;
    if let Some(account) = registration {
        let mut j = serde_json::to_vec_pretty(&account).map_err(|e| e.to_string())?;
        j.push(b'\n');
        write_private(&warp_path(), &j)?;
    } else if warp_path().exists() {
        fs::remove_file(warp_path()).map_err(|e| e.to_string())?;
    }
    if let Some(old) = old_warp {
        let _ = warp_delete(&old);
    }
    if use_warp && env::var_os("SIDEROUTE_NO_PROBE").is_none_or(|_| sudo_uid().is_some()) {
        let ports: Vec<u16> = fs::read(warp_path())
            .ok()
            .and_then(|r| serde_json::from_slice::<warp::Account>(&r).ok())
            .map(|a| a.ports)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| vec![2408]);
        let was_up = link_exists();
        let probe = probe_warp_ports(&mut resp, &ports);
        save_config(&resp)?;
        if let Err(e) = probe {
            if was_up { up(None)?; } else if link_exists() { down()?; }
            return Err(format!("WARP registered, but the connection test failed: {e}"));
        }
    }
    if use_warp {
        println!("using Cloudflare WARP ({}, tunnel address {})", resp.endpoint, resp.client_address);
        println!("WARP is a free Cloudflare service; its terms apply: https://www.cloudflare.com/application/terms/");
    } else {
        println!("paired with {} (tunnel address {})", resp.endpoint, resp.client_address);
    }
    if link_exists() {
        up(None)?;
    }
    Ok(())
}

fn unpair() -> Result<(), String> {
    down()?;
    if let Some(a) = fs::read(warp_path()).ok().and_then(|r| serde_json::from_slice::<warp::Account>(&r).ok()) {
        if let Err(e) = warp_delete(&a) {
            eprintln!("warning: could not delete the WARP registration: {e}");
        }
    }
    for p in [config_path(), key_path(), warp_path()] {
        if p.exists() {
            fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    println!("unpaired (if you used your own server, also run there: sideroute-server revoke <name>)");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let euid = fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u32>().ok()));
    if euid != Some(0) {
        eprintln!("sideroute-helper must run as root (sudo {HELPER} ...)");
        return ExitCode::from(1);
    }
    if let Ok(caller) = env::var("PKEXEC_UID") {
        if !caller.parse::<u32>().is_ok_and(|uid| Path::new(&format!("/etc/sudoers.d/sideroute-uid-{uid}")).is_file())
            || args.len() != 2 || args[1] != "pair" {
            eprintln!("only the installed desktop account can pair with pkexec");
            return ExitCode::FAILURE;
        }
    }
    // Serialize privileged changes across CLI, KWin, and desktop requests.
    let dir = config_dir();
    if !dir.exists() && matches!(args.get(1).map(String::as_str), Some("pair")) {
        if let Err(e) = fs::create_dir_all(&dir) {
            eprintln!("configuration: {e}");
            return ExitCode::FAILURE;
        }
    }
    let lock = fs::File::open(&dir);
    if let Ok(file) = &lock {
        if let Err(e) = file.lock() {
            eprintln!("configuration lock: {e}");
            return ExitCode::FAILURE;
        }
    } else if args.get(1).is_some_and(|a| a != "status" && a != "kill-sockets") {
        if args.get(1).is_some_and(|a| a == "down") && !dir.exists() {
            return ExitCode::SUCCESS;
        }
        eprintln!("not paired");
        return ExitCode::FAILURE;
    }
    if matches!(args.get(1).map(String::as_str), Some("pair" | "unpair" | "up" | "down")) && link_exists() {
        let own = fs::read(key_path()).ok().and_then(|k| run_stdin("wg", &["pubkey"], &k).ok());
        if own.is_none() || own != run("wg", &["show", IFACE, "public-key"]).ok() {
            eprintln!("interface {IFACE} belongs to another VPN");
            return ExitCode::FAILURE;
        }
    }
    let res = match args.get(1).map(String::as_str) {
        Some("up") => {
            // --cgroup is for tests and manual use by root; never through the sudo rule
            let extra = args.iter().position(|a| a == "--cgroup").and_then(|i| args.get(i + 1)).cloned();
            if extra.is_some() && sudo_uid().is_some() {
                Err("--cgroup is not allowed through sudo".into())
            } else {
                up(extra)
            }
        }
        Some("down") => down(),
        Some("status") => status(),
        Some("kill-sockets") => kill_sockets(&args[2..]),
        Some("pair") => pair(args.get(2)),
        Some("unpair") => unpair(),
        _ => {
            eprintln!("usage: sideroute-helper up | down | status | kill-sockets PID... | pair [CODE|warp] | unpair");
            return ExitCode::from(2);
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PairResponse {
        PairResponse {
            server_public_key: "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=".into(),
            endpoint: "203.0.113.5:51820".into(),
            client_address: "10.77.0.2/32".into(),
            server_address: "10.77.0.1".into(),
            dns: vec!["1.1.1.1".into()],
            allowed_ips: vec!["0.0.0.0/0".into()],
            mtu: 1280,
            persistent_keepalive: 25,
        }
    }

    #[test]
    fn rejects_hostile_server_values() {
        assert!(validate(&sample()).is_ok());
        assert!(validate(&PairResponse { allowed_ips: vec!["10.0.0.0/8".into()], ..sample() }).is_err());
        assert!(validate(&PairResponse { endpoint: "example.org:0".into(), ..sample() }).is_err());
        assert!(validate(&PairResponse { client_address: "10.0.0.1/8".into(), ..sample() }).is_err());
        assert!(validate(&PairResponse { dns: vec!["1.1.1.1; flush ruleset".into()], ..sample() }).is_err());
        assert!(validate(&PairResponse { endpoint: "a b:1".into(), ..sample() }).is_err());
        assert!(validate(&PairResponse { client_address: "10.0.0.2".into(), ..sample() }).is_err());
    }

    #[test]
    fn ruleset_excludes_endpoint_before_marking() {
        let r = nft_ruleset(&sample(), ("203.0.113.5".parse().unwrap(), 51820), &["user.slice/x/app.slice/app-sideroute.slice".into()]);
        let ep = r.find("ip daddr 203.0.113.5 udp dport 51820 return").unwrap();
        let mark = r.find("goto selected").unwrap();
        assert!(ep < mark);
        assert!(r.contains("level 4 \"user.slice/x/app.slice/app-sideroute.slice\""));
        assert!(r.contains(sideroute_client::SLICE));
    }
}
