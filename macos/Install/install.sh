#!/usr/bin/env bash
set -euo pipefail

usage="usage: install.sh [--name work-mac] [--mac-mini-key KEY] [--sthdev-key KEY] [--prefix DIR] [--no-launchd] [--home] [--host]"
name=work-mac
mac_mini_key=
sthdev_key=
prefix=$HOME
launchd=yes
role=work
host=no

while [ $# -gt 0 ]; do
  case $1 in
  --name) name=$2; shift 2 ;;
  --mac-mini-key) mac_mini_key=$2; shift 2 ;;
  --sthdev-key) sthdev_key=$2; shift 2 ;;
  --prefix) prefix=$2; shift 2 ;;
  --no-launchd) launchd=no; shift ;;
  --home) role=home; shift ;;
  --host) host=yes; shift ;;
  *) echo "$usage" >&2; exit 2 ;;
  esac
done

case $role in
work)
  notifier=silent
  app_arguments=("--host" "--no-notifications")
  ;;
home)
  notifier=app
  app_arguments=()
  [ "$host" = yes ] && app_arguments=("--host")
  ;;
esac

here=$(cd "$(dirname "$0")" && pwd)
bin="$prefix/.local/bin"
config="$prefix/.config/screen-hop"
state="$prefix/.local/state/screen-hop"
agents="$prefix/Library/LaunchAgents"
logs="$prefix/Library/Logs/screen-hop"
app="$prefix/Applications/ScreenHop.app"

mkdir -p "$bin" "$prefix/Applications" "$agents" "$logs"
install -m 755 "$here/bin/hopd" "$here/bin/hop" "$bin/"
rm -rf "$app"
ditto "$here/ScreenHop.app" "$app"
xattr -dr com.apple.quarantine "$app" "$bin/hopd" "$bin/hop" 2>/dev/null || true

hop() { "$bin/hop" --config-dir "$config" --state-dir "$state" "$@"; }

[ -f "$config/identity.json" ] || hop init --name "$name"

if [ "$role" = home ]; then
  echo "home install: policy left as it is in $config/policy.yaml"
elif [ -n "$mac_mini_key" ] && [ -n "$sthdev_key" ]; then
  [ -f "$config/policy.yaml" ] && cp "$config/policy.yaml" "$config/policy.yaml.before-install"
  sed -e "s|__MAC_MINI_KEY__|$mac_mini_key|" -e "s|__STHDEV_KEY__|$sthdev_key|" \
    "$here/policy.work-mac.yaml" >"$config/policy.yaml"
  chmod 600 "$config/policy.yaml"
  echo "policy written to $config/policy.yaml"
else
  echo "no peer keys given: the policy stays default-deny; fill in $here/policy.work-mac.yaml and copy it to $config/policy.yaml"
fi

render() {
  sed -e "s|__HOME__|$prefix|g" -e "s|__NOTIFIER__|$notifier|g" "$1"
}
app_argument_lines=
[ ${#app_arguments[@]} -gt 0 ] && app_argument_lines=$(printf '    <string>%s</string>\n' "${app_arguments[@]}")
render "$here/launchd/hopd.plist" >"$agents/vip.sthloc.screen-hop.hopd.plist"
app_plist=$(render "$here/launchd/app.plist")
printf '%s\n' "${app_plist/__APP_ARGUMENTS__/$app_argument_lines}" >"$agents/vip.sthloc.screen-hop.app.plist"
plutil -lint "$agents/vip.sthloc.screen-hop.hopd.plist" "$agents/vip.sthloc.screen-hop.app.plist" >/dev/null

if [ "$launchd" = yes ]; then
  domain="gui/$(id -u)"
  restart_agent() {
    launchctl bootout "$domain/$1" 2>/dev/null || true
    for _ in $(seq 50); do
      launchctl print "$domain/$1" >/dev/null 2>&1 || break
      sleep 0.2
    done
    launchctl bootstrap "$domain" "$agents/$1.plist"
  }
  restart_agent vip.sthloc.screen-hop.hopd
  restart_agent vip.sthloc.screen-hop.app
  echo "hopd and ScreenHop started as user agents"
else
  echo "launchd agents written to $agents but not loaded (--no-launchd)"
fi

echo
echo "paste this line into the other machines' policy.yaml under machines:"
hop pair
