#!/usr/bin/env bash
set -euo pipefail

usage="usage: install-home.sh [--host] [--dev]   (on the Mac mini, installed as user agents)
  default: brew install seethruhead/tap/screen-hop (built here and signed with the Apple Development identity), agents run the brew paths
  --dev:   package this checkout and copy it into ~/.local/bin and ~/Applications (testing only)"
here=$(cd "$(dirname "$0")/.." && pwd)
out="$here/build/home"
identity=${SIGN_IDENTITY:-Apple Development}
source=brew
host=

while [ $# -gt 0 ]; do
  case $1 in
  --host) host=--host; shift ;;
  --dev) source=dev; shift ;;
  -h | --help) echo "$usage"; exit 0 ;;
  *) echo "$usage" >&2; exit 2 ;;
  esac
done

security find-identity -v -p codesigning | grep -q "$identity" || {
  echo "no codesigning identity matching '$identity': grants would not survive a reinstall" >&2
  exit 1
}

case $source in
brew)
  brew install seethruhead/tap/screen-hop
  app="$(brew --prefix)/opt/screen-hop/ScreenHop.app"
  "$(brew --prefix)/opt/screen-hop/share/screen-hop/install.sh" --name mac-mini --home --brew ${host:+"$host"}
  installed="screen-hop $(brew list --versions screen-hop | cut -d' ' -f2) from brew"
  ;;
dev)
  app="$HOME/Applications/ScreenHop.app"
  SIGN_IDENTITY="$identity" "$here/Scripts/package-work-mac.sh" "$out" >/dev/null
  "$out/screen-hop-work-mac/install.sh" --name mac-mini --home ${host:+"$host"}
  installed="$(cat "$out/screen-hop-work-mac/COMMIT") from this checkout"
  ;;
esac

codesign -dv "$app" 2>&1 | grep -E '^(Identifier|Authority=Apple Development|TeamIdentifier)'
echo "installed $installed"
