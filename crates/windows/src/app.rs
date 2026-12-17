//! Actions shared by the tray and the command line.

use sideroute_proto::{PairResponse, PairingCode};

use crate::i18n::{t, t1};
use crate::{procs, redirect, state};

/// Pairs with an own server (`code`) or registers with Cloudflare WARP (`code` = "warp" or empty).
pub fn pair(code: &str) -> Result<String, String> {
    let _lock = state::lock()?;
    let private = state::private_key()?;
    let public = sideroute_net::public_key(&private)?;
    let old_warp = state::load_warp();
    let code = code.trim();
    let (resp, account, msg): (PairResponse, _, String) = if code.is_empty() || code.eq_ignore_ascii_case("warp") {
        let (r, account) = sideroute_net::warp_register(&public)?;

        let m = t("Cloudflare WARP is set up. Terms: https://www.cloudflare.com/application/terms/",
                  "Cloudflare WARP kuruldu. Koşullar: https://www.cloudflare.com/application/terms/");
        (r, Some(account), m.into())
    } else {
        let code: PairingCode = code.parse()?;
        let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "windows".into());
        let r = sideroute_net::request_pairing(&code, &public, &name, "windows")?;

        let m = t1("Paired with {}", "{} ile eşleştirildi", &r.endpoint);
        (r, None, m)
    };
    if !sideroute_proto::is_wg_key(&resp.server_public_key) {
        return Err("the server sent an invalid key".into());
    }
    state::save_config(&resp, account.as_ref())?;
    if let Some(old) = old_warp.filter(|old| account.as_ref().is_none_or(|new| new.id != old.id)) {
        let _ = sideroute_net::warp_delete(&old);
    }
    Ok(msg)
}

/// Applies the program list: redirection, then closing the moved programs' connections.
fn apply(old: &state::Routes, routes: &state::Routes, changed: &[String]) -> Result<usize, String> {
    routes.save()?;
    if let Err(e) = redirect::apply(&routes.names(), state::SOCKS_PORT) {
        old.save()?;
        let _ = redirect::apply(&old.names(), state::SOCKS_PORT);
        return Err(e);
    }
    // Restarting the filter also exposed unchanged programs to direct TCP.
    let mut affected = routes.names();
    affected.extend_from_slice(changed);
    Ok(reconnect(&affected))
}

/// A selected program may already have established direct connections before
/// the tray started at logon, or while the redirector was being recovered.
/// Snapshot once and close only those programs' established Internet sockets.
fn reconnect(names: &[String]) -> usize {
    let pids = procs::all_processes().into_iter().filter_map(|(pid, _, exe)| {
        if names.contains(&exe) { return Some(pid); }
        // Only query the full path for candidate helpers. A sibling app
        // running an unrelated Update.exe must keep its own TCP sessions.
        let mut helpers = names.iter().filter(|n| n.rsplit_once('\\').is_some_and(|(_, file)| file.to_lowercase() == exe));
        let first = helpers.next()?;
        let path = procs::image_path(pid)?;
        (first.eq_ignore_ascii_case(&path) || helpers.any(|n| n.eq_ignore_ascii_case(&path))).then_some(pid)
    }).collect();
    procs::close_connections(&pids)
}

fn restore_filter(names: &[String]) -> Result<(), String> {
    redirect::apply(names, state::SOCKS_PORT)?;
    reconnect(names);
    Ok(())
}

/// Adds the program to the tunnel, or removes it. Returns whether it is tunneled now.
pub fn toggle(exe: &str) -> Result<bool, String> {
    let exe = exe.trim().to_lowercase();
    let exe = if exe.ends_with(".exe") { exe } else { format!("{exe}.exe") };
    if !procs::allowed(&exe) {
        return Err(t1("Cannot route {}. Choose an application window or enter its .exe name.",
                     "{} tünele alınamıyor. Bir uygulama penceresi seç veya .exe adını gir.", &exe));
    }
    let _lock = state::lock()?;
    let old = state::Routes::load()?;
    let mut routes = old.clone();
    let (apps, related) = (&mut routes.apps, &mut routes.related);
    let mut changed = vec![exe.clone()];
    let now = if let Some(i) = apps.iter().position(|a| *a == exe) {
        apps.remove(i);
        routes.images.remove(&exe);
        changed.extend(related.remove(&exe).unwrap_or_default());
        false
    } else {
        apps.push(exe.clone());
        if let Some(path) = procs::pids_of(&exe).into_iter().find_map(procs::image_path) {
            routes.images.insert(exe.clone(), path);
        }
        // like on Linux, the whole program goes: also what it started under other names
        let mut kids: Vec<String> = procs::helpers(&exe);
        kids.sort();
        kids.dedup();
        if !kids.is_empty() {
            crate::log::log(&format!("{exe}: also routing {} helpers", kids.len()));
            changed.extend(kids.clone());
            related.insert(exe.clone(), kids);
        }
        true
    };
    apply(&old, &routes, &changed)?;
    Ok(now)
}

/// Every program back to a direct connection.
pub fn off() -> Result<(), String> {
    let _lock = state::lock()?;
    let apps = state::redirected_names();
    redirect::stop()?;
    state::Routes::default().save()?;
    reconnect(&apps);
    Ok(())
}

/// Restore filtering before the first handshake.
pub fn restore() -> Result<(), String> {
    let _lock = state::lock()?;
    let names = state::Routes::load()?.names();
    if names.is_empty() {
        return redirect::stop();
    }
    restore_filter(&names)
}

/// Stops redirecting (when quitting) but keeps the list for the next start.
pub fn off_keep_list() -> Result<(), String> {
    let _lock = state::lock()?;
    redirect::stop()?;
    reconnect(&state::redirected_names());
    Ok(())
}

/// A launcher can create a helper after the user selects it. Remember the
/// helper for subsequent launches too, just like helpers present on toggle.
pub fn reconcile() -> Result<(), String> {
    let _lock = state::lock()?;
    let old = state::Routes::load()?;
    if old.apps.is_empty() { return Ok(()); }
    let mut routes = old.clone();
    let mut added = Vec::new();
    for app in &old.apps {
        for name in procs::helpers(app) {
            let kids = routes.related.entry(app.clone()).or_default();
            if !kids.contains(&name) {
                kids.push(name.clone());
                added.push(name);
            }
        }
    }
    if !added.is_empty() {
        apply(&old, &routes, &added)?;
    } else if redirect::state_name() != "running" {
        restore_filter(&old.names())?;
    }
    Ok(())
}
