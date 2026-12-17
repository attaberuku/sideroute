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

# Hosted runners allow the runner to replace /usr/local/bin programs.
# Reproduce a normal root-owned desktop hierarchy before installing sudo rules.
sudo chown root:root /usr/local /usr/local/bin /usr/local/share
sudo chmod go-w /usr/local /usr/local/bin /usr/local/share
source tests/release-fixture.sh
bin="$web/bin"
mkdir "$bin"
tar -xzf dist/sideroute-linux-x86_64.tar.gz -C "$bin" --strip-components=1 sideroute-linux-x86_64/sideroute-helper
install -m 755 dist/sideroute-server-x86_64-linux-musl "$bin/sideroute-server"
mkdir -p /tmp/fixture
install_client() { curl -fsSL "$latest/install-client.sh" | bash -s -- --no-pair; }
# Corruption must stop before installing anything.
cp dist/SHA256SUMS /tmp/checksums
sed -i 's/^[0-9a-f]\{64\}/0000000000000000000000000000000000000000000000000000000000000000/' dist/SHA256SUMS
printf '#!/bin/sh\ntouch /tmp/fixture/asked-for-sudo\nexit 1\n' >/tmp/fixture/sudo
chmod +x /tmp/fixture/sudo
if PATH="/tmp/fixture:$PATH" install_client; then exit 1; fi
test ! -e /tmp/fixture/asked-for-sudo
rm /tmp/fixture/sudo
test ! -e /usr/local/bin/sideroute-helper
mv /tmp/checksums dist/SHA256SUMS
install_client
install_client
if [[ -n ${RELEASE_TAG:-} ]]; then [[ $(sideroute version) == "sideroute ${RELEASE_TAG#v}" ]]; fi
test -f "$HOME/.config/autostart/sideroute.desktop"
test -f "$HOME/.local/share/applications/sideroute.desktop"
sudo visudo -cf "/etc/sudoers.d/sideroute-uid-$(id -u)" >/dev/null
sudo -n /usr/local/bin/sideroute-helper status | grep -q 'paired: no'
systemctl --user start sideroute.service sideroute-holder.service
sideroute desktop-state | python3 -c 'import sys,json; assert json.load(sys.stdin)["health"] == "unpaired"'
QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I /usr/local/share/sideroute/desktop.py --login &
gui=$!
sleep 2
QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I /usr/local/share/sideroute/desktop.py --stop
wait "$gui"
# Render and exercise both menus without changing real routing or invoking polkit.
for locale in en_US.UTF-8 tr_TR.UTF-8; do
    LC_ALL="$locale" QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I - <<'PYTHON'
import sys
sys.path.insert(0, "/usr/local/share/sideroute")
import desktop as ui
app = ui.QApplication([])
ui.Desktop.refresh = lambda self: None
ui.Desktop.run = lambda *args: None
ui.catalog = lambda: {name.lower(): (name, "") for name in ("Firefox", "Brave", "Spotify")}
window = ui.Desktop()
calls = []
window.run = lambda args, *a, **kw: calls.append(args)
window.render(dict(health="connected", warp=True, active={"/firefox": ["Firefox", 0]},
                   available={"/brave": ["Brave", 4120], "/spotify": ["Spotify", 6452],
                              "/agent": ["Background", 3120]}))
window.show()
app.processEvents()
assert not window.grab().isNull()
labels = (window.active_title.text(), window.available.accessibleName(), window.search.placeholderText())
assert labels == ui.t(("Using Sideroute", "Other running apps", "Find an app…"),
                      ("Sideroute kullananlar", "Çalışan diğer uygulamalar", "Uygulama ara…"))
assert not window.findChildren(ui.QPlainTextEdit)
assert {ui.DETAILS, ui.ADVANCED} <= {b.text() for b in window.findChildren(ui.QPushButton)}
assert window.available.count() == 2
assert "6452" not in window.available.item(1).text()
assert window.active.item(0).checkState() == ui.Qt.CheckState.Checked
window.search.setText("spot")
assert window.available.item(0).isHidden() and not window.available.item(1).isHidden()
window.available.itemClicked.emit(window.available.item(1))
window.active.itemClicked.emit(window.active.item(0))
menu = next(a.menu() for a in window.menu.actions() if a.text() == ui.ROUTE)
assert menu.actions()[0].text() == window.search.placeholderText()
menu.actions()[1].trigger()
for text in (ui.WARP, ui.REPORT, ui.OFF, ui.QUIT):
    next(a for a in window.menu.actions() if a.text() == text).trigger()
assert calls == [["select", "/spotify"], ["forget", "/firefox"], ["select", "/brave"],
                 ["/usr/local/bin/sideroute-helper", "pair"], ["report"], ["off"], ["pause"]]
# Extended UI checks. Never start the helper, ask for authorization or change a route.
ui.CLI = "/bin/true"
assert window.search.accessibleName() == window.search.placeholderText()
window.search.clear()
for health in ("unknown", "unpaired", "broken", "down", "waiting", "stale", "connected"):
    window.render(dict(health=health, warp=False, active={}, available={}))
    app.processEvents()
    assert window.setup.isVisible() == (health == "unpaired")
    assert window.hint.isVisible()
    assert window.banner.title.text()
# Preserve the focused app and the partly scrolled top row when an app closes.
rows = {f"image:{i}": [f"App {i:03} " + "Ğ" * 80, i] for i in range(100)}
def render_apps():
    window.render(dict(health="connected", warp=True, active={}, available=rows.copy()))
    app.processEvents()
render_apps()
view = window.available
view.setCurrentRow(35)
view.verticalScrollBar().setValue(32 * ui.ROW + 3)
before = view.itemAt(2, 0).text()
selected = view.currentItem().text()
del rows["image:10"]
render_apps()
assert view.itemAt(2, 0).text() == before
assert view.currentItem().text() == selected
assert view.currentItem().data(ui.ROLE.AccessibleTextRole).endswith(ui.t("Off", "Kapalı"))
# Closing while the refresh process is still starting must leave the chooser alive.
window.details()
dialog = window.findChild(ui.QDialog)
dialog.reject()
app.processEvents()
assert window.isVisible()
PYTHON
done
# A local test peer lets the real daemon move a scope without Internet access.
sudo install -d -m 700 /etc/sideroute
sudo bash -c 'umask 077; wg genkey >/etc/sideroute/private.key'
sudo tee /etc/sideroute/client.json >/dev/null <<EOF
{"server_public_key":"$(wg genkey | wg pubkey)","endpoint":"127.0.0.1:51820",
"client_address":"10.77.0.2/32","server_address":"10.77.0.1","dns":["1.1.1.1"],
"allowed_ips":["0.0.0.0/0"],"mtu":1280,"persistent_keepalive":25}
EOF
cp /usr/bin/sleep /tmp/fixture/sr-program
systemd-run --user --scope --slice=app.slice --unit=sr-test /tmp/fixture/sr-program 120 &
scope=$!
sleep 1
pid=$(systemctl --user show sr-test.scope -p ControlGroup --value)
pid=$(head -1 "/sys/fs/cgroup$pid/cgroup.procs")
sideroute toggle "$pid"
grep -q app-sideroute.slice "/proc/$pid/cgroup"
cat >/tmp/fixture/curl <<'EOF'
#!/bin/sh
printf 'ip=192.0.2.123\nwarp=off\n'
EOF
chmod +x /tmp/fixture/curl
PATH="/tmp/fixture:$PATH" sideroute report >/tmp/report
grep -q "Same exit IP: true" /tmp/report
if grep -Eq '192\.0\.2|127\.0\.0|10\.77\.' /tmp/report; then exit 1; fi
# Full application exit, daemon restart (as at login), and a new unit/PID.
kill "$pid"
wait "$scope" || true
systemctl --user restart sideroute
systemd-run --user --scope --slice=app.slice --unit=sr-return sh -c 'echo $$ >/tmp/sr-pid; exec /tmp/fixture/sr-program 120' &
scope=$!
for _ in {1..100}; do
    if [ -s /tmp/sr-pid ] && grep -q app-sideroute.slice "/proc/$(cat /tmp/sr-pid)/cgroup"; then break; fi
    sleep .05
done
pid=$(cat /tmp/sr-pid)
grep -q app-sideroute.slice "/proc/$pid/cgroup"
sideroute pause
if grep -q app-sideroute.slice "/proc/$pid/cgroup"; then exit 1; fi
sideroute resume
grep -q app-sideroute.slice "/proc/$pid/cgroup"
sideroute off
test "$(cat "$HOME/.config/sideroute/apps.json")" = '{}'
if grep -q app-sideroute.slice "/proc/$pid/cgroup"; then exit 1; fi
kill "$pid" || true
wait "$scope" || true
bash tests/linux-app.sh
sideroute uninstall
test ! -e "$HOME/.config/sideroute/apps.json"
sudo test ! -e /etc/sideroute/private.key
test ! -e /usr/local/share/sideroute
test ! -e /usr/local/bin/sideroute-helper
test ! -e "$HOME/.config/autostart/sideroute.desktop"
test ! -e "$HOME/.local/share/applications/sideroute.desktop"
sudo test ! -e "/etc/sudoers.d/sideroute-uid-$(id -u)"

# Separate client config and distinct interface so both ends can share a runner.
server_install() {
    curl -fsSL "$latest/install-server.sh" | sudo bash -s -- --endpoint 127.0.0.1 --interface sr-server --no-pair
}
server_install
server_install
if curl -fsSL "$latest/install-server.sh" | sudo bash -s -- --port 0 --no-pair; then exit 1; fi
if [[ -n ${RELEASE_TAG:-} ]]; then [[ $(sideroute-server version) == "sideroute-server ${RELEASE_TAG#v}" ]]; fi
systemctl is-active -q sideroute-wg.service
systemctl is-active -q sideroute.service
sudo sideroute-server pair --no-qr | awk '/^    sr1:/{print $1}' |
    sudo env -u SUDO_UID SIDEROUTE_CONFIG_DIR=/run/sr-client "$bin/sideroute-helper" pair
sudo sideroute-server status | grep -q '1 paired'
sudo touch /var/lib/sideroute/keep-me
sudo bash server/install.sh --uninstall --purge
sudo test -f /var/lib/sideroute/keep-me
sudo test ! -e /var/lib/sideroute/state.json
sudo rm /var/lib/sideroute/keep-me
sudo rmdir /var/lib/sideroute
sudo test ! -e /etc/sideroute/server.key
test ! -e /usr/local/bin/sideroute-server
sudo env -u SUDO_UID SIDEROUTE_CONFIG_DIR=/run/sr-client "$bin/sideroute-helper" unpair

# Ubuntu restricts unprivileged user namespaces by default.
sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0
sudo modprobe wireguard
sudo modprobe nft_socket
tests/e2e-netns.sh "$bin"
