#!/usr/bin/env bash
set -euo pipefail

usage="usage: desk-check.sh capture|viewer|notify   (run on the Mac mini, unlocked, after Scripts/bundle.sh)"
check=${1:?$usage}
root=${2:-$HOME/tmp/screen-hop-desk}
here=$(cd "$(dirname "$0")" && pwd)
app="$here/../build/ScreenHop.app/Contents/MacOS/ScreenHop"
probe="$here/../.build/release/hop-probe"
pair="$here/local-pair.sh"
hop() { "$here/../../target/release/hop" --config-dir "$root/$1/config" --state-dir "$root/$1/state" "${@:2}"; }

cleanup() {
  kill "${app_pid:-0}" "${probe_pid:-0}" 2>/dev/null || true
  "$pair" stop "$root"
}
trap cleanup EXIT

case $check in
capture)
  echo "Shares a 5K virtual screen into an isolated hopd pair and watches it with the probe."
  echo "First run: grant Screen Recording and Accessibility to ScreenHop when asked, then run again."
  "$pair" start "$root"
  "$app" --state-dir "$root/host/state" --host --no-notifications >"$root/app.log" 2>&1 &
  app_pid=$!
  sleep 4
  "$probe" view --state-dir "$root/viewer/state" --peer work-mac --seconds 15 --marker-every 0.25 | tail -1
  echo "== app log"
  cat "$root/app.log"
  echo "== host hopd: frames sent and input delivered"
  grep -hE '"event":"(frame_sent|input_delivered)"' "$root/host/state/metrics.jsonl" | tail -4
  echo "== viewer hopd: input echoed by a captured frame"
  grep -hE '"event":"input_echoed"' "$root/viewer/state/metrics.jsonl" | tail -4
  ;;
viewer)
  echo "Opens the viewer full screen on a synthetic 5K stream. Use ⌃⌥⌘B or the titlebar Back button"
  echo "(move the pointer to the top edge); it should return to the app you were in. Ctrl-C when done."
  "$pair" start "$root"
  "$probe" capture --state-dir "$root/host/state" --seconds 600 --fps 60 >"$root/capture.log" 2>&1 &
  probe_pid=$!
  sleep 1
  "$app" --state-dir "$root/viewer/state" --no-notifications --view work-mac 2>&1 | tee "$root/app.log" &
  app_pid=$!
  wait "$app_pid" || true
  ;;
notify)
  echo "Sends a wake-up from the isolated host to the isolated mini. Allow notifications from the"
  echo "menu bar item (hop ●1) on first run, then click the notification. Ctrl-C when done."
  VIEWER_NOTIFIER=app "$pair" start "$root"
  "$probe" capture --state-dir "$root/host/state" --seconds 600 --fps 30 >"$root/capture.log" 2>&1 &
  probe_pid=$!
  "$app" --state-dir "$root/viewer/state" >"$root/app.log" 2>&1 &
  app_pid=$!
  sleep 3
  hop host wake --to mac-mini "Desk check: work-mac needs you"
  echo "waiting for the click…"
  timeout 300 bash -c "until grep -q '\"event\":\"view_shown\"' '$root/viewer/state/metrics.jsonl'; do sleep 0.5; done" || true
  grep -hE '"event":"(wake_received|wake_shown|wake_clicked|view_shown)"' "$root/viewer/state/metrics.jsonl"
  cat "$root/app.log"
  ;;
*)
  echo "$usage" >&2
  exit 2
  ;;
esac
