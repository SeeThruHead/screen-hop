#!/usr/bin/env bash
set -euo pipefail

usage="usage: bench/headless-pair.sh [hop bench options...]   (SCREEN=1920x1080 RUNS=3 SECONDS_PER_RUN=10 BENCH_DIR=~/tmp/screen-hop-bench)"
[ "${1:-}" = "-h" ] && { echo "$usage"; exit 0; }

repo=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOP_BIN:-$repo/target/release}
root=${BENCH_DIR:-$HOME/tmp/screen-hop-bench}
screen=${SCREEN:-1920x1080}
runs=${RUNS:-3}
seconds=${SECONDS_PER_RUN:-10}
pids=()

command -v sway >/dev/null || { echo "missing sway (the headless compositor)" >&2; exit 1; }
for tool in hop hopd hop-host hop-viewer hop-pattern; do
  [ -x "$bin/$tool" ] || { echo "missing $bin/$tool: cargo build --release -p hop -p hop-linux" >&2; exit 1; }
done

clean() { exec env -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u DISPLAY -u SWAYSOCK -u DBUS_SESSION_BUS_ADDRESS "$@"; }
on() { local side=$1; shift; clean XDG_RUNTIME_DIR="$root/runtime-$side" WAYLAND_DISPLAY=wayland-1 "$@"; }
hop() { "$bin/hop" --config-dir "$root/$1/config" --state-dir "$root/$1/state" "${@:2}"; }
key() { hop "$1" pair --json | tr -d ' \n' | sed -E 's/.*"key":"([^"]+)".*/\1/'; }
started() { pids+=("$!"); }
stop_all() { kill "${pids[@]}" 2>/dev/null || true; wait 2>/dev/null || true; }
trap stop_all EXIT

rm -rf "$root"
mkdir -p "$root/a/config" "$root/b/config" "$root/runtime-a" "$root/runtime-b"
chmod 700 "$root/runtime-a" "$root/runtime-b"
printf 'output HEADLESS-1 resolution %s\ndefault_border none\n' "$screen" >"$root/sway.conf"

for side in a b; do
  clean XDG_RUNTIME_DIR="$root/runtime-$side" HOME="$root/runtime-$side" WLR_BACKENDS=headless WLR_RENDERER=pixman \
    WLR_LIBINPUT_NO_DEVICES=1 sway -c "$root/sway.conf" >"$root/sway-$side.log" 2>&1 &
  started
done
timeout 10 bash -c "until [ -S '$root/runtime-a/wayland-1' ] && [ -S '$root/runtime-b/wayland-1' ]; do sleep 0.1; done"

hop a init --name alpha >/dev/null
hop b init --name beta >/dev/null
cat >"$root/a/config/policy.yaml" <<EOF
machines:
  beta: $(key b)
allow:
  - with: [beta]
    send: [pixels, wakeup]
    receive: [input, wakeup]
EOF
cat >"$root/b/config/policy.yaml" <<EOF
machines:
  alpha: $(key a)
reach:
  alpha: ["127.0.0.1:49680"]
allow:
  - with: [alpha]
    receive: [pixels, wakeup]
    send: [input, wakeup]
EOF

"$bin/hopd" --config-dir "$root/a/config" --state-dir "$root/a/state" --listen 127.0.0.1:49680 \
  --beacon-port 49681 --notifier silent >"$root/hopd-a.log" 2>&1 &
started
hopd_a=$!
"$bin/hopd" --config-dir "$root/b/config" --state-dir "$root/b/state" --listen 127.0.0.1:49682 \
  --beacon-port 49683 --notifier silent >"$root/hopd-b.log" 2>&1 &
started
hopd_b=$!
timeout 15 bash -c "until '$bin/hop' --config-dir '$root/b/config' --state-dir '$root/b/state' status --json 2>/dev/null | tr -d ' \n' | grep -q '\"peer\":\"alpha\"'; do sleep 0.2; done"

on a "$bin/hop-pattern" --scroll >"$root/pattern.log" 2>&1 &
started
sleep 0.5
on a "$bin/hop-host" --config-dir "$root/a/config" --state-dir "$root/a/state" >"$root/host.log" 2>&1 &
started
host=$!
on b "$bin/hop-viewer" --config-dir "$root/b/config" --state-dir "$root/b/state" serve >"$root/viewer.log" 2>&1 &
started
viewer=$!
timeout 10 bash -c "until [ -S '$root/b/state/viewer.sock' ]; do sleep 0.1; done"
sleep 1

hop b bench --json --peer alpha --runs "$runs" --seconds "$seconds" --open-view --wakes 1 \
  --process "hopd-viewer-side=$hopd_b" --process "hopd-host-side=$hopd_a" \
  --process "hop-host=$host" --process "hop-viewer=$viewer" \
  --commit "$(git -C "$repo" rev-parse HEAD)" \
  --note "scenario=headless pair on one machine: two headless sway (pixman) $screen, hop-pattern --scroll on the host side" \
  --note "transport=loopback 127.0.0.1 between two isolated hopd" \
  --note "host_machine=$(hostname)" \
  --note "click_to_screen=view request with reason click sent straight to hop-viewer (no notification click)" \
  "$@"
