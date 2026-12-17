#!/usr/bin/env bash
# Downloads the third-party components bundled into Sideroute.exe (pinned versions and SHA-256)
# into target/payload, or the directory given as $1:
#   wireguard.dll + its license   https://download.wireguard.com/wireguard-nt/
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/target/payload}"
WGNT_URL=https://download.wireguard.com/wireguard-nt/wireguard-nt-1.1.zip
WGNT_SHA256=dceb30a9bc4be48cce0f74160fc88a585a2c2627366e8f846fc6658f9038dace

mkdir -p "$OUT"
fetch() { # url sha256 file
    if [ -f "$3" ] && echo "$2  $3" | sha256sum -c --quiet - 2>/dev/null; then return; fi
    curl -fsSL -o "$3.part" "$1"
    echo "$2  $3.part" | sha256sum -c --quiet - || { echo "checksum mismatch: $1" >&2; rm -f "$3.part"; exit 1; }
    mv "$3.part" "$3"
}
fetch "$WGNT_URL" "$WGNT_SHA256" "$OUT/wireguard-nt.zip"
# python3 on Linux; on Windows (Git Bash) usually just "python"
PY=""
for p in python3 python; do
    if "$p" -c 'import zipfile' >/dev/null 2>&1; then PY="$p"; break; fi
done
[ -n "$PY" ] || { echo "python is needed" >&2; exit 1; }
"$PY" - "$OUT" <<'PY'
import sys, zipfile
out = sys.argv[1]
z = zipfile.ZipFile(f"{out}/wireguard-nt.zip")
open(f"{out}/wireguard.dll", "wb").write(z.read("wireguard-nt/bin/amd64/wireguard.dll"))
open(f"{out}/wireguard-nt-LICENSE.txt", "wb").write(z.read("wireguard-nt/LICENSE.txt"))
PY
echo "$OUT"
