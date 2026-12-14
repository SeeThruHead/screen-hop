#!/usr/bin/env bash
set -euo pipefail

purge=no
[ "${1:-}" = "--purge" ] && purge=yes
domain="gui/$(id -u)"

launchctl bootout "$domain/vip.sthloc.screen-hop.app" 2>/dev/null || true
launchctl bootout "$domain/vip.sthloc.screen-hop.hopd" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/vip.sthloc.screen-hop.app.plist" "$HOME/Library/LaunchAgents/vip.sthloc.screen-hop.hopd.plist"
rm -rf "$HOME/Applications/ScreenHop.app"
rm -f "$HOME/.local/bin/hopd" "$HOME/.local/bin/hop"
if [ "$purge" = yes ]; then
  rm -rf "$HOME/.config/screen-hop" "$HOME/.local/state/screen-hop" "$HOME/Library/Logs/screen-hop"
  echo "removed screen-hop, its key, policy and state"
else
  echo "removed screen-hop; key and policy kept in ~/.config/screen-hop (pass --purge to remove them)"
fi
