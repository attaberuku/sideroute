#!/usr/bin/env bash
# Builds release archives into dist/:
#   sideroute-server-<arch>-linux-musl     static server binary
#   sideroute-linux-<arch>.tar.gz          client binaries + data files
#   SHA256SUMS
#   --installers TAG stamps install-{client,server}.sh after both architectures are assembled
#   --stage DIR ARCH packages prebuilt test binaries with the same layout
# usage: scripts/package.sh <rust-target>      e.g. x86_64-unknown-linux-musl
set -euo pipefail
export LC_ALL=C
TARGET="${1:?rust target, e.g. x86_64-unknown-linux-musl}"
ARCH="${TARGET%%-*}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
OUT="$ROOT/dist"; mkdir -p "$OUT"
if [ "$TARGET" = --installers ]; then
    tag="${2:?release tag required}"
    [[ "$tag" =~ ^v[0-9][a-zA-Z0-9._+-]*$ ]] || { echo "invalid release tag" >&2; exit 1; }
    for role in client server; do
        sed "s/^RELEASE_TAG=.*/RELEASE_TAG=$tag/" "$role/install.sh" >"$OUT/install-$role.sh"
        grep -Fxq "RELEASE_TAG=$tag" "$OUT/install-$role.sh"
        bash -n "$OUT/install-$role.sh"
    done
    (cd "$OUT" && sha256sum install-{client,server}.sh sideroute-server-*-linux-musl sideroute-linux-*.tar.gz >SHA256SUMS)
    exit 0
fi
if [ "$TARGET" = --stage ]; then
    REL="${2:?binary directory required}"
    ARCH="${3:?architecture required}"
else
    "${CARGO:-cargo}" build --release --locked --target "$TARGET" --workspace
    REL="target/$TARGET/release"
fi
cp "$REL/sideroute-server" "$OUT/sideroute-server-$ARCH-linux-musl"
PKG="$OUT/sideroute-linux-$ARCH"
rm -rf "$PKG"; mkdir -p "$PKG/share"
cp "$REL/sideroute" "$REL/sideroute-helper" "$PKG/"
cp -r client/systemd client/dbus client/kwin client/desktop client/install.sh "$PKG/share/"
cp LICENSE-MIT LICENSE-APACHE README.md "$PKG/"
tar -C "$OUT" -czf "$OUT/sideroute-linux-$ARCH.tar.gz" "sideroute-linux-$ARCH"
rm -rf "$PKG"
(cd "$OUT" && sha256sum sideroute-server-*-linux-musl sideroute-linux-*.tar.gz > SHA256SUMS)
ls -l "$OUT"
