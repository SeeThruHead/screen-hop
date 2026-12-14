#!/usr/bin/env bash
set -euo pipefail

usage="usage: install-home.sh [--host]   (on the Mac mini: release build signed with the Apple Development identity, installed as user agents)"
here=$(cd "$(dirname "$0")/.." && pwd)
out="$here/build/home"
identity=${SIGN_IDENTITY:-Apple Development}

[ "${1:-}" = "-h" ] && { echo "$usage"; exit 0; }
security find-identity -v -p codesigning | grep -q "$identity" || {
  echo "no codesigning identity matching '$identity': grants would not survive a reinstall" >&2
  exit 1
}

SIGN_IDENTITY="$identity" "$here/Scripts/package-work-mac.sh" "$out" >/dev/null
"$out/screen-hop-work-mac/install.sh" --name mac-mini --home "$@"
codesign -dv "$HOME/Applications/ScreenHop.app" 2>&1 | grep -E '^(Identifier|Authority=Apple Development|TeamIdentifier)'
echo "installed from $(cat "$out/screen-hop-work-mac/COMMIT")"
