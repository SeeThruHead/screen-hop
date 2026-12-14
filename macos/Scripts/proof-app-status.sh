#!/usr/bin/env bash
set -euo pipefail

root=${1:-$HOME/tmp/screen-hop-pair}
here=$(cd "$(dirname "$0")" && pwd)
app="$here/../.build/release/ScreenHop"
pair="$here/local-pair.sh"

trap '"$pair" stop "$root"; kill "${app_pid:-0}" 2>/dev/null || true' EXIT
"$pair" start "$root"
"$app" --state-dir "$root/viewer/state" --no-notifications >"$root/app.log" 2>&1 &
app_pid=$!
sleep 3
echo "== restarting the hopd the app talks to"
DOWN_SECONDS=3 "$pair" restart-viewer "$root"
sleep 4
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true
echo "== app log"
cat "$root/app.log"
