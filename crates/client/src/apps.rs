//! User-owned choices. No desktop metadata or saved path is ever executed.
use super::*;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::mpsc;

pub type Choices = BTreeMap<String, String>;

fn file() -> Result<PathBuf, String> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("no home directory")?;
    Ok(config.join("sideroute/apps.json"))
}

pub fn load() -> Result<Choices, String> {
    match fs::read(file()?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Choices::new()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn save(choices: &Choices) -> Result<(), String> {
    let path = file()?;
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        serde_json::to_writer(&mut f, choices)?;
        f.sync_all()?;
        fs::rename(tmp, path)
    };
    write().map_err(|e| e.to_string())
}

#[derive(Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    pub pid: u32,
    pub routed: bool,
}

pub fn identity(pid: u32) -> Option<(String, String)> {
    let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let path = exe.to_str()?.trim_end_matches(" (deleted)");
    let name = Path::new(path).file_name()?.to_str()?.to_owned();
    if let Some(rest) = path.strip_prefix("/snap/") {
        let (package, rest) = rest.split_once('/')?;
        let (_, binary) = rest.split_once('/')?;
        return Some((format!("snap:{package}/{binary}"), name));
    }
    if path.contains("/.mount_") {
        let vars = fs::read(format!("/proc/{pid}/environ")).ok()?;
        let image = vars.split(|b| *b == 0).find_map(|v| v.strip_prefix(b"APPIMAGE="))?;
        return Some((format!("image:{}", std::str::from_utf8(image).ok()?), name));
    }
    if let Ok(info) = fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")) {
        let app = info.lines().find_map(|l| l.strip_prefix("name="))?;
        return Some((format!("flatpak:{app}"), app.rsplit('.').next()?.to_string()));
    }
    // Never remember a shared launcher or interpreter as the application.
    if matches!(
        name.as_str(),
        "bwrap"
            | "flatpak"
            | "snap"
            | "snap-confine"
            | "env"
            | "sh"
            | "bash"
            | "dash"
            | "zsh"
            | "fish"
            | "java"
            | "node"
            | "perl"
            | "ruby"
            | "electron"
            | "systemd"
            | "sideroute"
            | "plasmashell"
            | "gnome-shell"
            | "kwin_wayland"
            | "kwin_x11"
    ) || name.starts_with("python")
    {
        return None;
    }
    Some((path.to_owned(), name))
}

pub fn running() -> Vec<App> {
    // Only visit app.slice. A desktop launch should not require inspecting
    // every process on the machine (or even unrelated user services).
    fn collect(group: &str, me: u32, scopes: &mut BTreeMap<String, Vec<u32>>) {
        let Ok(dir) = fs::read_dir(format!("/sys/fs/cgroup/{group}")) else {
            return;
        };
        for entry in dir.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(unit) = entry.file_name().into_string() else {
                continue;
            };
            let scope = format!("{group}/{unit}");
            if unit.ends_with(".slice") {
                collect(&scope, me, scopes);
            } else if unit != HOLDER
                && (unit.ends_with(".scope")
                    || (unit.ends_with(".service") && (unit.starts_with("app-") || in_tunnel(&scope))))
            {
                let pids = procs(&scope)
                    .into_iter()
                    .filter(|pid| fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() == me))
                    .collect();
                scopes.insert(scope, pids);
            }
        }
    }
    let mut scopes = BTreeMap::new();
    collect(app_root().trim_end_matches('/'), uid(), &mut scopes);
    scopes
        .into_iter()
        .filter_map(|(scope, mut pids)| {
            pids.sort_unstable();
            let mut iter = pids.into_iter();
            let mut pid = iter.next()?;
            // The outer bubblewrap processes have no application identity.
            while matches!(comm(pid).as_str(), "bwrap" | "flatpak") {
                pid = iter.next()?;
            }
            let (id, name) = identity(pid)?;
            Some(App {
                id,
                name,
                pid,
                routed: in_tunnel(&scope),
            })
        })
        .collect()
}

// UnitNew often precedes execve. Retry after the launcher has handed over,
// and periodically reconcile missed signals and user-manager restarts.
pub fn watch() {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let listen = || -> zbus::Result<()> {
            let bus = zbus::blocking::Connection::session()?;
            let manager = zbus::blocking::Proxy::new(
                &bus,
                "org.freedesktop.systemd1",
                "/org/freedesktop/systemd1",
                "org.freedesktop.systemd1.Manager",
            )?;
            let events = manager.receive_signal("UnitNew")?;
            manager.call::<_, _, ()>("Subscribe", &())?;
            for event in events {
                if let Ok((unit, _)) = event.body().deserialize::<(String, zbus::zvariant::OwnedObjectPath)>() {
                    if (unit.ends_with(".scope") || unit.starts_with("app-"))
                        && !unit.starts_with("tunnel-")
                        && !unit.starts_with("direct-")
                    {
                        let _ = tx.try_send(());
                    }
                }
            }
            Ok(())
        };
        loop {
            let _ = listen();
            thread::sleep(Duration::from_secs(10));
        }
    });
    let mut retries: u8 = 0;
    loop {
        if load().is_ok_and(|c| !c.is_empty()) {
            let _ = call("Reconcile", None);
        }
        let delay = match retries {
            3 => 5,
            2 => 35,
            1 => 250,
            _ => 4000,
        };
        retries = if rx.recv_timeout(Duration::from_millis(delay)).is_ok() {
            3
        } else {
            retries.saturating_sub(1)
        };
    }
}
