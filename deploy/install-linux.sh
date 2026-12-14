#!/usr/bin/env bash
set -euo pipefail

usage="usage: deploy/install-linux.sh [--name sthdev] [--host]   (release build into ~/.local/bin, user units enabled)"
name=sthdev
host=no

while [ $# -gt 0 ]; do
  case $1 in
  --name) name=$2; shift 2 ;;
  --host) host=yes; shift ;;
  *) echo "$usage" >&2; exit 2 ;;
  esac
done

repo=$(cd "$(dirname "$0")/.." && pwd)
bin="$HOME/.local/bin"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
config="${XDG_CONFIG_HOME:-$HOME/.config}/screen-hop"

cd "$repo"
cargo build --locked --release -p hop -p hop-linux
mkdir -p "$bin" "$units"
install -m 755 target/release/hopd target/release/hop target/release/hop-viewer target/release/hop-host target/release/hop-idle "$bin/"
install -m 644 deploy/systemd/hopd.service deploy/systemd/hop-viewer.service deploy/systemd/hop-host.service "$units/"

[ -f "$config/identity.json" ] || "$bin/hop" init --name "$name"

systemctl --user daemon-reload
systemctl --user enable --now hopd.service hop-viewer.service
case $host in
yes) systemctl --user enable --now hop-host.service ;;
no) systemctl --user disable --now hop-host.service 2>/dev/null || true ;;
esac
systemctl --user restart hopd.service hop-viewer.service
[ "$host" = yes ] && systemctl --user restart hop-host.service
echo "installed $(git rev-parse --short HEAD) into $bin"
systemctl --user --no-pager --lines=0 status hopd.service hop-viewer.service hop-host.service || true
