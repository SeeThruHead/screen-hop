#!/usr/bin/env bash
set -euo pipefail

root=${1:-$HOME/tmp/screen-hop-demand}
idle=${IDLE_SECONDS:-4}
watch=${WATCH_SECONDS:-5}
here=$(cd "$(dirname "$0")" && pwd)
probe="$here/../.build/release/hop-probe"
pair="$here/local-pair.sh"
log="$root/capture.log"

trap '"$pair" stop "$root"' EXIT
"$pair" start "$root"

echo "== synthetic capture attached, nobody watching for ${idle} s, a viewer for ${watch} s, nobody for ${idle} s"
"$probe" capture --state-dir "$root/host/state" --seconds $((idle * 2 + watch + 1)) --fps 60 >"$log" 2>&1 &
capture=$!
sleep "$idle"
"$probe" view --state-dir "$root/viewer/state" --peer work-mac --seconds "$watch" --verify | tail -1
sleep "$idle"
wait "$capture" || true

echo "== capture source: attach, every change of frames wanted, frames sent"
grep -E '"event":"(attached|frames_wanted|capture_summary|refused)"' "$log"
echo "== hopd demand metrics on the host"
grep -hE '"event":"capture_demand"' "$root/host/state/metrics.jsonl" | tail -4
