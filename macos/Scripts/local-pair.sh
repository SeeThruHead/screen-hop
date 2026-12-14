#!/usr/bin/env bash
set -euo pipefail

usage="usage: local-pair.sh start|stop|restart-host|restart-viewer <dir> [host-name] [viewer-name]"
action=${1:?$usage}
root=${2:?$usage}
host_name=${3:-work-mac}
viewer_name=${4:-mac-mini}
bin=${HOP_BIN:-$(cd "$(dirname "$0")/../.." && pwd)/target/release}

hop() { "$bin/hop" --config-dir "$root/$1/config" --state-dir "$root/$1/state" "${@:2}"; }

key() { hop "$1" pair --json | tr -d ' \n' | sed -E 's/.*"key":"([^"]+)".*/\1/'; }

start_daemon() {
  local machine=$1 port=$2 beacon=$3 notifier=$4
  rm -f "$root/$machine/state/hopd.addr"
  nohup "$bin/hopd" --config-dir "$root/$machine/config" --state-dir "$root/$machine/state" \
    --listen "127.0.0.1:$port" --beacon-port "$beacon" --notifier "$notifier" \
    >"$root/$machine/hopd.log" 2>&1 &
  echo $! >"$root/$machine/hopd.pid"
  timeout 10 bash -c "until [ -S '$root/$machine/state/frames.sock' ] && [ -f '$root/$machine/state/hopd.addr' ]; do sleep 0.1; done" || { cat "$root/$machine/hopd.log" >&2; exit 1; }
}

stop_daemon() {
  [ -f "$root/$1/hopd.pid" ] && kill "$(cat "$root/$1/hopd.pid")" 2>/dev/null || true
  rm -f "$root/$1/hopd.pid"
}

case $action in
start)
  mkdir -p "$root"
  [ -f "$root/host/config/identity.json" ] || hop host init --name "$host_name" >/dev/null
  [ -f "$root/viewer/config/identity.json" ] || hop viewer init --name "$viewer_name" >/dev/null
  cat >"$root/host/config/policy.yaml" <<EOF
machines:
  $viewer_name: $(key viewer)
reach:
  $viewer_name: ["127.0.0.1:49480"]
allow:
  - with: [$viewer_name]
    send: [pixels, wakeup]
    receive: [input]
EOF
  cat >"$root/viewer/config/policy.yaml" <<EOF
machines:
  $host_name: $(key host)
allow:
  - with: [$host_name]
    receive: [pixels, wakeup]
    send: [input]
EOF
  start_daemon viewer 49480 49481 "${VIEWER_NOTIFIER:-silent}"
  start_daemon host 49490 49491 silent
  timeout 15 bash -c "until \"$bin/hop\" --config-dir \"$root/viewer/config\" --state-dir \"$root/viewer/state\" status --json | tr -d ' \n' | grep -q '\"peer\":\"$host_name\"'; do sleep 0.2; done"
  echo "pair up: host $host_name ($root/host/state), viewer $viewer_name ($root/viewer/state)"
  ;;
stop)
  stop_daemon host
  stop_daemon viewer
  ;;
restart-host)
  stop_daemon host
  sleep "${DOWN_SECONDS:-2}"
  start_daemon host 49490 49491 silent
  ;;
restart-viewer)
  stop_daemon viewer
  sleep "${DOWN_SECONDS:-2}"
  start_daemon viewer 49480 49481 "${VIEWER_NOTIFIER:-silent}"
  ;;
*)
  echo "$usage" >&2
  exit 2
  ;;
esac
