//! ProxiFyre 2.6.4 process_routing_policy.h compares paths by substring.
//! Include the drive and the final separator to keep Foo and FooBeta apart.
pub fn file(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

pub fn covers(rule: &str, image: &str) -> bool {
    if rule.contains('\\') {
        image.get(..rule.len()).is_some_and(|s| s.eq_ignore_ascii_case(rule))
    } else {
        file(image).eq_ignore_ascii_case(rule)
    }
}

pub fn local(path: &str) -> bool {
    path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.as_bytes().get(1..3) == Some(b":\\")
        && !path[3..].contains(['/', ':', '*', '?', '"', '<', '>', '|'])
        && !path.chars().any(char::is_control)
        && path[3..].split('\\').all(|s| !s.is_empty() && !s.ends_with(['.', ' ']))
}

fn version(name: &str) -> bool {
    let v = name
        .strip_prefix("app-")
        .or_else(|| name.strip_prefix('v'))
        .unwrap_or(name);
    v.contains('.')
        && v.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

pub fn rule(path: &str) -> String {
    if !local(path) {
        return path.to_owned();
    }
    let mut parts: Vec<_> = path.split('\\').collect();
    parts.pop();
    let lower: Vec<_> = parts.iter().map(|p| p.to_ascii_lowercase()).collect();
    let dirs: Vec<_> = lower.iter().map(String::as_str).collect();
    if let [_, "program files", "windowsapps", package, ..] = dirs.as_slice() {
        // Package identity names cannot contain '_'. The next field is the version.
        if let Some((name, rest)) = package.split_once('_') {
            if !name.is_empty() && version(rest.split('_').next().unwrap_or("")) {
                return format!("{}\\{}_", parts[..3].join("\\"), &parts[3][..name.len()]);
            }
        }
        return path.to_owned();
    }
    // Only infer ownership below known install locations. An arbitrary
    // portable exe, a library root, or an unrecognised layout gets a file rule.
    let start = match dirs.as_slice() {
        [_, "program files" | "program files (x86)", ..] => 2,
        [_, "users", _, "appdata", "local" | "roaming", "programs", ..] => 6,
        [_, "users", _, "appdata", "local" | "roaming", ..] => 5,
        _ => usize::MAX,
    };
    let start = dirs
        .windows(2)
        .rposition(|p| p == ["steamapps", "common"])
        .map_or(start, |i| i + 2);
    if parts.len() <= start {
        return path.to_owned();
    }
    // A window may itself be hosted by a helper deep inside a version tree.
    if let Some(offset) = dirs[start..].iter().position(|d| version(d)) {
        parts.truncate(start + offset);
    }
    if parts.len() <= start
        || dirs[start..parts.len()].iter().any(|d| {
            matches!(
                *d,
                "temp"
                    | "tmp"
                    | "desktop"
                    | "downloads"
                    | "common files"
                    | "windowsapps"
                    | "packages"
                    | "windows"
                    | "system32"
            )
        })
        || matches!(
            dirs[parts.len() - 1],
            "programs"
                | "steam"
                | "steamapps"
                | "common"
                | "games"
                | "epic games"
                | "steamlibrary"
                | "xboxgames"
                | "gog galaxy"
                | "microsoft"
                | "google"
                | "adobe"
                | "tools"
                | "bin"
        )
    {
        return path.to_owned();
    }
    format!("{}\\", parts.join("\\"))
}

#[test]
fn install_boundaries() {
    let discord = r"C:\Users\test\AppData\Local\Discord\";
    let r = rule(&format!(r"{discord}app-1.0\Discord.exe"));
    assert_eq!(r, discord);
    assert_eq!(rule(&format!(r"{discord}app-1.0\modules\voice\gpu.exe")), discord);
    assert!(covers(&r, &format!(r"{discord}app-1.1\Renamed.exe")));
    assert!(covers(&r, &format!("{discord}Update.exe")));
    assert!(!covers(&r, r"C:\Users\test\AppData\Local\DiscordBeta\Update.exe"));
    assert_eq!(
        rule(r"C:\Program Files\WindowsApps\Example.App_1.2.3.4_x64__pub\bin\a.exe"),
        r"C:\Program Files\WindowsApps\Example.App_"
    );
    for dir in [
        r"C:",
        r"C:\Windows\System32",
        r"C:\Program Files",
        r"D:\SteamLibrary\steamapps\common",
        r"C:\Users\test\AppData\Local",
        r"C:\Users\test\AppData\Local\Temp",
        r"C:\Users\test\Desktop",
        r"D:\Downloads",
        r"C:\Program Files\app-1.1",
    ] {
        let p = format!(r"{dir}\Main.exe");
        assert_eq!(rule(&p), p);
    }
}

pub fn changed(before: &[String], after: &[String], path: &str) -> bool {
    let selected = |rules: &[String]| rules.iter().any(|rule| covers(rule, path));
    selected(before) != selected(after)
}

#[test]
fn migration_and_helper_coverage() {
    let name = vec!["main.exe".to_string()];
    let folder = vec![r"C:\Apps\One\".to_string()];
    assert!(!changed(&name, &folder, r"C:\Apps\One\Main.exe"));
    assert!(changed(&name, &folder, r"C:\Apps\Two\Main.exe"));
    assert!(changed(&name, &folder, r"C:\Apps\One\Voice.exe"));
    let mut redundant = folder.clone();
    redundant.push(r"C:\Apps\One\Voice.exe".into());
    assert!(!changed(&folder, &redundant, r"C:\Apps\One\Voice.exe"));
}
