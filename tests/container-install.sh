#!/usr/bin/env bash
# Disposable CI containers only. Use real package managers, sudoers and files,
# with a stand-in user manager (there is no systemd PID 1 in these images).
set -euo pipefail
export LC_ALL=C
[[ -f /.dockerenv && -f /work/client/install.sh ]]
if command -v pacman >/dev/null; then
    pacman -Sy --noconfirm --needed sudo shadow util-linux findutils
elif command -v dnf >/dev/null; then
    dnf install -y sudo shadow-utils util-linux findutils
elif command -v zypper >/dev/null; then
    # Tumbleweed mirrors occasionally change snapshots during refresh.
    zypper --non-interactive refresh || zypper --non-interactive refresh --force
    zypper --non-interactive install sudo shadow util-linux findutils
else
    apt-get update -qq
    apt-get install -y sudo util-linux findutils
fi
mkdir -p /run/systemd/system /etc/sudoers.d /usr/local/bin
useradd -m tester
printf '\nDefaults !targetpw\nroot ALL=(ALL) ALL\ntester ALL=(ALL) NOPASSWD: ALL\n@includedir /etc/sudoers.d\n' >>/etc/sudoers
printf '#!/bin/sh\nexit 0\n' >/usr/local/bin/systemctl
chmod +x /usr/local/bin/systemctl
# Test the installer with a local release fixture, without a compiler.
mkdir -p /tmp/fixture/sideroute-linux-x86_64/share
cd /tmp/fixture
cp -r /work/client/* sideroute-linux-x86_64/share/
cp /usr/bin/true sideroute-linux-x86_64/sideroute
cp /usr/bin/true sideroute-linux-x86_64/sideroute-helper
cat >curl <<'EOF'
#!/bin/bash
set -eu
cp "/tmp/fixture/${4##*/}" "$3"
EOF
chmod +x curl
sed 's/^RELEASE_TAG=""$/RELEASE_TAG="v0-ci"/' /work/client/install.sh >install-client.sh
command -v tar >/dev/null || { if command -v dnf; then dnf install -y tar gzip; else zypper --non-interactive install tar gzip; fi; }
tar czf sideroute-linux-x86_64.tar.gz sideroute-linux-x86_64
sha256sum *.tar.gz >SHA256SUMS
sudo -Hu tester bash -ec '
    export PATH="/tmp/fixture:/usr/local/bin:$PATH"
    bash -s -- --no-pair < /tmp/fixture/install-client.sh
    bash -s -- --no-pair < /tmp/fixture/install-client.sh
    test -f "$HOME/.config/autostart/sideroute.desktop"
    QT_QPA_PLATFORM=offscreen /usr/bin/python3 -I /usr/local/share/sideroute/desktop.py --stop
    bash /usr/local/share/sideroute/install.sh --uninstall --purge
    test ! -e "$HOME/.config/autostart/sideroute.desktop"
'
test ! -e /etc/sudoers.d/sideroute-uid-$(id -u tester)
test ! -e /usr/local/share/sideroute
