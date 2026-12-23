<p align="center">
  <img src="windows/assets/app.svg" width="112" alt="Sideroute logo">
</p>

<h1 align="center">Sideroute</h1>

<p align="center">
  <b>Per-app VPN for Windows and Linux.</b><br>
  Let your browser use the VPN while your games stay on your normal connection.
  Change your choices without closing either app.
</p>

<p align="center">
  <a href="https://github.com/attaberuku/sideroute/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/attaberuku/sideroute?include_prereleases&label=download"></a>
  <a href="https://github.com/attaberuku/sideroute/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/attaberuku/sideroute/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-informational">
  <img alt="License" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue">
</p>

<p align="center"><a href="README.tr.md">Türkçe</a> · <a href="#quick-start">Quick start</a> · <a href="#faq">FAQ</a> · <a href="docs/PROTOCOL.md">Protocol</a></p>

<p align="center">
  <img src="docs/images/windows-main-light-en.png" width="44%" alt="Sideroute on Windows with the VPN on for Reader only">
  <img src="docs/images/linux-main-dark-en.png" width="44%" alt="Sideroute on Linux with Reader selected and four apps connecting directly">
</p>

---

## Quick start

Start with free Cloudflare WARP. You don’t need a server.
You can also [set up your own server](#your-server).

**Windows 10/11** — Download and run [SiderouteSetup.exe](https://github.com/attaberuku/sideroute/releases/latest/download/SiderouteSetup.exe).
Choose **Install** for WARP, then **Open Sideroute**. Open the app you want to use with the VPN.
In Sideroute, turn on its switch under **Running apps**. To return to your normal connection,
turn it off under **Using Sideroute**. On first launch you can choose a shortcut or skip it.

<details>
<summary>Windows setup screen</summary>

<img src="docs/images/windows-setup-light-en.png" width="480" alt="Setup defaults to free WARP. Advanced options lets you choose your own server.">

</details>

**Linux** — Open a terminal as your regular user. Run this command and enter your password
when prompted. The installer sets up WARP automatically.

```sh
curl -fsSL https://github.com/attaberuku/sideroute/releases/latest/download/install-client.sh | bash
```

1. Open the app you want to use with the VPN. If **Sideroute** didn’t open automatically, start it from your applications menu.
2. Turn on its switch under **Running apps**. Press **Ctrl+F** and type the name to find it.
3. Sideroute saves your choice. Turn off the switch under **Using Sideroute** to go back to your normal connection.

On either system, press **Tab** to reach a list, use the arrow keys to pick an app and press **Space** to change its switch.

**Quick menu** — Click the tray icon with either mouse button. Click an app to switch the VPN on or off
for the whole app. Once you select an app, **Running apps** becomes **Other running apps** in both
the menu and the window. Checked apps come first. **Open Sideroute** takes you to the full list and search.

**VPN shortcut** — These keys turn the VPN on or off for the app you’re using. On first launch, press
**Continue** for the suggested keys, **Choose keys** to pick your own or **No shortcut** to skip it.
Change it later under **Advanced options → VPN shortcut**. Updates keep your choice.
Windows suggests **Ctrl+Shift+F10**. Plasma 6 and supported X11 desktops suggest **Meta+Alt+V**.
On other Wayland desktops with shortcut support, the keys open the app list instead.

To check WARP, open [Cloudflare’s connection details](https://www.cloudflare.com/cdn-cgi/trace)
in your selected browser. Look for `warp=on`. If you use your own server, look for its address next to `ip=`.

## Features

- **Per app, live.** Running apps move into the tunnel and back without restarting. Sideroute saves your
  choices and tries to close existing connections so the app can reconnect on the new route.
- **One-step setup.** On Windows a regular installer. On Linux and on the server, one command each,
  plus one pairing code (or none with WARP).
- **Tunnel protection.**
  - If the tunnel drops, redirected connections fail. On Windows this requires active
    ProxiFyre filtering. During rule changes, Sideroute temporarily blocks new connections
    from selected executables it can identify. See the limits below.
  - On Windows, the active filter blocks new IPv6 Internet connections for selected apps. See the limitations below.
  - LAN addresses (printers, NAS) stay local.
- **Secure pairing.** Keys are generated on your device, the private key never leaves it, and the
  pairing code pins the server's certificate.
- **Fits in.** A native Windows window, a Qt desktop app on Linux and a quick tray menu where supported.
  Plasma 6 also adds a title-bar action.
- **Small and open.** Written in Rust, built on WireGuard, dual-licensed MIT / Apache-2.0.

## How it works

```mermaid
flowchart LR
    subgraph PC["Your computer"]
        A["Chosen apps<br/>(browser, Discord, ...)"]
        B["Everything else"]
        S["Sideroute"]
    end
    A --> S
    S == "WireGuard tunnel" ==> E["Your VPS<br/>or Cloudflare WARP"]
    E --> I(("Internet"))
    B -- "normal connection" --> I
```

- **Linux.** The app's whole process tree is moved into its own systemd slice (no root needed, and
  the app keeps running). nftables marks connections from that slice, and the mark selects a routing
  table whose only routes are the WireGuard interface and an `unreachable` fallback (the kill
  switch). DNS that the app sends itself is redirected into the tunnel.
- **Windows.**
  - A WireGuard adapter (wireguard-nt) carries the tunnel.
  - ProxiFyre redirects the chosen apps to a small SOCKS5 server inside Sideroute.
  - That server pins outgoing connections to the tunnel adapter. Windows normally prefers
    the physical adapter for other traffic.
- **Pairing.** The server's one-time code carries its address, a secret and its TLS certificate
  fingerprint. The client sends only its WireGuard public key and gets back the tunnel settings.
  Details are in [docs/PROTOCOL.md](docs/PROTOCOL.md). WARP mode registers a device through
  Cloudflare's own API instead, so the WARP app is not needed.

## WARP or your own server?

| | Cloudflare WARP | Own server (VPS) |
|---|---|---|
| Cost | free | a VPS, a few €/month |
| Setup | none | one command on the server |
| Exit location | nearby Cloudflare location, shared IPs | your VPS's country, its own IP |
| Who carries your traffic | Cloudflare | you (and your VPS provider) |
| Can be blocked by networks | sometimes | rarely |

You can switch any time:

- **Windows:** open **Advanced options** → **Use Cloudflare WARP** or **Pair with my server…**. Paste the pairing code and choose **Pair**. You can also choose your server during setup.
- **Linux:** open Sideroute → *Advanced options* → *Use Cloudflare WARP* or *Pair with my server*. Paste your code and authorize the change in the desktop password prompt.

## Using it

### Windows

- Open **Sideroute** from Start or choose **Open Sideroute** in the tray menu. The window shows connection
  status, saved apps and a searchable list of open apps. Closing it keeps Sideroute
  running. **Details** shows the covered paths and processes. Live Internet IPv4 TCP
  routes are estimates by destination. Two apps talking to the same address and port
  can be confused. UDP is not listed. **Advanced options** contains connection settings,
  the troubleshooting report, updates and Quit.
- On some laptops, hold **Fn** as well to use **F10**. Upgrading from 0.3.2 keeps **Ctrl+Alt+V**.
  Choose different keys if they interfere with typing or another app.
- Windows sends some shortcuts straight to the app that uses them. If nothing appears when
  you press the keys in **Choose keys**, try another combination.
- A grey dash means idle, an indigo arrow means routing and an orange exclamation mark signals a connection problem.
- The tray menu shows status and traffic. **Advanced options** includes WARP, pairing with a code from the clipboard,
  the troubleshooting report and **Check for updates**. Checking opens the GitHub download page on request.
  **Quit** returns all apps to direct connections.
- Selecting an app in a recognized installation folder routes **all executables in that
  folder and its subfolders**. This includes updaters and renamed helpers from the first
  request while the filter is active. Discord's version folders share one rule. Store apps
  use the package name prefix across versions (all publishers with that name).
- Unknown layouts and shared locations use the executable path. ProxiFyre matches paths
  by substring, so a path ending in `Test.exe` can also match `Test.exe2.exe`. An old
  name-only selection still matches every copy until Sideroute sees one unique running
  path. Select the specific app again if needed.
- Helpers outside the folder can connect directly before discovery or be missed entirely.
  A remembered helper path affects every caller. Shared WebView2 processes outside the
  app folder are excluded from automatic discovery because the filter cannot select by parent.
- WireGuardNT binds a UDP port. Setup blocks unsolicited inbound UDP for the installed
  Sideroute executable in Windows Firewall and removes this rule on uninstall.
- Setup needs Internet access. If ProxiFyre is missing, setup downloads version 2.6.4 from GitHub
  and verifies the pinned SHA-256 before starting it. If GitHub is blocked, install that version
  separately, then run setup again. Updates keep your current pairing by default.
- To remove Sideroute, use Settings → Apps → Sideroute.
  Select **Also delete my pairing and keys** to forget this connection. Choose **Remove**.
  ProxiFyre and Windows Packet Filter are
  shared components. Remove them separately if no other software uses them.

From an administrator terminal, run `SiderouteSetup.exe setup --quiet [--warp | --code CODE] [--no-autostart] [--no-shortcut]`.
A quiet install uses the recommendation without asking. Add `--no-shortcut` to turn it off.
Use `SiderouteSetup.exe uninstall --quiet --purge` to also delete keys and settings.

### Linux

Open **Sideroute** and turn on the switch for an app. Closing the window keeps your choices active.
If an app is missing, open it from the desktop menu first. On Plasma 6, you can also right-click its
title bar and choose *Toggle Sideroute for this app*. Changes in System Settings appear in Sideroute too.

On X11, the shortcut needs XCB key symbols and XRes. If the focused window has no local owner,
Sideroute opens the chooser. On other Wayland desktops with the GlobalShortcuts v2 portal and app
registration, the shortcut opens the chooser. Confirm the keys in the desktop dialog. The desktop
manages its permissions and may remember them after removal. Where global shortcuts are unavailable,
use the app window. An upgrade from 0.3.2 outside Plasma leaves the shortcut off until you choose one.

#### Advanced options

**Details** shows each app’s processes and live TCP and UDP sockets. The labels describe the
socket’s routing policy, not a test of delivery. Unconnected UDP can use different routes for
different destinations. Keep this view private. Use **Advanced options** to change servers or
create a masked troubleshooting report.

```bash
sideroute toggle firefox      # by process name or PID; again to switch back
sideroute run discord         # start an app directly inside the tunnel
sideroute status              # tunnel state and which apps are in it
sideroute status --verbose    # processes, endpoints and routing policy
sideroute off                 # switch every app back and stop the tunnel
sideroute pair                # pair with a server, or press Enter for WARP
sideroute report              # masked connectivity report
sideroute uninstall           # remove the client, local keys and pairing
```

The Linux and server commands require a release with `install-client.sh` and `install-server.sh`.
Version 0.1.0 predates those assets. Each installer downloads its own tag’s package and checksum
list, even if a newer version appears during installation.

The installer targets writable Debian 12+, Ubuntu 24.04+, current Fedora, Arch and openSUSE Tumbleweed systems with systemd,
cgroup v2, sudo and a graphical polkit agent (x86_64 or aarch64). It installs distribution packages
including PyQt6 and the Python GIO bindings. The client has one machine-wide key, interface and firewall policy, so only one
desktop account can install it. Use a separate host for the server.
Run the same command to upgrade and keep your pairing. To skip WARP registration, replace the
final `bash` with `bash -s -- --no-pair`. Uninstall leaves distribution packages in place.
On your own server, also revoke the device.

The tray starts at login on Plasma and Ubuntu with AppIndicator. Without a tray, as on stock GNOME,
Sideroute explains once how to open it from Applications. Closing the window keeps routing active.
*Advanced options → Quit* connects directly until you reopen Sideroute or log in again.
*Clear selections and connect all apps directly* (`sideroute off`) clears the list. Uninstall also removes saved
choices, login startup and the local pairing.

Sideroute saves choices in `~/.config/sideroute/apps.json`. It groups matching desktop units,
Flatpak IDs, Snap packages and recognized installation folders, including Discord’s launcher
and versioned media helpers. AppImages with a version suffix can be replaced in the same folder.
Other apps use their executable path. Check **Details** after a move or rename. A shared
interpreter, a terminal session or a helper activated outside the app’s user units can escape detection.

**A new process can connect directly before detection.** The user service listens for new units
and rescans every second. It tries to reconnect public TCP sockets and change the route of
existing UDP sockets, including those without a fixed peer. Sandbox restrictions can prevent
this, and data already sent cannot be recalled. To cover the first connection, exit the app
completely and use `sideroute run COMMAND`. Children inherit the route.

Separate network namespaces, sandbox permissions and
external network services can prevent complete switching for Flatpak, Snap or AppImage apps.
Some QUIC clients batch UDP packets. In a VM without transmit checksum offload on the
original interface, curl’s HTTP/3 batches failed while individual QUIC datagrams worked.
Check the exit address in the app. Avoid combining VPNs or flushing nftables while routing.

### Your server

Run this command on your Debian or Ubuntu server. The installer displays a pairing code and a QR code.

```sh
curl -fsSL https://github.com/attaberuku/sideroute/releases/latest/download/install-server.sh | sudo bash
```

```bash
sudo sideroute-server pair            # new pairing code (--name LABEL, --ttl MINUTES)
sudo sideroute-server list            # paired devices and when they were last seen
sudo sideroute-server revoke laptop   # by name, tunnel address or public key
sudo sideroute-server status
```

- **Requirements:**
  - Debian 11+ or Ubuntu 20.04+ on a KVM VPS (OpenVZ/LXC containers cannot run WireGuard).
  - A public IPv4 address.
  - **UDP 51820** and **TCP 51821** open in the provider's firewall.
- You can run the installer again safely: it upgrades and keeps your devices.
- It adds its own WireGuard interface and firewall rules, and does not touch existing WireGuard,
  Docker or Tailscale setups.

## FAQ

**Do apps have to be restarted?**
Usually no. A download or call may reconnect. On Linux, restart the app if a connection stays on the old route.

**Does it slow things down?**
Only the tunneled apps take the longer path through the server or WARP. WireGuard itself adds very
little. Everything else is untouched.

**Do I need a server?**
No. WARP works without one. Your own server gives you a fixed exit country and keeps your traffic
away from third parties.

**What can Cloudflare or my VPS provider see?**
Whoever runs the far end of the tunnel can see which addresses tunneled apps talk to, just as your
internet provider otherwise would. HTTPS still protects the content.

**My antivirus or Google Drive says the installer is a virus.**
The unsigned installer sets up a network driver, which can trigger alerts. Keep antivirus enabled.
Download only from this project's releases, check the file against the release's `SHA256SUMS`,
and stop if the checksum differs or you cannot verify the download.
[See what setup changes and how to report a possible false positive.](docs/false-positives.md)

**Does it work with GoodbyeDPI or zapret?**
Close them while you use Sideroute. They rewrite network packets and break connections through the
tunnel, and the tunnel already hides traffic from DPI. Sideroute warns you when it finds them
running.

**Does it work with another VPN running?**
A VPN that captures all traffic on the same computer has not been tested together with Sideroute.

## Troubleshooting

- **Windows:** tray icon → *Advanced options → Troubleshooting report*. It opens a text report with three test requests
  (directly through the tunnel, through Sideroute's proxy, and without the tunnel), checks whether
  any connection of a tunneled app bypasses the tunnel, and includes the logs. Attach it when
  you open an issue; your own IP address is masked in it.
- **Linux:** *Advanced options* → *Troubleshooting report* or `sideroute report` compares Cloudflare HTTPS requests
  directly and through an active tunnel. It omits addresses, names, keys and raw logs. If WARP
  setup fails, retry from the window or pair with your own server.
- **An app does not load after being moved:** quit it completely (also from the notification area)
  and start it again while it is in the list.

## Security and privacy

- **Keys.**
  - Each device generates its own WireGuard key pair, and only the public key is sent.
  - On Linux, the private key is readable by root only (`/etc/sideroute`, mode `0600`).
  - On Windows, it is readable by SYSTEM and Administrators only (`%ProgramData%\Sideroute`).
- **Pairing.**
  - The code pins the server's self-signed TLS certificate, so nobody in between can substitute
    another server.
  - The 100-bit secret works once and expires after 15 minutes.
  - The server stores only its hash, and failed attempts are slowed down and rate-limited.
- **Privileges.**
  - On Linux, `sideroute-helper` does the root-only network setup. A sudoers rule allows only its
    `up`, `down`, `status` and `kill-sockets` commands without a password, and pairing asks for the
    password through polkit in the desktop application.
  - The helper validates everything it receives: server values before they reach `wg`/`ip`/`nft`,
    and process IDs must belong to the calling user.
  - On Windows, the tray app runs elevated through a scheduled task.
- **If the tunnel stops**
  - On Linux, tunneled traffic can only leave through the tunnel.
  - Windows has no continuous kill switch. While ProxiFyre is filtering, redirected connections fail if the tray or tunnel
    stops. *Quit* restores direct access. Selected apps **can connect directly** before
    filtering starts at sign-in or if the filter stops unexpectedly. When Sideroute restarts
    ProxiFyre, Windows temporarily blocks new outbound TCP and UDP connections over IPv4 and
    IPv6 for known selected executable paths, except loopback. The block ends when the operation
    finishes or its process exits, even if the restart fails. A helper, a new version or an app
    selected by filename can still connect directly if its path was unknown when the restart
    began. Existing flows can break or escape this protection. Closing IPv4 TCP sessions cannot undo traffic
    already sent. Existing IPv6 sessions, unidentified processes and fragmented IPv6 datagrams
    are also outside this protection.
    [ProxiFyre](https://github.com/wiresock/proxifyre/blob/v2.6.4/docs/configuration.md) blocks
    ordinary IPv6 destinations for selected apps so they can fall back to IPv4.
- **DNS.**
  - On Linux, DNS queries a tunneled app sends itself go through the tunnel.
  - Lookups the operating system makes on an app's behalf use your normal DNS: on Windows always, on
    Linux with `nss-resolve`. The connections themselves still go through the tunnel. If that
    matters to you, enable DNS-over-HTTPS in the app. Windows can resolve names in a shared
    service before ProxiFyre sees the connection. Changing that service would affect other apps,
    so Sideroute leaves system DNS alone.
- **Server isolation.** Tunnel clients cannot reach the server's private networks (Docker, Tailscale,
  cloud metadata) or each other.
- **Local proxy.** On Windows, Sideroute's SOCKS5 proxy listens on `127.0.0.1:40871` without a
  password. Other apps on the same computer could use it too.
- **WARP.** WARP is Cloudflare's consumer service. Its [terms](https://www.cloudflare.com/application/terms/)
  apply, and its API can change.

Ideas and pull requests are welcome.

Found a vulnerability? Please report it privately; see [SECURITY.md](SECURITY.md).

## Building

```bash
cargo build --release
cargo test
tests/e2e-netns.sh          # server + Linux client in network namespaces, no root needed
tests/warp-live.sh          # Linux client against real Cloudflare WARP (needs internet)
scripts/build-windows.sh    # SiderouteSetup.exe, cross-built on Linux (clang + lld + llvm-mingw)
```

`tests/e2e-netns.sh` checks:

- pairing, including a wrong certificate and a reused code;
- that only the tunneled cgroup uses the tunnel;
- DNS redirection, socket closing and the kill switch;
- revocation and clean removal of all firewall rules.

To build the Windows client on Windows:

1. Run `scripts/fetch-windows-payload.sh` in Git Bash. It downloads the pinned `wireguard.dll` and its license.
2. Set `SIDEROUTE_PAYLOAD_DIR` to its output.
3. Run `cargo build --release -p sideroute-windows`.

| Path | What |
|---|---|
| `crates/proto` | pairing code, API types, WARP request/response |
| `crates/net` | client HTTPS calls (pairing, WARP) |
| `crates/server` | `sideroute-server` |
| `crates/client` | Linux: `sideroute`, `sideroute-helper` |
| `crates/windows` | `Sideroute.exe`: setup wizard and tray app |
| `client/`, `server/`, `windows/` | installers, KWin script, systemd units, icons |
| `docs/PROTOCOL.md` | the pairing protocol (for other clients) |

## Third-party components

| Component | Used for | License |
|---|---|---|
| [WireGuard](https://www.wireguard.com/) (kernel / `wireguard-tools`) | tunnel on Linux and the server | GPL-2.0, from your distribution |
| [wireguard-nt](https://git.zx2c4.com/wireguard-nt/about/) (`wireguard.dll`) | tunnel on Windows | prebuilt-binaries license, bundled unmodified |
| [ProxiFyre](https://github.com/wiresock/proxifyre) | per-app redirection on Windows | AGPL-3.0, separate app, installer downloaded and SHA-256 verified |
| [Windows Packet Filter](https://github.com/wiresock/ndisapi) | driver used by ProxiFyre | MIT |

## License

Sideroute is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
