#!/usr/bin/env bash
# sideroute Linux client installer. Run it as your normal user (it asks for sudo when needed):
#
#   curl -fsSL https://github.com/attaberuku/sideroute/releases/latest/download/install-client.sh | bash
#
# It installs sideroute + sideroute-helper to /usr/local/bin, a sudoers rule that lets you run
# only the helper's up/down/status/kill-sockets commands without a password, systemd user units,
# a D-Bus service and (on KDE Plasma) a KWin script, and a Qt desktop application.
#
# Options:
#   --code CODE       pairing code (default: WARP)
#   --warp            use Cloudflare WARP instead of your own server (nothing to ask)
#   --from-source     build with cargo instead of downloading a release (default inside a checkout)
#   --no-pair         skip pairing
#   --uninstall       remove sideroute (keeps the pairing in /etc/sideroute)
#   --purge           with --uninstall: also forget the pairing and the private key
set -euo pipefail
DESKTOP_LOCALE="${LC_ALL:-}"
export LC_ALL=C   # stable command output and regex ranges in any locale

REPO="${SIDEROUTE_REPO:-attaberuku/sideroute}"
# Stamped by scripts/package.sh when publishing. Only the installer URL uses latest.
RELEASE_TAG=""
PREFIX=/usr/local/bin
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
DBUS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/dbus-1/services"
DBUS_NAME=io.github.attaberuku.Sideroute

# Keep command parsing locale-independent, but speak the desktop language.
language="${DESKTOP_LOCALE:-${LC_MESSAGES:-${LANG:-en}}}"
label() { if [[ $language == tr* ]]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
say() {
    if [[ -t 1 && -z ${NO_COLOR:-} && ${TERM:-} != dumb ]]; then
        printf '\033[1;94m→\033[0m %s\n' "$*"
    else
        printf '→ %s\n' "$*"
    fi
}
die() {
    local message=$1
    if [[ $language == tr* && $# -gt 1 ]]; then message=$2; fi
    printf 'Sideroute · %s\n' "$message" >&2
    exit 1
}

CODE="${SIDEROUTE_CODE:-}" FROM_SOURCE="" PAIR=1 UNINSTALL=0 PURGE=0
while [ $# -gt 0 ]; do
    case "$1" in
        --code)        CODE="${2:?}"; shift ;;
        --warp)        CODE=warp ;;
        --from-source) FROM_SOURCE=1 ;;
        --no-pair)     PAIR=0 ;;
        --uninstall)   UNINSTALL=1 ;;
        --purge)       PURGE=1 ;;
        -h|--help)     sed -n '2,/^set -e/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown option: $1" "Bilinmeyen seçenek: $1" ;;
    esac
    shift
done

[ "$(id -u)" != 0 ] || die "Run this command without sudo from your desktop account. The installer will ask for your password when needed." \
    "Bu komutu masaüstü hesabınla sudo kullanmadan çalıştır. Kurulum gerektiğinde parolanı isteyecek."
immutable() { die "immutable systems are unsupported. Use a writable, systemd-based distribution." \
    "Salt okunur sistemler desteklenmiyor. Yazılabilir ve systemd kullanan bir dağıtım seç."; }
[ ! -e /run/ostree-booted ] && [ ! -e /etc/transactional-update.conf ] || immutable
while read -r device mountpoint filesystem options rest; do
    case "$mountpoint" in
        /|/usr|/usr/local) [[ ",$options," != *,ro,* ]] || immutable ;;
    esac
done </proc/mounts
[ -d /run/systemd/system ] || die "Sideroute needs systemd running as PID 1 and a desktop user session." \
    "Sideroute için systemd (PID 1) ve masaüstü oturumu gerekir."
[ -f /sys/fs/cgroup/cgroup.controllers ] || die "Sideroute needs cgroup v2 for per-app routing." \
    "Uygulama bazında yönlendirme için cgroup v2 gerekir."
command -v sudo >/dev/null || die "sudo is required to install the network helper" "Ağ yardımcısını kurmak için sudo gerekir."
systemctl --user show-environment >/dev/null 2>&1 || die "no systemd user session found. Run this from your desktop." \
    "systemd kullanıcı oturumu bulunamadı. Bu komutu masaüstünde çalıştır."
USER_NAME="$(id -un)"
USER_ID="$(id -u)"
SUDOERS="/etc/sudoers.d/sideroute-uid-$USER_ID"
LEGACY="/etc/sudoers.d/sideroute-$(printf '%s' "$USER_NAME" | tr -c 'A-Za-z0-9_-' '_')"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
AUTOSTART="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
LAUNCHER="$DATA_HOME/applications/sideroute.desktop"
ICON="$DATA_HOME/icons/hicolor/scalable/apps/sideroute.svg"
SHARE=/usr/local/share/sideroute
PREFS="${XDG_CONFIG_HOME:-$HOME/.config}/sideroute"
H="$PREFIX/sideroute-helper"
export PATH="$PATH:/usr/sbin:/sbin"
# Verify the complete release before changing the machine or prompting for privileges.
if [ "$UNINSTALL" = 0 ]; then
    # ---- binaries and data files ---------------------------------------------------------------------
    case "$(uname -m)" in
        x86_64|amd64)  ARCH=x86_64 ;;
        aarch64|arm64) ARCH=aarch64 ;;
        *) die "unsupported CPU architecture: $(uname -m)" "Desteklenmeyen işlemci mimarisi: $(uname -m)" ;;
    esac
    TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
    SRC_DIR=""   # a source checkout, when the script is run from one (not via curl | bash)
    if [ -f "${BASH_SOURCE[0]:-}" ]; then SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; fi
    [ -z "$RELEASE_TAG" ] && [ -n "$SRC_DIR" ] && [ -f "$SRC_DIR/Cargo.toml" ] && [ -z "$FROM_SOURCE" ] && FROM_SOURCE=1

    if [ "$FROM_SOURCE" = 1 ]; then
        if [ -z "$SRC_DIR" ] || [ ! -f "$SRC_DIR/Cargo.toml" ]; then
            command -v git >/dev/null || die "git is needed to build from source" "Kaynaktan derlemek için git gerekir."
            SRC_DIR="$TMP/src"; git clone -q --depth 1 ${RELEASE_TAG:+--branch "$RELEASE_TAG"} "https://github.com/$REPO.git" "$SRC_DIR"
        fi
        CARGO="$(command -v cargo || echo "$HOME/.cargo/bin/cargo")"
        [ -x "$CARGO" ] || die "cargo not found; install Rust from https://rustup.rs or use a release" \
            "cargo bulunamadı. https://rustup.rs adresinden Rust kur veya yayımlanmış bir sürümü kullan."
        say "$(label 'Building Sideroute…' 'Sideroute derleniyor…')"
        (cd "$SRC_DIR" && "$CARGO" build --release --locked -p sideroute-client)
        BIN_DIR="$SRC_DIR/target/release"
        DATA="$SRC_DIR/client"
    else
        asset="sideroute-linux-$ARCH.tar.gz"
        [ -n "$RELEASE_TAG" ] || die "Use https://github.com/$REPO/releases/latest/download/install-client.sh or --from-source" \
            "https://github.com/$REPO/releases/latest/download/install-client.sh veya --from-source kullan."
        base="https://github.com/$REPO/releases/download/$RELEASE_TAG"
        say "$(label 'Downloading and verifying Sideroute…' 'Sideroute indiriliyor ve doğrulanıyor…')"
        curl -fsSL -o "$TMP/$asset" "$base/$asset" || die "download failed ($base/$asset)" \
            "Dosya indirilemedi. Bağlantını kontrol edip tekrar dene ($base/$asset)."
        curl -fsSL -o "$TMP/SHA256SUMS" "$base/SHA256SUMS" || die "download failed (SHA256SUMS)" \
            "SHA256SUMS indirilemedi. Bağlantını kontrol edip tekrar dene."
        (cd "$TMP" && grep " $asset\$" SHA256SUMS | sha256sum -c --quiet -) || die "checksum mismatch for $asset" \
            "$asset doğrulanamadı. Kurulumu yeniden çalıştır."
        tar -xzf "$TMP/$asset" -C "$TMP"
        BIN_DIR="$TMP/sideroute-linux-$ARCH"
        DATA="$BIN_DIR/share"
    fi
    for f in "$BIN_DIR/sideroute" "$BIN_DIR/sideroute-helper" "$DATA/systemd/sideroute.service" \
        "$DATA/systemd/sideroute-holder.service" "$DATA/systemd/app-sideroute.slice" "$DATA/dbus/$DBUS_NAME.service" \
        "$DATA/kwin/metadata.json" "$DATA/kwin/contents/code/main.js" \
        "$DATA/desktop/"{desktop,shortcuts,x11,indicator,portal}.py "$DATA/desktop/"{sideroute,tunnel,tray-on,tray-off,tray-warn}.svg "$DATA/desktop/sideroute.desktop" "$DATA/install.sh"; do
        [ -f "$f" ] || die "missing $f" "Eksik dosya: $f"
    done

fi

sudo -n true 2>/dev/null || sudo -v
sudo test ! -f /etc/sideroute/server.json || die "install the client on a separate computer from the server" \
    "İstemciyi ve sunucuyu ayrı bilgisayarlara kur."
# One machine-wide interface, key and ruleset. A second installation
# would overwrite the first user's kill switch. Recognize pre-UID rules.
rules="$(sudo find /etc/sudoers.d -maxdepth 1 -name 'sideroute-*' -print)"
while IFS= read -r rule; do
    [ -n "$rule" ] || continue
    if [ "$rule" = "$SUDOERS" ] || [ "$rule" = "$LEGACY" ]; then
        contents="$(sudo cat "$rule")"
        owner=""
        while read -r first rest; do
            if [[ "$rest" = ALL=* ]]; then owner="$first"; fi
        done <<<"$contents"
        if [ "$owner" = "#$USER_ID" ] || [ "$owner" = "$USER_NAME" ]; then continue; fi
    fi
    die "Sideroute is installed for another account. One desktop account per machine is supported." \
        "Sideroute başka bir hesap için kurulu. Her bilgisayarda bir masaüstü hesabı desteklenir."
done <<<"$rules"

# Never run or replace files through a writable or redirected install tree.
for dir in /usr/local "$PREFIX" /usr/local/share "$SHARE"; do
    [ ! -L "$dir" ] || die "$dir must not be a symlink" "$dir simgesel bağlantı olmamalı."
    if [ -e "$dir" ]; then
        read -r owner mode < <(stat -c '%u %a' "$dir")
        [[ "$owner" = 0 && $((8#$mode & 0022)) = 0 ]] || die "$dir must be owned and writable only by root" \
            "$dir sahibi root olmalı ve yalnızca root bu dizine yazabilmelidir."
    fi
done

stop_desktop() {
    if [ -f "$SHARE/desktop.py" ]; then
        QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I "$SHARE/desktop.py" --stop || true
    fi
}

kwin_script() {
    busctl --user call org.kde.KWin /Scripting org.kde.kwin.Scripting "$@" 2>/dev/null
}

kwin_reload() {
    busctl --user call org.kde.KWin /KWin org.kde.KWin reconfigure >/dev/null 2>&1 || return 0
    # KWin can cache the package list until the next login. Activate the
    # installed script explicitly if reconfiguration missed it.
    if [ "$UNINSTALL" = 0 ] && [ "$(kwin_script isScriptLoaded s sideroute)" = "b false" ]; then
        kwin_script loadScript ss "$DATA_HOME/kwin/scripts/sideroute/contents/code/main.js" sideroute >/dev/null || return 0
        kwin_script start >/dev/null || true
    fi
}

if [ "$UNINSTALL" = 1 ]; then
    say "$(label 'Restoring direct connections and removing Sideroute…' 'Doğrudan bağlantılar geri yükleniyor ve Sideroute kaldırılıyor…')"
    stop_desktop
    if [ -x "$PREFIX/sideroute" ] && sudo test -f /etc/sideroute/client.json; then
        "$PREFIX/sideroute" off >/dev/null || die "Could not restore direct connections. Close the apps using Sideroute and try again." \
            "Doğrudan bağlantılar geri yüklenemedi. Sideroute kullanan uygulamaları kapatıp tekrar dene."
    fi
    if [ "$PURGE" = 1 ] && [ -x "$H" ] && sudo test -d /etc/sideroute; then
        sudo "$H" unpair >/dev/null
        say "$(label 'For your own server, also run sideroute-server revoke <name> there.' 'Kendi sunucunu kullanıyorsan sunucuda sideroute-server revoke <ad> komutunu da çalıştır.')"
        sudo rmdir /etc/sideroute 2>/dev/null || true
    fi
    rm -f "$LAUNCHER" "$ICON" "$AUTOSTART/sideroute.desktop"
    systemctl --user disable sideroute.service 2>/dev/null || true
    rm -f "$PREFS"/{apps.json,apps.tmp,shortcut,shortcut.tmp,tray-notice,portal}
    rmdir "${XDG_CONFIG_HOME:-$HOME/.config}/sideroute" 2>/dev/null || true
    systemctl --user stop sideroute.service sideroute-holder.service 2>/dev/null || true
    rm -f "$UNIT_DIR/sideroute.service" "$UNIT_DIR/sideroute-holder.service" "$UNIT_DIR/app-sideroute.slice" \
          "$DBUS_DIR/$DBUS_NAME.service"
    systemctl --user daemon-reload
    if command -v kpackagetool6 >/dev/null; then
        kpackagetool6 --type=KWin/Script -r sideroute >/dev/null 2>&1 || true
        command -v kwriteconfig6 >/dev/null && kwriteconfig6 --file kwinrc --group Plugins --key siderouteEnabled --delete
        command -v kwriteconfig6 >/dev/null && kwriteconfig6 --file kwinrc --group Script-sideroute --key Language --delete
        kwin_reload
        kwin_script unloadScript s sideroute >/dev/null || true
    fi
    if command -v kwriteconfig6 >/dev/null; then
        # Removing a package does not release its persistent global shortcut.
        busctl --user call org.kde.kglobalaccel /kglobalaccel org.kde.KGlobalAccel unregister ss kwin SiderouteToggle >/dev/null 2>&1 || true
        kwriteconfig6 --file kglobalshortcutsrc --group kwin --key SiderouteToggle --delete
        busctl --user call org.kde.kglobalaccel /kglobalaccel org.kde.KGlobalAccel unregister ss sideroute sideroute-choose >/dev/null 2>&1 || true
        kwriteconfig6 --file kglobalshortcutsrc --group sideroute --key sideroute-choose --delete
    fi
    sudo rm -f "$SHARE"/{desktop.py,shortcuts.py,x11.py,indicator.py,portal.py,sideroute.svg,tunnel.svg,tray-on.svg,tray-off.svg,tray-warn.svg,install.sh}
    sudo rmdir "$SHARE" 2>/dev/null || true
    sudo rm -f "$PREFIX/sideroute" "$PREFIX/sideroute-helper" "$SUDOERS" "$LEGACY"
    say "$(label 'Sideroute removed.' 'Sideroute kaldırıldı.')"
    [ "$PURGE" = 1 ] || say "$(label 'Pairing kept in /etc/sideroute. Use --uninstall --purge to remove it.' 'Eşleştirme /etc/sideroute içinde saklandı. Silmek için --uninstall --purge kullan.')"
    exit 0
fi

# ---- packages ------------------------------------------------------------------------------------
missing=()
for t in wg nft ip ss notify-send pkexec curl tar; do command -v "$t" >/dev/null || missing+=("$t"); done
qt_ready() {
    /usr/bin/python3 -I -c 'from PyQt6 import QtWidgets, QtDBus, QtSvg' 2>/dev/null || return 1
    /usr/bin/python3 -I -c 'from gi.repository import Gio' 2>/dev/null
}
qt_ready || missing+=(PyQt6/GIO)
if [ ${#missing[@]} -gt 0 ]; then
    say "$(label 'Installing required packages' 'Gerekli paketler kuruluyor') · ${missing[*]}"
    . /etc/os-release
    case " ${ID:-} ${ID_LIKE:-} " in
        *" arch "*) sudo pacman -S --needed --noconfirm wireguard-tools nftables iproute2 libnotify polkit python-pyqt6 python-gobject qt6-svg qt6-wayland curl tar ;;
        *" debian "*|*" ubuntu "*)
            sudo apt-get update -qq
            sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends wireguard-tools nftables iproute2 libnotify-bin pkexec python3-pyqt6 python3-gi python3-pyqt6.qtsvg qt6-wayland curl ca-certificates tar ;;
        *" fedora "*) sudo dnf install -y wireguard-tools nftables iproute libnotify polkit python3-pyqt6 python3-gobject qt6-qtsvg qt6-qtwayland tar ;;
        *" opensuse"*|*" suse "*) sudo zypper --non-interactive install wireguard-tools nftables iproute2 libnotify-tools polkit pkexec python3-PyQt6 python3-gobject qt6-wayland curl tar ;;
        *) die "unsupported package manager. Install ${missing[*]} and run this command again." \
            "Paket yöneticisi desteklenmiyor. ${missing[*]} paketlerini kurup bu komutu tekrar çalıştır." ;;
    esac
fi
for t in wg nft ip ss pkexec curl tar; do command -v "$t" >/dev/null || die "$t is still missing" "$t hâlâ eksik."; done
qt_ready || die "Python 3 needs GIO and PyQt6 with DBus and SVG support" "Python 3 için GIO ve DBus ile SVG destekli PyQt6 gerekir."

stop_desktop
if [ -x "$PREFIX/sideroute" ]; then
    # Older installs already have a Plasma choice, or no binding on X11.
    mkdir -p "$PREFS"
    if [ ! -e "$PREFS/shortcut" ]; then printf none >"$PREFS/shortcut"; fi
    say "$(label 'Updating Sideroute. Your choices will be kept.' 'Sideroute güncelleniyor. Seçimlerin korunacak.')"
else
    say "$(label 'Installing Sideroute…' 'Sideroute kuruluyor…')"
fi
sudo mkdir -p "$PREFIX" "$SHARE" /etc/sudoers.d
sudo install -o root -g root -m 644 "$DATA/desktop/"{desktop,shortcuts,x11,indicator,portal}.py "$DATA/desktop/"{sideroute,tunnel,tray-on,tray-off,tray-warn}.svg "$DATA/install.sh" "$SHARE/"
install -Dm644 "$DATA/desktop/sideroute.desktop" "$LAUNCHER"
install -Dm644 "$DATA/desktop/sideroute.svg" "$ICON"
mkdir -p "$AUTOSTART"
sed '/^Exec=/s/$/ --login/' "$LAUNCHER" > "$AUTOSTART/sideroute.desktop"
sudo install -m 755 -o root -g root "$BIN_DIR/sideroute" "$PREFIX/sideroute"
sudo install -m 755 -o root -g root "$BIN_DIR/sideroute-helper" "$PREFIX/sideroute-helper"
H="$PREFIX/sideroute-helper"
cat > "$TMP/sudoers" <<EOF
# sideroute: lets UID $USER_ID run these network helper commands without a password.
# Pairing and unpairing still ask for it.
#$(id -u) ALL=(root) NOPASSWD: $H up, $H down, $H status, $H kill-sockets *
EOF
sudo visudo -cqf "$TMP/sudoers" || die "generated sudoers rule is invalid" "Oluşturulan sudoers kuralı geçersiz."
sudo install -m 440 -o root -g root "$TMP/sudoers" "$SUDOERS"
if [ "$LEGACY" != "$SUDOERS" ]; then sudo rm -f "$LEGACY"; fi

# ---- user session --------------------------------------------------------------------------------
mkdir -p "$UNIT_DIR" "$DBUS_DIR"
install -m 644 "$DATA/systemd/sideroute.service" "$DATA/systemd/sideroute-holder.service" \
    "$DATA/systemd/app-sideroute.slice" "$UNIT_DIR/"
install -m 644 "$DATA/dbus/$DBUS_NAME.service" "$DBUS_DIR/"
systemctl --user daemon-reload
systemctl --user enable sideroute.service
systemctl --user restart sideroute.service

if command -v kpackagetool6 >/dev/null && command -v kwriteconfig6 >/dev/null; then
    if kpackagetool6 --type=KWin/Script -s sideroute >/dev/null 2>&1; then
        kpackagetool6 --type=KWin/Script -u "$DATA/kwin" >/dev/null
    else
        kpackagetool6 --type=KWin/Script -i "$DATA/kwin" >/dev/null
    fi
    # Match the desktop app's Qt locale. KWin scripts can read their own config.
    language=$(LC_ALL="$DESKTOP_LOCALE" /usr/bin/python3 -I -c 'from PyQt6.QtCore import QLocale; print(QLocale.system().name())')
    kwriteconfig6 --file kwinrc --group Script-sideroute --key Language "$language"
    kwriteconfig6 --file kwinrc --group Plugins --key siderouteEnabled true
    kwin_script unloadScript s sideroute >/dev/null || true
    kwin_reload
fi

# ---- pairing -------------------------------------------------------------------------------------
if [ "$PAIR" = 1 ]; then
    st="$(sudo -n "$H" status)"
    if grep -q '^paired: yes' <<<"$st"; then
        say "$(label 'Keeping your current connection.' 'Mevcut bağlantın korunuyor.')"
    else
        if [ -z "$CODE" ] || [ "$CODE" = warp ]; then
            say "$(label 'Setting up free Cloudflare WARP' 'Ücretsiz Cloudflare WARP ayarlanıyor') · https://www.cloudflare.com/application/terms/"
            CODE=warp
        else
            say "$(label 'Pairing with your server…' 'Sunucunla eşleştiriliyor…')"
        fi
        printf '%s' "$CODE" | sudo "$H" pair >/dev/null || die 'Setup stopped. Open Sideroute to retry WARP or pair with your server in Advanced options.' 'Kurulum tamamlanamadı. Sideroute’u açıp WARP’ı tekrar dene veya Gelişmiş seçenekler’den sunucunla eşleştir.'
    fi
fi
if [ "$PAIR" = 1 ]; then
    say "$(label 'Sideroute is ready.' 'Sideroute hazır.')"
    say "$(label 'Open an app, then turn on its switch in Sideroute. Your choice is saved.' 'Bir uygulama aç, ardından Sideroute’ta o uygulamanın anahtarını aç. Seçimin kaydedilir.')"
else
    say "$(label 'Open Sideroute to choose a connection.' 'Bağlantı seçmek için Sideroute’u aç.')"
fi
say "$(label 'Run setup again to update. To remove Sideroute and its pairing, run sideroute uninstall.' 'Güncellemek için kurulumu tekrarla. Sideroute’u ve eşleştirmeyi kaldırmak için sideroute uninstall komutunu çalıştır.')"
if [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    LC_ALL="$DESKTOP_LOCALE" nohup /usr/bin/python3 -I "$SHARE/desktop.py" </dev/null >/dev/null 2>&1 &
fi
