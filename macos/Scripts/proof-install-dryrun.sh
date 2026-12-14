#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
package=${PACKAGE:-$here/build/screen-hop-work-mac}
root=${1:-$HOME/tmp/screen-hop-dryrun}
work="$root/work-home"

rm -rf "$root"
mkdir -p "$root/mini/config" "$root/sthdev/config"
hop() { "$package/bin/hop" --config-dir "$root/$1/config" --state-dir "$root/$1/state" "${@:2}"; }
key() { hop "$1" pair --json | tr -d ' \n' | sed -E 's/.*"key":"([^"]+)".*/\1/'; }
hop mini init --name mac-mini >/dev/null
hop sthdev init --name sthdev >/dev/null

echo "== install.sh into $work (no launchd)"
"$package/install.sh" --prefix "$work" --no-launchd --mac-mini-key "$(key mini)" --sthdev-key "$(key sthdev)" | sed -n '1,3p'
work_config="$work/.config/screen-hop"
work_state="$work/.local/state/screen-hop"
work_key=$("$work/.local/bin/hop" --config-dir "$work_config" --state-dir "$work_state" pair --json | tr -d ' \n' | sed -E 's/.*"key":"([^"]+)".*/\1/')
sed -i '' -e 's|mac-mini: \["mac-mini.local:49380"\]|mac-mini: ["127.0.0.1:49580"]|' -e 's|sthdev: \["sthdev.local:49380"\]|sthdev: ["127.0.0.1:49581"]|' "$work_config/policy.yaml"

cat >"$root/mini/config/policy.yaml" <<EOF
machines:
  work-mac: $work_key
allow:
  - with: [work-mac]
    channels: [pixels, input, clipboard, files, wakeup]
EOF

trap 'kill $(cat "$root"/*.pid 2>/dev/null) 2>/dev/null || true' EXIT
"$package/bin/hopd" --config-dir "$root/mini/config" --state-dir "$root/mini/state" --listen 127.0.0.1:49580 \
  --beacon-port 49582 --notifier silent >"$root/mini.log" 2>&1 &
echo $! >"$root/mini.pid"
"$work/.local/bin/hopd" --config-dir "$work_config" --state-dir "$work_state" --listen 127.0.0.1:49590 \
  --beacon-port 49592 --notifier silent >"$root/work.log" 2>&1 &
echo $! >"$root/work.pid"
timeout 15 bash -c "until '$package/bin/hop' --config-dir '$work_config' --state-dir '$work_state' status --json 2>/dev/null | tr -d ' \n' | grep -q '\"peer\":\"mac-mini\"'; do sleep 0.2; done"

echo "== work Mac's installed policy (keys elided)"
sed -E 's/(mac-mini|sthdev): [A-Za-z0-9_-]{40,}/\1: <key>/' "$work_config/policy.yaml"
echo "== hop status on the dry-run work Mac (the mini side grants every channel)"
"$work/.local/bin/hop" --config-dir "$work_config" --state-dir "$work_state" status
echo "== hop status on the mini side"
hop mini status
echo "== rendered launchd agents"
plutil -p "$work/Library/LaunchAgents/vip.sthloc.screen-hop.app.plist" | grep -A4 ProgramArguments
