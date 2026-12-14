#!/usr/bin/env bash
set -euo pipefail

usage="usage: deploy/install-linux.sh [--name sthdev] [--host] [--dev]
  default: brew install seethruhead/tap/screen-hop, units run \$(brew --prefix)/bin/*
  --dev:   release build of this checkout into ~/.local/bin, units run ~/.local/bin/* (testing only)"
name=sthdev
host=no
source=brew

while [ $# -gt 0 ]; do
  case $1 in
  --name) name=$2; shift 2 ;;
  --host) host=yes; shift ;;
  --dev) source=dev; shift ;;
  -h | --help) echo "$usage"; exit 0 ;;
  *) echo "$usage" >&2; exit 2 ;;
  esac
done

repo=$(cd "$(dirname "$0")/.." && pwd)
brew_bin=/home/linuxbrew/.linuxbrew/bin
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
config="${XDG_CONFIG_HOME:-$HOME/.config}/screen-hop"
mkdir -p "$units"

case $source in
brew)
  brew install seethruhead/tap/screen-hop
  bin="$(brew --prefix)/bin"
  install -m 644 "$(brew --prefix)/opt/screen-hop/share/systemd/user/"*.service "$units/"
  installed="screen-hop $(brew list --versions screen-hop | cut -d' ' -f2) from brew"
  ;;
dev)
  bin="$HOME/.local/bin"
  mkdir -p "$bin"
  (cd "$repo" && cargo build --locked --release -p hop -p hop-linux)
  install -m 755 "$repo"/target/release/{hopd,hop,hop-viewer,hop-host,hop-idle} "$bin/"
  for unit in hopd hop-viewer hop-host; do
    sed "s|$brew_bin/|$bin/|" "$repo/deploy/systemd/$unit.service" >"$units/$unit.service"
  done
  installed="$(git -C "$repo" rev-parse --short HEAD) built into $bin"
  ;;
esac

[ -f "$config/identity.json" ] || "$bin/hop" init --name "$name"

systemctl --user daemon-reload
systemctl --user enable --now hopd.service hop-viewer.service
case $host in
yes) systemctl --user enable --now hop-host.service ;;
no) systemctl --user disable --now hop-host.service 2>/dev/null || true ;;
esac
systemctl --user restart hopd.service hop-viewer.service
[ "$host" = yes ] && systemctl --user restart hop-host.service
echo "installed $installed"
systemctl --user --no-pager --lines=0 status hopd.service hop-viewer.service hop-host.service || true
