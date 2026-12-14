#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$here/build}
identity=${SIGN_IDENTITY:-$(security find-identity -v -p codesigning | grep -q "Apple Development" && echo "Apple Development" || echo -)}
app="$out/ScreenHop.app"

cd "$here"
swift build --disable-sandbox -c release --product ScreenHop
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp .build/release/ScreenHop "$app/Contents/MacOS/ScreenHop"
cp Bundle/Info.plist "$app/Contents/Info.plist"
codesign --force --options runtime --timestamp=none --sign "$identity" "$app"
codesign --verify --strict "$app"
echo "$app (signed with ${identity/#-/ad-hoc identity})"
