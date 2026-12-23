//! Files in `%ProgramData%\Sideroute` (the installer restricts the folder to SYSTEM and
//! Administrators): the tunnel configuration, the private key and the list of tunneled programs.

use std::fs;
use std::path::PathBuf;

use sideroute_proto::{PairResponse, warp};

/// Local SOCKS5 port ProxiFyre hands the tunneled programs' traffic to.
pub const SOCKS_PORT: u16 = 40871;

pub fn dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Sideroute")
}

fn path(name: &str) -> PathBuf {
    dir().join(name)
}

pub(crate) fn write(name: &str, data: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir()).map_err(|e| format!("{}: {e}", dir().display()))?;
    let tmp = path(&format!("{name}.tmp"));
    use std::io::Write;
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(data).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, path(name)).map_err(|e| format!("{}: {e}", path(name).display()))
}

pub fn load_config() -> Result<PairResponse, String> {
    let raw = fs::read(path("client.json")).map_err(|_| "not paired yet".to_string())?;
    serde_json::from_slice(&raw).map_err(|e| format!("client.json: {e}"))
}

// Keep the account and endpoint in one atomic replacement. A null account
// explicitly means an own server, even if an old warp.json remains on disk.
pub fn save_config(c: &PairResponse, account: Option<&warp::Account>) -> Result<(), String> {
    let mut value = serde_json::to_value(c).map_err(|e| e.to_string())?;
    value["warp"] = serde_json::to_value(account).map_err(|e| e.to_string())?;
    write("client.json", &serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?)?;
    let _ = fs::remove_file(path("warp.json"));
    Ok(())
}

/// The private key, created on first use. It never leaves this computer.
pub fn private_key() -> Result<String, String> {
    match fs::read_to_string(path("private.key")) {
        Ok(k) => {
            sideroute_net::public_key(&k)?;
            return Ok(k.trim().to_string());
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path("client.json").exists() => {}
        Err(e) => return Err(format!("private.key: {e}")),
    }
    let (private, _) = sideroute_net::generate_keypair()?;
    write("private.key", private.as_bytes())?;
    Ok(private)
}

pub fn load_warp() -> Option<warp::Account> {
    let client: serde_json::Value = serde_json::from_slice(&fs::read(path("client.json")).ok()?).ok()?;
    match client.get("warp") {
        Some(value) => serde_json::from_value(value.clone()).ok(),
        None => serde_json::from_slice(&fs::read(path("warp.json")).ok()?).ok(),
    }
}

// One transaction across tray workers and CLI processes. Windows releases
// the handle even when a process crashes.
pub fn lock() -> Result<fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    for _ in 0..400 {
        match fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path("state.lock")) {
            Ok(f) => return Ok(f),
            Err(e) if e.raw_os_error() == Some(32) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(format!("state.lock: {e}")),
        }
    }
    Err(crate::i18n::t("Settings are busy. Try again.", "Ayarlar kullanımda. Tekrar dene.").into())
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Routes {
    pub apps: Vec<String>,
    /// Last observed local image for the icon and description after reboot.
    /// Also validates the saved scope against the path that produced it.
    #[serde(default)]
    pub images: std::collections::BTreeMap<String, String>,
    pub related: std::collections::BTreeMap<String, Vec<String>>,
}

fn read<T: serde::de::DeserializeOwned + Default>(name: &str) -> Result<T, String> {
    match fs::read(path(name)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{name}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

impl Routes {
    pub fn load() -> Result<Self, String> {
        let mut routes: Self = if path("routes.json").try_exists().map_err(|e| e.to_string())? {
            read("routes.json")?
        } else {
            Self { apps: read("apps.json")?, related: read("related.json")?, ..Self::default() }
        };
        // Older releases stored only helper basenames. Rediscover those from
        // live process trees instead of routing every Update.exe on the PC.
        for paths in routes.related.values_mut() {
            paths.retain(|p| !crate::procs::allowed(p));
        }
        if routes.apps.iter().any(|a| !crate::procs::allowed(a) && !routes.images.get(a).is_some_and(|p|
            crate::scope::local(p) && crate::procs::allowed(crate::scope::file(p)) && crate::scope::rule(p) == *a)) ||
            routes.related.values().flatten().any(|p| !crate::procs::helper_path(p)) {
            return Err(crate::i18n::t("Invalid app list. Choose Route all apps directly to reset it.",
                                      "Uygulama listesi geçersiz. Sıfırlamak için Tüm uygulamaları doğrudan bağla seçeneğini kullan.").into());
        }
        Ok(routes)
    }

    pub fn save(&self) -> Result<(), String> {
        write("routes.json", &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names = self.apps.clone();
        for app in &self.apps {
            // Keep ownership metadata, but do not reload the filter for
            // a child already covered by a selected install directory.
            names.extend(self.related.get(app).into_iter().flatten()
                .filter(|path| !self.apps.iter().any(|rule| crate::scope::covers(rule, path)))
                .cloned());
        }
        names.sort();
        names.dedup();
        names
    }
}

// Read-only views. Changes and service restores must use the fallible loader.
pub fn apps() -> Vec<String> { Routes::load().unwrap_or_default().apps }
pub fn redirected_names() -> Vec<String> { Routes::load().unwrap_or_default().names() }

#[test]
fn route_snapshot_rejects_partial_writes_and_excludes_orphans() {
    assert!(serde_json::from_str::<Routes>(r#"{"apps":["a.exe"]}"#).is_err());
    let routes: Routes = serde_json::from_str(r#"{"apps":["a.exe","b.exe"],"related":{"a.exe":["b.exe"],"c.exe":["orphan.exe"]}}"#).unwrap();
    assert_eq!(routes.names(), ["a.exe", "b.exe"]);
}

#[test]
fn keep_helper_ownership_without_redundant_rules() {
    let dir = r"C:\Apps\One\".to_owned();
    let mut routes = Routes::default();
    routes.apps = vec![dir.clone(), "launcher.exe".into()];
    let helper = r"C:\Apps\One\Voice.exe".to_owned();
    routes.related.insert("launcher.exe".into(), vec![helper.clone()]);
    assert_eq!(routes.names(), [dir, "launcher.exe".into()]);
    routes.apps.remove(0);
    assert_eq!(routes.names(), [helper, "launcher.exe".into()]);
}
