#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
repo=$(cd "$here/.." && pwd)
out=${1:-$here/build}
package="$out/screen-hop-work-mac"

cd "$repo"
CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP=false \
  cargo build --locked --release -p hop --bin hopd --bin hop
SIGN_IDENTITY=${SIGN_IDENTITY:--} "$here/Scripts/bundle.sh" "$out"

rm -rf "$package" "$package.zip"
mkdir -p "$package/bin" "$package/launchd"
ditto "$out/ScreenHop.app" "$package/ScreenHop.app"
install -m 755 target/release/hopd target/release/hop "$package/bin/"
codesign --force --options runtime --timestamp=none --sign "${SIGN_IDENTITY:--}" "$package/bin/hopd" "$package/bin/hop"
install -m 644 "$here/Install/hopd.plist" "$here/Install/app.plist" "$package/launchd/"
install -m 644 "$here/Install/policy.work-mac.yaml" "$here/Install/INSTALL.md" "$package/"
install -m 755 "$here/Install/install.sh" "$here/Install/uninstall.sh" "$package/"
git -C "$repo" rev-parse HEAD >"$package/COMMIT"
(cd "$out" && ditto -c -k --keepParent screen-hop-work-mac screen-hop-work-mac.zip)
shasum -a 256 "$package.zip" | tee "$package.zip.sha256"
