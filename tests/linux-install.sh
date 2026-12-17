#!/usr/bin/env bash
# Disposable GitHub runner only. Never run against a developer's system.
set -euo pipefail
export LC_ALL=C
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
sudo loginctl enable-linger "$(id -un)"
sudo systemctl start "user@$(id -u).service"
sudo apt-get update -qq
sudo apt-get install -y dbus-user-session
systemctl --user show-environment >/dev/null

# Exercise the release path with a local archive and the real checksum verifier.
mkdir -p /tmp/fixture
cat >/tmp/fixture/curl <<'EOF'
#!/bin/bash
set -eu
[[ $1 == -fsSL && $2 == -o ]]
cp "$PWD/dist/${4##*/}" "$3"
EOF
chmod +x /tmp/fixture/curl
install_client() { PATH="/tmp/fixture:$PATH" bash -s -- --no-pair < client/install.sh; }
install_client
install_client
test -f "$HOME/.config/autostart/sideroute.desktop"
test -f "$HOME/.local/share/applications/sideroute.desktop"
sudo visudo -c >/dev/null
sudo -n /usr/local/bin/sideroute-helper status | grep -q 'paired: no'
systemctl --user start sideroute.service sideroute-holder.service
sideroute desktop-state | python3 -c 'import sys,json; assert json.load(sys.stdin)["health"] == "unpaired"'
QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I /usr/local/share/sideroute/desktop.py --login &
gui=$!
sleep 2
QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I /usr/local/share/sideroute/desktop.py --stop
wait "$gui"
sideroute uninstall
test ! -e /usr/local/share/sideroute
test ! -e /usr/local/bin/sideroute-helper
test ! -e "$HOME/.config/autostart/sideroute.desktop"
test ! -e "$HOME/.local/share/applications/sideroute.desktop"
sudo test ! -e "/etc/sudoers.d/sideroute-$(id -un)"

# Separate client config and distinct interface so both ends can share a runner.
server_install() {
    sudo bash server/install.sh --binary target/debug/sideroute-server --endpoint 127.0.0.1 --interface sr-server --no-pair
}
server_install
server_install
sudo sideroute-server pair --no-qr | awk '/^    sr1:/{print $1}' |
    sudo env -u SUDO_UID SIDEROUTE_CONFIG_DIR=/run/sr-client target/debug/sideroute-helper pair
sudo sideroute-server status | grep -q '1 paired'
sudo bash server/install.sh --uninstall --purge
sudo test ! -e /etc/sideroute/server.key
test ! -e /usr/local/bin/sideroute-server
sudo env -u SUDO_UID SIDEROUTE_CONFIG_DIR=/run/sr-client target/debug/sideroute-helper unpair

# Ubuntu restricts unprivileged user namespaces by default.
sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0
sudo modprobe wireguard
sudo modprobe nft_socket
tests/e2e-netns.sh
