#!/usr/bin/env bash
# Check both the artifact and the manifest against the public download names.
set -euo pipefail
export LC_ALL=C
cd dist
assets=(install-{client,server}.sh sideroute-linux-{x86_64,aarch64}.tar.gz
        sideroute-server-{x86_64,aarch64}-linux-musl SiderouteSetup.exe)
diff -u <(printf '%s\n' "${assets[@]}" SHA256SUMS | sort) <(find . -mindepth 1 -printf '%P\n' | sort)
diff -u <(sha256sum "${assets[@]}" | sort) <(sort SHA256SUMS)
sha256sum --strict -c SHA256SUMS

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for arch in x86_64 aarch64; do
    tar -xzf "sideroute-linux-$arch.tar.gz" -C "$tmp"
    machine=AArch64
    if [[ $arch == x86_64 ]]; then machine='Advanced Micro Devices X86-64'; fi
    for bin in "$tmp/sideroute-linux-$arch"/sideroute{,-helper} "sideroute-server-$arch-linux-musl"; do
        readelf -h "$bin" | grep -F "$machine"
        headers=$(readelf -l "$bin")
        [[ $headers != *INTERP* ]]
        dynamic=$(readelf -d "$bin")
        [[ $dynamic != *NEEDED* ]]
    done
done
