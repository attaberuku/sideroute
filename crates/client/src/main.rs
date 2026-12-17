//! sideroute: move running apps into the WireGuard tunnel and back, without restarting them.
//!
//! ```text
//! sideroute toggle <PID|NAME>   move an app into the tunnel, or back out
//! sideroute run <COMMAND...>    start a program inside the tunnel
//! sideroute status              tunnel state and tunneled apps
//! sideroute off                 move every app back out and stop the tunnel
//! sideroute pair [CODE|warp]    pair with a server, or use Cloudflare WARP (asks for the sudo password)
//! sideroute daemon              session D-Bus service (started on demand by D-Bus/systemd)
//! ```
//!
//! An app's whole process tree is moved (via the systemd user manager, no root needed) into
//! `app.slice/app-sideroute.slice`; the root helper routes that cgroup through the tunnel. Existing
//! connections are closed so the app reconnects, now through the tunnel.

mod apps;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

use sideroute_client::{BUS_NAME, HELPER, HOLDER, OBJECT_PATH, SLICE, cgroup_of, tunnel_cgroup, user_root};
use zbus::zvariant::Value;
use zbus::{Connection, interface};

fn uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}

fn app_root() -> String {
    format!("{}/app.slice/", user_root(uid()))
}

fn in_tunnel(cgroup: &str) -> bool {
    cgroup.starts_with(&format!("{}/", tunnel_cgroup(uid())))
}

fn local<'a>(english: &'a str, turkish: &'a str) -> &'a str {
    let lang = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    if lang.starts_with("tr") { turkish } else { english }
}

fn notify(title: &str, body: &str, icon: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "Sideroute", "-i", icon, "--", title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Runs the root helper through the passwordless sudo rule.
fn helper(args: &[&str]) -> Result<String, String> {
    let out = Command::new("sudo")
        .env("LC_ALL", "C")
        .args(["-n", HELPER])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("sudo: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn procs(cgroup: &str) -> Vec<u32> {
    fs::read_to_string(format!("/sys/fs/cgroup/{cgroup}/cgroup.procs"))
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect()
}

fn parent(pid: u32) -> Option<u32> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // "pid (comm) state ppid ...": comm may contain spaces and parentheses, so split after the last ')'
    s.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

fn comm(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_else(|_| pid.to_string())
}

fn all_pids() -> Vec<u32> {
    fs::read_dir("/proc")
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
        .unwrap_or_default()
}

/// All processes of the app that owns `pid`: walk up to the topmost process of the app (stopping
/// at the user's systemd), take all its descendants, then every other process in the app cgroups
/// those live in. Browsers (Chromium, Brave, ...) run helpers such as the network service in
/// cgroups of their own.
fn app_processes(pid: u32) -> Vec<u32> {
    let root = app_root();
    let me = uid();
    let in_apps = |p: u32| fs::metadata(format!("/proc/{p}")).is_ok_and(|m| m.uid() == me) && cgroup_of(p).map(|c| c.starts_with(&root)).unwrap_or(false);
    let parents: HashMap<u32, u32> = all_pids().into_iter().filter_map(|p| Some((p, parent(p)?))).collect();

    let mut top = pid;
    while let Some(&pp) = parents.get(&top) {
        if pp <= 1 || !in_apps(pp) || cgroup_of(pp) != cgroup_of(top) || matches!(comm(pp).as_str(), "systemd" | "plasmashell" | "gnome-shell" | "klauncher" | "kdeinit5" | "konsole" | "bash" | "zsh" | "fish") {
            break;
        }
        top = pp;
    }
    let mut set: HashSet<u32> = HashSet::from([top]);
    loop {
        let before = set.len();
        for (&p, pp) in &parents {
            if set.contains(pp) {
                set.insert(p);
            }
        }
        if set.len() == before {
            break;
        }
    }
    let cgroups: HashSet<String> = set
        .iter()
        .filter_map(|&p| cgroup_of(p).ok())
        .filter(|c| c.starts_with(&root) && !c.ends_with(HOLDER))
        .collect();
    for c in &cgroups {
        if !procs(c).iter().any(|&p| matches!(comm(p).as_str(), "konsole" | "bash" | "fish" | "zsh" | "gnome-terminal-" | "kitty")) {
            set.extend(procs(c));
        }
    }
    let mut v: Vec<u32> = set.into_iter().filter(|&p| in_apps(p)).collect();
    v.sort_unstable();
    v
}

/// Processes currently in the tunnel slice (excluding the holder).
fn tunneled() -> Vec<u32> {
    fn walk(dir: &Path, out: &mut Vec<u32>) {
        if dir.ends_with(HOLDER) {
            return;
        }
        if let Ok(s) = fs::read_to_string(dir.join("cgroup.procs")) {
            out.extend(s.split_whitespace().filter_map(|x| x.parse::<u32>().ok()));
        }
        if let Ok(d) = fs::read_dir(dir) {
            for e in d.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(&e.path(), out);
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(&Path::new("/sys/fs/cgroup").join(tunnel_cgroup(uid())), &mut v);
    v
}

struct Service {
    bus: Connection,
    paused: bool,
    ready: bool,
}

impl Service {
    async fn systemd<B>(&self, method: &str, body: &B) -> zbus::Result<()>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.bus
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                method,
                body,
            )
            .await
            .map(|_| ())
    }

    /// Makes sure the slice exists (holder unit) and the root side is up. Called on every move into
    /// the tunnel because the slice (and with it the cgroup the rules point at) may have been recreated.
    async fn ensure_up(&self) -> Result<(), String> {
        self.systemd("StartUnit", &(HOLDER, "replace")).await.map_err(|e| e.to_string())?;
        let path = Path::new("/sys/fs/cgroup").join(tunnel_cgroup(uid()));
        for _ in 0..50 {
            if path.is_dir() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !path.is_dir() { return Err("tunnel slice did not start".into()); }
        helper(&["up"]).map(|_| ())
    }

    async fn move_to(&self, pids: &[u32], slice: &str, name: &str) -> zbus::Result<String> {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let tunnel = slice == SLICE;
        let unit = format!("{}-{clean}-{ms}.scope", if tunnel { "tunnel" } else { "direct" });
        let description = format!("{name} ({})", if tunnel { "Sideroute" } else { "direct" });
        let props: Vec<(&str, Value)> = vec![
            ("PIDs", Value::from(pids.to_vec())),
            // Allow AttachProcessesToUnit to collect late forks.
            ("Delegate", Value::from(true)),
            ("Slice", Value::from(slice)),
            ("Description", Value::from(description.as_str())),
        ];
        let aux: Vec<(&str, Vec<(&str, Value)>)> = vec![];
        self.systemd("StartTransientUnit", &(unit.as_str(), "fail", props, aux)).await?;
        // StartTransientUnit returns a job path before the PIDs have moved.
        for _ in 0..1500 {
            if pids.iter().all(|&p| cgroup_of(p).map_or(true, |c| c.ends_with(&unit))) {
                return Ok(unit);
            }
            thread::sleep(Duration::from_millis(2));
        }
        Err(zbus::Error::Failure("systemd could not move all processes; check the application sandbox".into()))
    }

    fn kill_sockets(pids: &[u32]) {
        let ids: Vec<String> = pids.iter().map(u32::to_string).collect();
        let mut args = vec!["kill-sockets"];
        args.extend(ids.iter().map(String::as_str));
        if let Err(e) = helper(&args) {
            eprintln!("kill-sockets: {e}");
        }
    }

    async fn apply(&mut self, app: &apps::App, enable: bool) -> Result<(), String> {
        let source = cgroup_of(app.pid)?;
        let mut pids = app_processes(app.pid);
        if !pids.contains(&app.pid) || apps::identity(app.pid).is_none_or(|(id, _)| id != app.id) {
            return Err("program exited".into());
        }
        let dedicated = source.ends_with(".scope") && procs(&source).iter().all(|p| pids.contains(p));
        let unit = self.move_to(&pids, if enable { SLICE } else { "app.slice" }, &app.name)
            .await.map_err(|e| e.to_string())?;
        // A browser can fork (and reparent) a helper between the process
        // snapshot and the move. Drain only the original, dedicated scope.
        if dedicated {
            for _ in 0..4 {
                let late: Vec<_> = procs(&source).into_iter()
                    .filter(|p| fs::metadata(format!("/proc/{p}")).is_ok_and(|m| m.uid() == uid()))
                    .collect();
                if late.is_empty() { break; }
                let attached = self.systemd("AttachProcessesToUnit", &(unit.as_str(), "", &late)).await;
                pids.extend(late);
                if let Err(e) = attached {
                    Self::kill_sockets(&pids);
                    return Err(e.to_string());
                }
            }
        }
        Self::kill_sockets(&pids);
        Ok(())
    }

    async fn change(&mut self, id: &str, enable: bool) -> Result<(), String> {
        let mut choices = apps::load()?;
        let instances: Vec<_> = apps::running().into_iter().filter(|a| a.id == id).collect();
        if enable {
            let app = instances.first().ok_or("program exited")?;
            self.ensure_up().await?;
            self.ready = true;
            self.paused = false;
            choices.insert(id.to_string(), app.name.clone());
        } else {
            choices.remove(id);
        }
        apps::save(&choices)?;
        for app in instances {
            if app.routed != enable { self.apply(&app, enable).await?; }
        }
        Ok(())
    }

    async fn toggle_pid(&mut self, pid: u32) -> Result<&'static str, String> {
        let scope = cgroup_of(pid)?;
        let app = apps::running().into_iter().find(|a| cgroup_of(a.pid).is_ok_and(|s| s == scope))
            .ok_or("unsupported program or session process")?;
        self.change(&app.id, !app.routed).await?;
        let (title, body, icon, result) = if app.routed {
            (local("Tunnel off", "Tünel kapalı"), local("now connects directly.", "artık doğrudan bağlanıyor."), "network-wired", "direct")
        } else {
            (local("Tunnel on", "Tünel açık"), local("moved to the tunnel.", "tünele alındı."), "network-vpn", "tunnel")
        };
        notify(title, &format!("{} {body}", app.name), icon);
        Ok(result)
    }

    async fn restore(&mut self) -> Result<(), String> {
        if self.paused { return Ok(()); }
        let choices = apps::load()?;
        if choices.is_empty() { return Ok(()); }
        if !self.ready || !Path::new("/sys/fs/cgroup").join(tunnel_cgroup(uid())).is_dir() {
            self.ensure_up().await?;
            self.ready = true;
        }
        // A sandbox refusing migration must not starve other saved apps.
        let mut result = Ok(());
        for app in apps::running() {
            if !app.routed && choices.contains_key(&app.id) {
                result = result.and(self.apply(&app, true).await);
            }
        }
        result
    }
}

// Serialize selection, restore and teardown with zbus's exclusive interface lock.
#[interface(name = "io.github.attaberuku.Sideroute")]
impl Service {
    async fn toggle(&mut self, pid: i32) -> String {
        self.toggle_pid(pid as u32).await.map(str::to_string).unwrap_or_else(|e| {
            notify("Sideroute", &e, "dialog-error");
            format!("error: {e}")
        })
    }

    async fn select(&mut self, id: &str) -> String {
        self.change(id, true).await.map(|_| "ok".into()).unwrap_or_else(|e| format!("error: {e}"))
    }

    async fn forget(&mut self, id: &str) -> String {
        self.change(id, false).await.map(|_| "ok".into()).unwrap_or_else(|e| format!("error: {e}"))
    }

    async fn recover(&mut self) -> String {
        if !self.paused && (!tunneled().is_empty() || apps::load().is_ok_and(|c| !c.is_empty())) {
            self.ready = false;
            if let Err(e) = self.ensure_up().await { return format!("error: {e}"); }
            self.ready = true;
        }
        "ok".into()
    }

    async fn reconcile(&mut self) -> String {
        self.restore().await.map(|_| "ok".into()).unwrap_or_else(|e| format!("error: {e}"))
    }

    async fn resume(&mut self) -> String {
        self.paused = false;
        self.reconcile().await
    }

    async fn pause(&mut self) -> String {
        self.paused = true;
        self.shutdown().await
    }

    /// `tunnel` or `direct` for the app owning `pid`.
    async fn state(&self, pid: i32) -> String {
        match cgroup_of(pid as u32) {
            Ok(c) if in_tunnel(&c) => "tunnel".into(),
            Ok(_) => "direct".into(),
            Err(e) => format!("error: {e}"),
        }
    }

    /// Prepares the slice and the tunnel so a program can be started inside it.
    async fn prepare(&self) -> String {
        match self.ensure_up().await {
            Ok(()) => "ok".into(),
            Err(e) => format!("error: {e}"),
        }
    }

    /// Moves every app back out and stops the tunnel.
    async fn disable_all(&mut self) -> String {
        if let Err(e) = apps::save(&apps::Choices::new()) { return format!("error: {e}"); }
        self.shutdown().await
    }
}

impl Service {
    async fn shutdown(&mut self) -> String {
        self.ready = false;
        let pids = tunneled();
        let mut groups = BTreeMap::<String, Vec<u32>>::new();
        for p in pids {
            if let Ok(cg) = cgroup_of(p) { groups.entry(cg).or_default().push(p); }
        }
        for pids in groups.into_values() {
            if let Err(e) = self.move_to(&pids, "app.slice", &comm(pids[0])).await {
                return format!("error: {e}");
            }
            Self::kill_sockets(&pids);
        }
        let _ = self.systemd("StopUnit", &(HOLDER, "replace")).await;
        match helper(&["down"]) {
            Ok(_) => {
                notify(local("Tunnel off", "Tünel kapalı"), local("All programs connect directly.", "Tüm programlar doğrudan bağlanıyor."), "network-wired");
                "ok".into()
            }
            Err(e) => format!("error: {e}"),
        }
    }
}

fn call(method: &str, arg: Option<i32>) -> Result<String, String> {
    zbus::block_on(async {
        let c = Connection::session().await?;
        let m = match arg {
            Some(a) => c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(BUS_NAME), method, &(a,)).await?,
            None => c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(BUS_NAME), method, &()).await?,
        };
        m.body().deserialize::<String>()
    })
    .map_err(|e| e.to_string())
}

fn find_pid(arg: &str) -> Result<u32, String> {
    if let Ok(p) = arg.parse() {
        return Ok(p);
    }
    let root = app_root();
    let me = uid();
    all_pids()
        .into_iter()
        .filter(|&p| fs::metadata(format!("/proc/{p}")).is_ok_and(|m| m.uid() == me))
        .filter(|&p| comm(p) == arg && cgroup_of(p).is_ok_and(|c| c.starts_with(&root)))
        .min()
        .ok_or_else(|| format!("no running app named '{arg}' (process names: see `ps -u $USER -o comm=`)"))
}

fn status() -> Result<(), String> {
    match helper(&["status"]) {
        Ok(s) => println!("{s}"),
        Err(e) => println!("tunnel: unknown ({e})"),
    }
    let mut apps: BTreeMap<String, usize> = BTreeMap::new();
    for p in tunneled() {
        *apps.entry(comm(p)).or_default() += 1;
    }
    if apps.is_empty() {
        println!("apps in tunnel: none");
    } else {
        println!("apps in tunnel:");
        for (n, c) in apps {
            println!("  {n} ({c} process{})", if c == 1 { "" } else { "es" });
        }
    }
    Ok(())
}

fn pair(code: Option<&String>) -> Result<(), String> {
    let code = match code {
        Some(c) => c.clone(),
        None => {
            println!("Paste the pairing code from your server, or just press Enter to use");
            print!("Cloudflare WARP (free, no server needed): ");
            std::io::stdout().flush().ok();
            let mut s = String::new();
            std::io::stdin().read_line(&mut s).map_err(|e| e.to_string())?;
            s
        }
    };
    let code = if code.trim().is_empty() || code.trim() == "--warp" { "warp".to_string() } else { code };
    // the code goes through stdin so it does not show up in the process list
    let mut ch = Command::new("sudo").args([HELPER, "pair"]).stdin(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    ch.stdin.take().ok_or("stdin")?.write_all(code.trim().as_bytes()).map_err(|e| e.to_string())?;
    if ch.wait().map_err(|e| e.to_string())?.success() { Ok(()) } else { Err("pairing failed".into()) }
}

fn health(s: &str) -> &'static str {
    if s.contains("policy: missing") { "broken" }
    else if s.contains("paired: no") { "unpaired" }
    else if s.contains("tunnel: down") { "down" }
    else if s.contains("tunnel: connected") { "connected" }
    else if s.contains("last handshake") { "stale" }
    else if s.contains("no handshake") { "waiting" }
    else { "unknown" }
}

fn desktop_state() -> Result<(), String> {
    let s = helper(&["status"]).unwrap_or_default();
    let mut active = BTreeMap::new();
    let mut available = BTreeMap::new();
    for (id, name) in apps::load()? {
        active.insert(id, (name, 0));
    }
    let mut failed = false;
    for app in apps::running() {
        if app.routed {
            active.insert(app.id, (app.name, app.pid));
        } else if active.contains_key(&app.id) {
            failed = true;
        } else {
            available.insert(app.id, (app.name, app.pid));
        }
    }
    available.retain(|id, _| !active.contains_key(id));
    let mut state = health(&s);
    if failed || (!active.is_empty() && state == "down") { state = "broken"; }
    println!("{}", serde_json::json!({
        "health": state, "warp": s.contains("Cloudflare WARP"), "active": active, "available": available
    }));
    Ok(())
}

/// Keep arbitrary response text, addresses, process names and command errors out of reports.
fn trace(tunnel: bool) -> Option<(std::net::Ipv4Addr, bool)> {
    let mut cmd = if tunnel {
        let mut cmd = Command::new("systemd-run");
        cmd.args(["--user", "--scope", "--quiet", "--collect", &format!("--slice={SLICE}"), "--", "curl"]);
        cmd
    } else {
        Command::new("curl")
    };
    let out = cmd.args(["-q", "-4fsS", "--noproxy", "*", "--max-time", "8", "--max-filesize", "8192",
                        "https://www.cloudflare.com/cdn-cgi/trace"]).output().ok()?;
    if !out.status.success() { return None; }
    let s = String::from_utf8(out.stdout).ok()?;
    let ip = s.lines().find_map(|l| l.strip_prefix("ip="))?.parse().ok()?;
    Some((ip, s.lines().any(|l| matches!(l, "warp=on" | "warp=plus"))))
}

fn report() -> Result<(), String> {
    let s = helper(&["status"]).unwrap_or_default();
    let provider = if s.contains("Cloudflare WARP") { "WARP" } else if s.contains("paired: yes") { "server" } else { "unknown" };
    println!("Sideroute {} · Linux · {}\nProvider: {provider}\nTunnel: {}", env!("CARGO_PKG_VERSION"), env::consts::ARCH, health(&s));
    for line in s.lines().filter(|l| l.starts_with("traffic:") || l.starts_with("policy:")) {
        println!("{line}");
    }
    println!("Tunneled processes: {}", tunneled().len());
    let resolved = fs::read_to_string("/etc/nsswitch.conf").unwrap_or_default().lines()
        .any(|l| l.starts_with("hosts:") && l.split_whitespace().any(|w| w == "resolve"));
    println!("NSS resolve module configured: {resolved} (system lookups may bypass tunnel)");
    let describe = |r: Option<(std::net::Ipv4Addr, bool)>| match r {
        Some((_, warp)) => format!("OK, IP masked, WARP={warp}"),
        None => "no answer".into(),
    };
    let direct = trace(false);
    println!("Direct HTTPS: {}", describe(direct));
    if s.contains("policy: installed") && Path::new("/sys/fs/cgroup").join(tunnel_cgroup(uid())).exists() {
        let via = trace(true);
        println!("Tunnel HTTPS: {}", describe(via));
        if let (Some((a, _)), Some((b, _))) = (direct, via) {
            println!("Same exit IP: {}", a == b);
        }
    } else {
        println!("Tunnel HTTPS: skipped (route a program first)");
    }
    Ok(())
}

/// WireGuard roams automatically. Re-resolve hostnames and restore routes if
/// connectivity is still stale after resume or the interface was removed.
/// Never turn the tunnel off as part of recovery.
fn recover() {
    loop {
        thread::sleep(Duration::from_secs(60));
        if tunneled().is_empty() && apps::load().is_ok_and(|c| c.is_empty()) { continue; }
        let Ok(s) = helper(&["status"]) else { continue };
        if matches!(health(&s), "broken" | "down" | "stale" | "waiting") {
            let _ = call("Recover", None);
        }
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: sideroute <command>\n\n\
         \x20 toggle <PID|NAME>   move a running app into the tunnel, or back out\n\
         \x20 run <COMMAND...>    start a program inside the tunnel\n\
         \x20 status              tunnel state and tunneled apps\n\x20 report              private troubleshooting report\n\x20 uninstall           remove the client and pairing\n\
         \x20 off                 move every app back out and stop the tunnel\n\
         \x20 pair [CODE|warp]    pair with your server, or use Cloudflare WARP (no server)\n\
         \x20 daemon              D-Bus service (started automatically)"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let res: Result<(), String> = match args.get(1).map(String::as_str) {
        Some("daemon") => zbus::block_on(async {
            let bus = Connection::session().await.map_err(|e| format!("session D-Bus: {e}"))?;
            let _conn = zbus::connection::Builder::session()
                .and_then(|b| b.name(BUS_NAME))
                .and_then(|b| b.serve_at(OBJECT_PATH, Service { bus, paused: false, ready: false }))
                .map_err(|e| e.to_string())?
                .build()
                .await
                .map_err(|e| format!("cannot own {BUS_NAME}: {e}"))?;
            thread::spawn(recover);
            thread::spawn(apps::watch);
            std::future::pending::<()>().await;
            Ok(())
        }),
        Some("toggle") => match args.get(2) {
            Some(a) => find_pid(a).and_then(|p| call("Toggle", Some(p as i32))).and_then(|r| {
                println!("{r}");
                if r == "rejected" || r.starts_with("error") { Err("toggle failed".into()) } else { Ok(()) }
            }),
            None => return usage(),
        },
        Some("run") if args.len() > 2 => match call("Prepare", None) {
            Ok(r) if r == "ok" => {
                let err = Command::new("systemd-run")
                    .args(["--user", "--scope", "--quiet", "--collect", &format!("--slice={SLICE}"), "--"])
                    .args(&args[2..])
                    .exec();
                Err(format!("systemd-run: {err}"))
            }
            Ok(r) => Err(r),
            Err(e) => Err(e),
        },
        Some("status") => status(),
        Some("desktop-state") => desktop_state(),
        Some("report") => report(),
        Some("uninstall") => Err(Command::new("bash").args(["/usr/local/share/sideroute/install.sh", "--uninstall", "--purge"]).exec().to_string()),
        Some(method @ ("forget" | "select")) if args.len() == 3 => zbus::block_on(async {
            let c = Connection::session().await?;
            c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(BUS_NAME), if method == "forget" { "Forget" } else { "Select" }, &(&args[2],)).await?.body().deserialize::<String>()
        }).map_err(|e| e.to_string()).and_then(|r| if r == "ok" { Ok(()) } else { Err(r) }),
        Some(method @ ("off" | "pause" | "resume")) => call(match method {
            "pause" => "Pause", "resume" => "Resume", _ => "DisableAll"
        }, None).and_then(|r| if r == "ok" { Ok(()) } else { Err(r) }),
        Some("pair") => pair(args.get(2)),
        Some("version" | "--version") => {
            println!("sideroute {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => return usage(),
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

    #[test]
    fn missing_policy_overrides_recent_handshake() {
        assert_eq!(health("policy: missing\ntunnel: connected (handshake 2s ago)"), "broken");
        assert_eq!(health("tunnel: up, last handshake 200s ago"), "stale");
        assert_eq!(health("paired: no"), "unpaired");
        assert_eq!(health(""), "unknown");
    }
}
