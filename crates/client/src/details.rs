use super::*;
use std::net::IpAddr;

fn route(remote: &str, selected: bool) -> &'static str {
    if !selected {
        return local("direct", "doğrudan");
    }
    let Some((addr, port)) = remote.rsplit_once(':') else {
        return "?";
    };
    if port == "*" {
        return local("by destination", "hedefe göre");
    }
    let addr = addr.trim_matches(['[', ']']).split('%').next().unwrap();
    let Ok(ip) = addr.parse::<IpAddr>() else {
        return "?";
    };
    match ip.to_canonical() {
        IpAddr::V4(v)
            if port != "53"
                && (v.is_loopback()
                    || v.is_private()
                    || v.is_link_local()
                    || v.is_multicast()
                    || v.is_broadcast()
                    || v.octets()[0] == 0
                    || v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64) =>
        {
            local("direct", "doğrudan")
        }
        IpAddr::V6(v) if v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local() => {
            local("direct", "doğrudan")
        }
        IpAddr::V6(_) => local("blocked", "engelli"),
        _ => local("tunnel", "tünel"),
    }
}

pub fn show() -> Result<(), String> {
    let mut apps = apps::running();
    apps.sort_by_key(|a| (!a.routed, a.id.clone()));
    let mut args = vec!["kill-sockets", "--inspect"];
    let ids: Vec<_> = apps
        .iter()
        .flat_map(|app| app.pids.iter().map(u32::to_string))
        .collect();
    args.extend(ids.iter().map(String::as_str));
    let mut sockets = BTreeMap::<u32, Vec<String>>::new();
    for line in helper(&args)?.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if let [pid, proto, src, dst, selected] = fields[..] {
            if let Ok(pid) = pid.parse() {
                let via = route(dst, selected == "true");
                sockets
                    .entry(pid)
                    .or_default()
                    .push(format!("      {proto}  {src} → {dst}  · {via}"));
            }
        }
    }
    let mut last = String::new();
    for app in apps {
        if last != app.id {
            println!("\n{}  ·  {}", app.name, app.id);
            last = app.id;
        }
        let via = if app.routed {
            local("tunnel", "tünel")
        } else {
            local("direct", "doğrudan")
        };
        for pid in app.pids {
            println!("  {}  ({pid})  · {via}", comm(pid));
            for line in sockets.get(&pid).into_iter().flatten() {
                println!("{line}")
            }
        }
    }
    Ok(())
}
