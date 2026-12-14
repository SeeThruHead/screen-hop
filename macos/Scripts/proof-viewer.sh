#!/usr/bin/env bash
set -euo pipefail

root=${1:-$HOME/tmp/screen-hop-pair}
here=$(cd "$(dirname "$0")" && pwd)
app="${APP:-$here/../.build/release/ScreenHop}"
probe="$here/../.build/release/hop-probe"
pair="$here/local-pair.sh"

trap '"$pair" stop "$root"; kill "${app_pid:-0}" "${capture_pid:-0}" 2>/dev/null || true' EXIT
"$pair" start "$root"
"$probe" capture --state-dir "$root/host/state" --seconds 20 --fps 60 >"$root/capture.log" 2>&1 &
capture_pid=$!
sleep 1
"$app" --state-dir "$root/viewer/state" --no-notifications --view work-mac --back-after "${BACK_AFTER:-6}" >"$root/app.log" 2>&1 &
app_pid=$!
sleep $(( ${BACK_AFTER:-6} + 3 ))
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true
echo "== app log"
cat "$root/app.log"
echo "== viewer hopd metrics"
grep -hE '"event":"(view_shown|back_done|frame_client_attached|frame_delivered)"' "$root/viewer/state/metrics.jsonl" | tail -6
