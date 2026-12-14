#!/usr/bin/env bash
set -euo pipefail

root=${1:-$HOME/tmp/screen-hop-pair}
seconds=${SECONDS_TO_RUN:-15}
extra=$([ -n "${RESTART_HOST:-}" ] && echo 12 || echo 4)
here=$(cd "$(dirname "$0")" && pwd)
probe="$here/../.build/release/hop-probe"
bench="$here/../.build/release/hop-socket-bench"
pair="$here/local-pair.sh"

trap '"$pair" stop "$root"' EXIT
"$pair" start "$root"

echo "== socket cost writing 5K frames into a running hopd"
"$bench" hopd --state-dir "$root/host/state" --frames 60

echo "== synthetic 5K capture -> hopd -> hopd -> Swift viewer, bit-exact check, marker echoes"
"$probe" capture --state-dir "$root/host/state" --seconds $((seconds + extra)) --fps "${FPS:-60}" >"$root/capture.log" 2>&1 &
capture=$!
sleep 1
"$probe" view --state-dir "$root/viewer/state" --peer work-mac --seconds "$seconds" --verify | tail -1

if [ -n "${RESTART_HOST:-}" ]; then
  echo "== restarting the host's hopd under the capture source"
  "$pair" restart-host "$root"
  sleep 3
fi
wait "$capture" || true

echo "== capture source log (attach/detach)"
grep -E '"event":"(attached|detached|refused|capture_summary)"' "$root/capture.log" | tail -8
echo "== inputs injected on the host side: $(grep -c '"event":"input"' "$root/capture.log" || true)"
echo "== hopd metrics"
grep -hE '"event":"frame_sent"' "$root/host/state/metrics.jsonl" | tail -3
grep -hE '"event":"(frame_received|frame_delivered|input_echoed)"' "$root/viewer/state/metrics.jsonl" | tail -4
