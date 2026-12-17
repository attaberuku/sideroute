#!/usr/bin/env bash
# Disposable runner only, after linux-install sets up the local test client.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
t=$(mktemp -d)
peer() { sudo ip netns exec sr-peer "$@"; }
cleanup() {
    touch "$t/stop"
    sideroute off || true
    sudo ip netns pids sr-peer | xargs -r sudo kill
    sudo ip netns del sr-peer
    rm -rf "$t"
}
trap cleanup EXIT
sudo ip netns add sr-peer
sudo ip link add sr-direct type veth peer name eth0 netns sr-peer
sudo ip addr add 192.0.2.2/24 dev sr-direct
sudo ip link set sr-direct up
peer ip link set lo up
peer ip addr add 192.0.2.1/24 dev eth0
peer ip addr add 198.51.100.1/32 dev lo
peer ip link set eth0 up
sudo ip route add 198.51.100.1 via 192.0.2.1
sudo ip addr add 2001:db8::2/64 dev sr-direct nodad
peer ip addr add 2001:db8::1/64 dev eth0 nodad
umask 077
wg genkey >"$t/key"
peer ip link add wg0 type wireguard
peer wg set wg0 listen-port 51820 private-key "$t/key" peer "$(sudo sh -c 'wg pubkey </etc/sideroute/private.key')" allowed-ips 10.77.0.2/32
peer ip addr add 10.77.0.1/24 dev wg0
peer ip link set wg0 up
sudo tee /etc/sideroute/client.json >/dev/null <<JSON
{"server_public_key":"$(wg pubkey <"$t/key")","endpoint":"192.0.2.1:51820",
"client_address":"10.77.0.2/32","server_address":"10.77.0.1","dns":["1.1.1.1"],
"allowed_ips":["0.0.0.0/0"],"mtu":1280,"persistent_keepalive":25}
JSON
cat >"$t/peer.py" <<'PY'
import socket, threading, pathlib
def echo(family, addr, port):
    s = socket.socket(family, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4*1024*1024)
    s.bind((addr, port))
    while True:
        data, peer = s.recvfrom(2048)
        s.sendto(data if port == 9000 else peer[0].encode(), peer)
for args in [(2, "198.51.100.1", 443), (2, "198.51.100.1", 9000), (10, "2001:db8::1", 443)]:
    threading.Thread(target=echo, args=args, daemon=True).start()
with socket.create_server(("198.51.100.1", 443)) as server:
    pathlib.Path(__file__).with_name("ready").touch()
    while True:
        client, peer = server.accept()
        with client:
            client.sendall(peer[0].encode())
PY
peer python3 "$t/peer.py" &
for _ in {1..100}; do [[ ! -e $t/ready ]] || break; sleep .05; done
test -e "$t/ready"
cat >"$t/app.py" <<'PY'
import os, socket, sys, time, pathlib
base, name = sys.argv[1:]
file = pathlib.Path(base, name)
file.with_suffix(".pid").write_text(str(os.getpid()))
target = ("198.51.100.1", 443)
udp = socket.socket(2, 2)
connected = socket.socket(2, 2)
connected.connect(target)
v6 = socket.socket(10, 2)
def probe(s, addr):
    s.settimeout(.15)
    try:
        if addr: s.sendto(b"probe", addr)
        else: s.send(b"probe")
        return s.recv(128).decode()
    except OSError: return "blocked"
while not pathlib.Path(base, "stop").exists():
    try:
        with socket.create_connection(target, timeout=.15) as tcp:
            source = tcp.recv(128).decode()
    except OSError: source = "blocked"
    result = [source, probe(udp,target), probe(connected,None), probe(v6,("2001:db8::1",443))]
    file.write_text(" ".join(result))
    time.sleep(.05)
PY
start_app() {
    mkdir -p "$t/$1"
    cp "$(command -v python3)" "$t/$1/$2"
    systemd-run --user --slice=app.slice --unit="app-sr-$3" "$t/$1/$2" "$t/app.py" "$t" "$3"
}
expect() {
    local result
    case "$2" in
        direct) result="192.0.2.2 192.0.2.2 192.0.2.2 2001:db8::2";;
        tunnel) result="10.77.0.2 10.77.0.2 10.77.0.2 blocked";;
        blocked) result="blocked blocked blocked blocked";;
    esac
    for _ in {1..120}; do
        if [[ -f $t/$1 && $(cat "$t/$1") == "$result" ]]; then echo "$1: $result"; return; fi
        sleep .1
    done
    cat "$t/$1" || true
    return 1
}
# Set STREAM_SECONDS=180 for the longer simultaneous voice/video and control run.
if [[ ${STREAM_SECONDS:-0} -gt 0 ]]; then
cat >"$t/stream.py" <<'PY'
import socket, sys, time, select
duration, rate, size = map(int, sys.argv[1:])
s = socket.socket(2,2)
s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4*1024*1024)
s.connect(("198.51.100.1",9000))
s.settimeout(.2)
for _ in range(50):
    s.send(b"ready")
    try:
        if s.recv(2048) == b"ready": break
    except (TimeoutError, ConnectionRefusedError): pass
else: raise RuntimeError("echo peer not ready")
seen = set()
start = time.monotonic()
count = rate*duration
seq = 0
deadline = start
while seq < count or time.monotonic() < deadline + 1:
    now = time.monotonic()
    if seq < count and now >= deadline:
        s.send(seq.to_bytes(4,"big") + bytes(size-4))
        seq += 1
        deadline = max(deadline+1/rate, now)
    if select.select([s],[],[],max(0,deadline-now) if seq<count else .1)[0]:
        seen.add(int.from_bytes(s.recv(2048)[:4],"big"))
print("tunnel" if "app-sideroute" in open("/proc/self/cgroup").read() else "direct", rate, size, count, len(seen), "lost", count-len(seen), "first missing",sorted(set(range(count))-seen)[:10])
assert len(seen) >= count*.999
PY
python3 "$t/stream.py" "$STREAM_SECONDS" 500 1200 &
baseline=$!
sideroute run bash -ec '
    python3 "$1/stream.py" "$2" 50 160 &
    voice=$!
    python3 "$1/stream.py" "$2" 500 1200
    wait "$voice"
' _ "$t" "$STREAM_SECONDS"
wait "$baseline"
fi
start_app fixture/app-1.0 Main first
start_app fixture/app-1.0 Encoder helper
start_app elsewhere Main unrelated
expect first direct
expect helper direct
sideroute toggle "$(cat "$t/first.pid")"
expect first tunnel
expect helper tunnel
expect unrelated direct
# The updater runs inside the old app, launches new independent units
# through the user manager, and quits along with the old processes.
start_app other/app-1.0 Main independent
expect independent direct
sideroute toggle "$(cat "$t/independent.pid")"
expect independent tunnel
{
    echo 'set -eu'
    declare -f start_app
    cat <<'UPDATE'
t=$1
kill "$(cat "$t/first.pid")" "$(cat "$t/helper.pid")"
rm -rf "$t/fixture/app-1.0"
start_app fixture/app-1.1 Renamed second
start_app fixture/app-1.1 Media newhelper
UPDATE
} >"$t/update"
sideroute run bash "$t/update" "$t"
expect second tunnel
expect newhelper tunnel
expect unrelated direct
sideroute status --verbose >"$t/details"
for bin in Renamed Media; do grep -E "$bin .*tunnel" "$t/details"; done
sideroute toggle "$(cat "$t/second.pid")"
expect second direct
expect newhelper direct
expect independent tunnel
sideroute toggle "$(cat "$t/newhelper.pid")"
expect second tunnel
expect newhelper tunnel
sudo ip link del sroute0
expect second blocked
expect newhelper blocked
expect unrelated direct
sideroute toggle "$(cat "$t/second.pid")"
expect second direct
expect newhelper direct
