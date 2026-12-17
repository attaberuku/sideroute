#!/usr/bin/env bash
# Source on a disposable runner. Only the two installers exist at "latest".
# All package and checksum downloads must use their embedded tag.
set -euo pipefail
(cd dist && sha256sum -c SHA256SUMS)
web="$(mktemp -d)"
mkdir -p "$web/releases/latest/download" "$web/releases/download"
ln -s "$PWD/dist" "$web/releases/download/${RELEASE_TAG:-v0-ci}"
python3 - "$web" <<'PY' &
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os, sys
os.chdir(sys.argv[1])
server = ThreadingHTTPServer(("127.0.0.1", 0), SimpleHTTPRequestHandler)
with open("port", "w") as f:
    print(server.server_port, file=f)
server.serve_forever()
PY
http_pid=$!
trap 'kill "$http_pid" || true; rm -rf "$web"' EXIT
for _ in {1..100}; do [ ! -s "$web/port" ] || break; sleep .05; done
origin="http://127.0.0.1:$(cat "$web/port")"
latest="$origin/releases/latest/download"
for role in client server; do
    # No production environment override for privileged download URLs.
    sed 's|https://github.com/$REPO/releases/|'"$origin"'/releases/|g' \
        "dist/install-$role.sh" >"$web/releases/latest/download/install-$role.sh"
done
