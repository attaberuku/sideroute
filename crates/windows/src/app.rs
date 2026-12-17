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

        let m = t(
            "Cloudflare WARP is set up. Terms: https://www.cloudflare.com/application/terms/",
            "Cloudflare WARP kuruldu. Koşullar: https://www.cloudflare.com/application/terms/",
        );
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
fn apply(old: &state::Routes, routes: &state::Routes) -> Result<(), String> {
    let before = old.names();
    let after = routes.names();
    routes.save()?;
    if before == after && redirect::state_name() == "running" {
        return Ok(());
    }
    let mut guard = None;
    if let Err(e) = redirect::apply(routes, &mut guard) {
        old.save()?;
        let _ = redirect::apply(old, &mut guard);
        return Err(e);
    }
    // Only reset Internet sockets whose owner actually changed route.
    let moved = procs::all_processes().into_iter().filter_map(|(pid, _, exe)| {
        let path = procs::image_path(pid).unwrap_or(exe);
        crate::scope::changed(&before, &after, &path).then_some(pid)
    }).collect();
    procs::close_connections(&moved);
    Ok(())
}

/// A selected program may already have established direct connections before
/// the tray started at logon, or while the redirector was being recovered.
/// Snapshot once and close only those programs' established Internet sockets.
fn reconnect(names: &[String]) -> usize {
    let pids = procs::all_processes()
        .into_iter()
        .filter_map(|(pid, _, exe)| {
            if names.contains(&exe) {
                return Some(pid);
            }
            let path = procs::image_path(pid)?;
            names.iter().any(|r| crate::scope::covers(r, &path)).then_some(pid)
        })
        .collect();
    procs::close_connections(&pids)
}

fn restore_filter(routes: &state::Routes) -> Result<(), String> {
    let mut guard = None;
    redirect::apply(routes, &mut guard)?;
    reconnect(&routes.names());
    Ok(())
}

/// Adds the program to the tunnel, or removes it. Returns whether it is tunneled now.
pub fn toggle(exe: &str) -> Result<bool, String> {
    use crate::scope::{covers, file, local, rule};
    let _lock = state::lock()?;
    let old = state::Routes::load()?;
    let mut routes = old.clone();
    let mut input = exe.trim().to_owned();
    if !input.contains('\\') {
        input.make_ascii_lowercase();
        if !input.ends_with(".exe") {
            input.push_str(".exe");
        }
    }
    let mut keys = old.apps.iter().filter(|key| {
        key.eq_ignore_ascii_case(&input)
            || covers(key, &input)
            || (!input.contains('\\')
                && old
                    .images
                    .get(*key)
                    .is_some_and(|p| file(p).eq_ignore_ascii_case(&input)))
    });
    let found = keys.next();
    if keys.next().is_some() {
        return Err(t("Choose a specific app window.", "Bir uygulama penceresi seç.").into());
    }
    let now = if let Some(key) = found {
        routes.apps.retain(|a| a != key);
        routes.images.remove(key);
        routes.related.remove(key);
        false
    } else {
        let image = if local(&input) && procs::allowed(file(&input)) && std::path::Path::new(&input).is_file() {
            Some(input.clone())
        } else if procs::allowed(&input) && input != "update.exe" && input != "msedgewebview2.exe" {
            procs::unique_image(&input)
        } else {
            return Err(t(
                "Choose an app window or an executable.",
                "Bir uygulama penceresi veya çalıştırılabilir dosya seç.",
            )
            .into());
        };
        let key = image.as_deref().map(rule).unwrap_or(input);
        if routes.apps.iter().any(|r| covers(&key, r)) {
            return Err(t(
                "Turn off the overlapping app first.",
                "Önce aynı klasördeki uygulama için yönlendirmeyi kapat.",
            ).into());
        }
        if let Some(path) = image {
            routes.images.insert(key.clone(), path);
        }
        let mut kids = procs::helpers(&key);
        kids.sort();
        kids.dedup();
        if !kids.is_empty() {
            routes.related.insert(key.clone(), kids);
        }
        routes.apps.push(key);
        true
    };
    migrate(&mut routes);
    apply(&old, &routes)?;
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
    let mut routes = state::Routes::load()?;
    if !migrate(&mut routes).is_empty() {
        routes.save()?;
    }
    let names = routes.names();
    if names.is_empty() {
        return redirect::stop();
    }
    restore_filter(&routes)
}

/// Stops redirecting (when quitting) but keeps the list for the next start.
pub fn off_keep_list() -> Result<(), String> {
    let _lock = state::lock()?;
    redirect::stop()?;
    reconnect(&state::redirected_names());
    Ok(())
}

// v0.1.0 only stored the file name. Preserve it until a unique image is known.
fn migrate(routes: &mut state::Routes) -> Vec<(String, String)> {
    let mut learned = Vec::new();
    for old in routes.apps.clone() {
        if !procs::allowed(&old) {
            continue;
        }
        let path = routes
            .images
            .get(&old)
            .filter(|p| crate::scope::local(p) && crate::scope::file(p).eq_ignore_ascii_case(&old))
            .cloned()
            .or_else(|| procs::unique_image(&old));
        let Some(path) = path else { continue };
        let key = crate::scope::rule(&path);
        routes.apps.retain(|a| a != &old);
        if !routes.apps.contains(&key) {
            routes.apps.push(key.clone());
        }
        routes.images.remove(&old);
        if let Some(kids) = routes.related.remove(&old) {
            routes.related.entry(key.clone()).or_default().extend(kids);
        }
        routes.images.insert(key, path.clone());
        learned.push((old, path));
    }
    learned
}

/// A launcher can create a helper after the user selects it. Remember the
/// helper for subsequent launches too, just like helpers present on toggle.
pub fn reconcile() -> Result<(), String> {
    let _lock = state::lock()?;
    let old = state::Routes::load()?;
    if old.apps.is_empty() {
        return Ok(());
    }
    let mut routes = old.clone();
    let mut added = false;
    let learned = migrate(&mut routes);
    for app in &routes.apps {
        for name in procs::helpers(app) {
            let kids = routes.related.entry(app.clone()).or_default();
            if !kids.contains(&name) {
                kids.push(name);
                added = true;
            }
        }
    }
    if redirect::state_name() != "running" {
        routes.save()?;
        restore_filter(&routes)?;
    } else if added || !learned.is_empty() {
        let before = old.names();
        let after = routes.names();
        if !added && !procs::all_processes().into_iter().any(|(pid, _, exe)| {
            let path = procs::image_path(pid).unwrap_or(exe);
            crate::scope::changed(&before, &after, &path)
        }) {
            // Keep the effective name rule until the next real change. Save
            // the path now so a later restart can protect even a dormant app.
            let mut pending = old.clone();
            pending.images.extend(learned);
            if pending.images != old.images {
                pending.save()?;
            }
        } else {
            apply(&old, &routes)?;
        }
    }
    Ok(())
}
