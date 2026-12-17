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
        Ok(bytes) => {
            let saved: Choices = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            Ok(saved
                .into_iter()
                .map(|(id, name)| (normalize(&id, &home()), name))
                .collect())
        }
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
    pub scope: String,
    pub pids: Vec<u32>,
    pub desktop: Option<String>,
}

// Only collapse a version when we also have a product name or a dedicated
// parent. In particular, never use the parent of an arbitrary executable.
fn version(s: &str) -> bool {
    let s = s.trim_start_matches('v');
    s.contains('.')
        && s.split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

fn product(s: &str) -> Option<&str> {
    s.match_indices(['-', '_', ' '])
        .find_map(|(i, _)| (i > 0 && version(&s[i + 1..])).then_some(&s[..i]))
}

fn image(path: &str) -> String {
    let p = Path::new(path);
    let Some(file) = p.file_stem().and_then(|n| n.to_str()) else {
        return format!("image:{path}");
    };
    let stem = file
        .trim_end_matches("-x86_64")
        .trim_end_matches("-aarch64");
    let name = product(stem).unwrap_or(stem);
    format!("appimage:{}", p.with_file_name(name).display())
}

fn native(path: &str, home: &Path) -> String {
    let p = Path::new(path);
    for channel in ["discord", "discordptb", "discordcanary"] {
        if p.starts_with(home.join(".config").join(channel))
            || p.starts_with(Path::new("/usr/share").join(channel))
            || p.starts_with(Path::new("/opt").join(channel))
            || path == format!("/usr/bin/{channel}")
            || (channel == "discord"
                && p.parent().is_some_and(|d| {
                    d.ends_with("Discord")
                        && d.join("launcher.conf").is_file()
                        && d.join("updater_bootstrap").is_file()
                }))
        {
            return format!("desktop:{channel}");
        }
    }
    // One Steam game, never steamapps/common or the library itself.
    for dir in p.ancestors().skip(1) {
        if dir.parent().is_some_and(|base| {
            base.ends_with("steamapps/common") || base.ends_with("JetBrains/Toolbox/apps")
        }) {
            return format!("root:{}", dir.display());
        }
    }
    for dir in p.ancestors().skip(1) {
        if dir == home {
            break;
        }
        let Some(base) = dir.parent() else { continue };
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(title) = product(name) {
            if title != "app" {
                return format!("versions:{}", base.join(title).display());
            }
            if base != home
                && base
                    .parent()
                    .is_some_and(|d| d != Path::new("/") && d != Path::new("/usr"))
                && ![
                    "Downloads",
                    "İndirilenler",
                    "bin",
                    "lib",
                    "lib64",
                    "share",
                    "apps",
                    "common",
                    "opt",
                    "games",
                    "SteamLibrary",
                    "steamapps",
                    "Applications",
                    "Desktop",
                    ".local",
                    ".config",
                    "tmp",
                ]
                .iter()
                .any(|n| base.ends_with(n))
            {
                return format!("versions:{}/app", base.display());
            }
        }
        if version(name)
            && (base.starts_with("/opt") && base != Path::new("/opt")
                || base.starts_with(home.join(".local/share/JetBrains/Toolbox/apps")))
        {
            return format!("root:{}", base.display());
        }
    }
    for prefix in ["/opt", "/usr/lib", "/usr/lib64", "/usr/share"] {
        if let Ok(rel) = p.strip_prefix(prefix) {
            let Some(first) = rel.iter().next() else {
                continue;
            };
            if first.to_str().is_some_and(shared) {
                continue;
            }
            let dir = Path::new(prefix).join(first);
            // Require evidence of a private distribution. /opt/vendor,
            // /usr/lib/<multiarch> and shared runtimes are not apps.
            if dir.join("resources/app.asar").is_file()
                || dir.join("omni.ja").is_file()
                || dir.join("chrome-sandbox").is_file()
            {
                return format!("root:{}", dir.display());
            }
        }
    }
    // An entry whose ID is the executable's own basename can be
    // recovered for legacy selections even when no process is alive.
    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
        if !shared(name) && desktop_matches(name, p, home) {
            return format!("desktop:{name}");
        }
    }
    path.to_owned()
}

fn desktop_matches(id: &str, exe: &Path, home: &Path) -> bool {
    [
        home.join(".local/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ]
    .iter()
    .find_map(|dir| fs::read_to_string(dir.join(format!("{id}.desktop"))).ok())
    .and_then(|entry| {
        entry.lines().find_map(|line| {
            line.strip_prefix("Exec=")?
                .split_whitespace()
                .next()
                .map(|v| v.trim_matches('"').to_owned())
        })
    })
    .is_some_and(|cmd| {
        let path = Path::new(&cmd);
        if path.is_absolute() {
            path == exe || fs::canonicalize(path).is_ok_and(|p| p == exe)
        } else {
            ["/usr/local/bin", "/usr/bin"]
                .iter()
                .any(|d| fs::canonicalize(Path::new(d).join(path)).is_ok_and(|p| p == exe))
        }
    })
}

fn normalize(id: &str, home: &Path) -> String {
    if let Some(path) = id.strip_prefix("image:") {
        return image(path);
    }
    if let Some(package) = id.strip_prefix("snap:") {
        return format!("snap:{}", package.split('/').next().unwrap());
    }
    if id.starts_with('/') {
        return native(id, home);
    }
    id.to_owned()
}

fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn shared(name: &str) -> bool {
    matches!(
        name,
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
            | "javaw"
            | "node"
            | "nodejs"
            | "perl"
            | "ruby"
            | "mono"
            | "dotnet"
            | "php"
            | "lua"
            | "wine"
            | "wine64"
            | "systemd"
            | "sideroute"
            | "plasmashell"
            | "gnome-shell"
            | "kwin_wayland"
            | "kwin_x11"
            | "klauncher"
            | "kdeinit5"
    ) || ["python", "electron", "pypy", "ruby", "perl", "php", "lua"]
        .iter()
        .any(|n| name.starts_with(n))
}

fn identity(pid: u32) -> Option<(String, String)> {
    let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let path = exe.to_str()?.trim_end_matches(" (deleted)");
    let name = Path::new(path).file_name()?.to_str()?.to_owned();
    if let Some(rest) = path.strip_prefix("/snap/") {
        let (package, _) = rest.split_once('/')?;
        return Some((format!("snap:{package}"), package.into()));
    }
    if path.contains("/.mount_") {
        let vars = fs::read(format!("/proc/{pid}/environ")).ok()?;
        let path = vars
            .split(|b| *b == 0)
            .find_map(|v| v.strip_prefix(b"APPIMAGE="))?;
        let id = image(std::str::from_utf8(path).ok()?);
        let name = Path::new(&id).file_name()?.to_str()?.to_owned();
        return Some((id, name));
    }
    if let Ok(info) = fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")) {
        let app = info.lines().find_map(|l| l.strip_prefix("name="))?;
        return Some((
            format!("flatpak:{app}"),
            app.rsplit('.').next()?.to_string(),
        ));
    }
    let id = native(path, &home());
    if shared(&name)
        && !(id.starts_with("root:")
            && (path.contains("/JetBrains/Toolbox/apps/") || path.contains("/steamapps/common/")))
    {
        return None;
    }
    Some((id, name))
}

// Keep the desktop ID in the standard app-<id>-<instance>.scope form.
// A deterministic suffix lets an orphaned helper retain its owner across
// daemon restarts even if the original executable has disappeared.
pub fn tag(id: &str) -> String {
    let hash = id.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("sr{hash:016x}")
}

fn desktop(unit: &str) -> Option<&str> {
    let name = unit
        .strip_suffix(".scope")
        .or_else(|| unit.strip_suffix(".service"))?;
    if let Some(rest) = name.strip_prefix(r"app-dbus\x2d") {
        return rest.split_once(r"\x2d")?.1.split('@').next();
    }
    if let Some(rest) = name.strip_prefix("dbus-") {
        return rest.split_once('-')?.1.split('@').next();
    }
    let name = name.strip_prefix("app-")?;
    let name = name
        .strip_prefix("gnome-")
        .or_else(|| name.strip_prefix("flatpak-"))
        .unwrap_or(name);
    let id = name.split(['-', '@']).next()?;
    (!id.is_empty() && !id.starts_with("dbus") && !id.starts_with("run")).then_some(id)
}

fn known_desktop(d: &str) -> bool {
    [
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        home().join(".local/share/applications"),
    ]
    .iter()
    .any(|dir| dir.join(format!("{d}.desktop")).is_file())
}

fn terminal(name: &str) -> bool {
    matches!(
        name,
        "konsole"
            | "kitty"
            | "gnome-terminal-"
            | "xterm"
            | "alacritty"
            | "wezterm-gui"
            | "foot"
            | "kgx"
            | "tilix"
    )
}

pub fn running() -> Vec<App> {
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
            } else if unit != HOLDER && (unit.ends_with(".scope") || unit.ends_with(".service")) {
                let pids = procs(&scope)
                    .into_iter()
                    .filter(|pid| fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() == me))
                    .collect();
                scopes.insert(scope, pids);
            }
        }
    }
    let choices = load().unwrap_or_default();
    let mut scopes = BTreeMap::new();
    collect(app_root().trim_end_matches('/'), uid(), &mut scopes);
    collect(
        &format!("{}/background.slice", user_root(uid())),
        uid(),
        &mut scopes,
    );
    let mut apps = Vec::new();
    for (scope, mut pids) in scopes {
        pids.sort_unstable();
        let Some(&first) = pids.first() else { continue };
        let unit = scope.rsplit('/').next().unwrap();
        let desktop = desktop(unit).map(str::to_owned);
        let remembered = choices
            .iter()
            .find(|(id, _)| unit.contains(&format!("-{}x", tag(id))));
        let Some((pid, (mut id, mut name))) = remembered
            .map(|(id, n)| (first, (id.clone(), n.clone())))
            .or_else(|| {
                // Never identify a shared shell or interpreter by a random
                // child. A packaged app can have bubblewrap wrappers.
                let pid = pids
                    .iter()
                    .copied()
                    .find(|&p| !matches!(comm(p).as_str(), "bwrap" | "flatpak"))?;
                if terminal(&comm(pid)) || desktop.as_deref() == Some("sideroute") {
                    return None;
                }
                let identity = identity(pid).or_else(|| {
                    let d = desktop.as_ref().filter(|d| known_desktop(d))?;
                    Some((format!("desktop:{d}"), d.clone()))
                })?;
                Some((pid, identity))
            })
        else {
            continue;
        };
        if let Some(d) = &desktop {
            if id.starts_with('/')
                && !choices.contains_key(&id)
                && !unit.contains(&format!("-{}x", tag(&id)))
                && known_desktop(d)
            {
                id = format!("desktop:{d}");
            }
        }
        // Generic services are only candidates for a known installation.
        // This excludes unrelated desktop infrastructure and session daemons.
        if !choices.contains_key(&id)
            && (!scope.starts_with(&app_root())
                || (unit.ends_with(".service") && !unit.starts_with("app-") && id.starts_with('/')))
        {
            continue;
        }
        if let Some(n) = id.strip_prefix("desktop:") {
            name = n.to_owned()
        }
        apps.push(App {
            id,
            name,
            pid,
            routed: in_tunnel(&scope),
            scope,
            pids,
            desktop,
        });
    }
    // Descendants in another scope (e.g. a browser network service) follow
    // their parent unless the other scope is itself a saved application.
    let owners: HashMap<_, _> = apps
        .iter()
        .enumerate()
        .flat_map(|(i, a)| a.pids.iter().map(move |&p| (p, i)))
        .collect();
    for i in 0..apps.len() {
        let mut j = i;
        for _ in 0..apps.len() {
            if choices.contains_key(&apps[j].id) {
                break;
            }
            let Some(&next) = parent(apps[j].pid).and_then(|p| owners.get(&p)) else {
                break;
            };
            if next == j || terminal(&comm(apps[next].pid)) {
                break;
            }
            j = next;
        }
        if i != j {
            apps[i].id = apps[j].id.clone();
            apps[i].name = apps[j].name.clone();
        }
    }
    apps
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
                if let Ok((unit, _)) = event
                    .body()
                    .deserialize::<(String, zbus::zvariant::OwnedObjectPath)>()
                {
                    if (unit.ends_with(".scope") || unit.ends_with(".service"))
                        && !unit
                            .rsplit_once("-sr")
                            .is_some_and(|(_, s)| s.as_bytes().get(16) == Some(&b'x'))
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
            _ => 1000,
        };
        retries = if rx.recv_timeout(Duration::from_millis(delay)).is_ok() {
            3
        } else {
            retries.saturating_sub(1)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(s: &str) -> String {
        normalize(s, Path::new("/home/test"))
    }
    #[test]
    fn desktop_units() {
        for unit in [
            "app-org.example.Probe-123.scope",
            "app-org.example.Probe@123.service",
            r"app-dbus\x2d:1.1\x2dorg.example.Probe@1.service",
            "dbus-:1.1-org.example.Probe@1.service",
        ] {
            assert_eq!(desktop(unit), Some("org.example.Probe"));
        }
    }
    #[test]
    fn updates_and_helpers() {
        for (a, b) in [
            (
                "/home/test/Foo/app-1.0/Main",
                "/home/test/Foo/app-1.1/modules/Encoder",
            ),
            (
                "/usr/share/discord/discord",
                "/home/test/.config/discord/app-1.0.175/modules/discord_voice/gpu_encoder_helper",
            ),
            (
                "/usr/share/discord/updater_bootstrap",
                "/home/test/.config/discord/phoenix-2.0.1/lib/discord_media",
            ),
            (
                "/home/test/.local/share/JetBrains/Toolbox/apps/IDE/ch-0/211.1/bin/java",
                "/home/test/.local/share/JetBrains/Toolbox/apps/IDE/ch-0/221.3/bin/IDE",
            ),
            (
                "image:/home/test/Downloads/Foo-1.0-x86_64.AppImage",
                "image:/home/test/Downloads/Foo-2.0.AppImage",
            ),
            ("snap:foo/bin/Main", "snap:foo/bin/Media"),
        ] {
            assert_eq!(id(a), id(b), "{a}");
        }
    }
    #[test]
    fn shared_directories_and_names_are_not_apps() {
        for dir in [
            "/usr/bin",
            "/usr/lib",
            "/opt",
            "/home/test",
            "/home/test/Downloads",
            "/home/test/SteamLibrary/steamapps/common",
        ] {
            assert_ne!(id(&format!("{dir}/Main")), id(&format!("{dir}/Other")));
            assert_ne!(
                id(&format!("{dir}/app-1.0/Main")),
                id(&format!("{dir}/app-1.1/Other"))
            );
        }
        assert_ne!(
            id("/home/test/Foo/app-1.0/Main"),
            id("/home/test/Bar/app-1.0/Main")
        );
        assert_ne!(
            id("/home/test/steamapps/common/Game1/bin/Main"),
            id("/home/test/steamapps/common/Game2/bin/Main")
        );
        assert!(shared("python3.14") && shared("electron38") && shared("java"));
    }
}
