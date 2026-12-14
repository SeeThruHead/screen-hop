---
id: sh-4f2o
status: in_progress
deps: [sh-abzi, sh-8bwf]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# Install hopd and the app on the Mac mini as launchd user agents

Build, sign and install on the Mac mini (through sth-seat from STHDEV), launchd user agents for hopd and the app, policy from docs/design.md, pairing with STHDEV.

## Acceptance Criteria

Both start at login, link to STHDEV over the fastest link, survive reboots. Proof: hop status on both machines showing the link and agreed channels.


## Notes

**2026-12-14T11:44:16Z**

Installed 2026-12-14 from main (1f3fa61, launchd bootstrap fix 8af2151). Mac mini: macos/Scripts/install-home.sh (release, app + hopd + hop signed Apple Development, TeamIdentifier 7C948CA8W5), launchd agents vip.sthloc.screen-hop.hopd (--notifier app) and vip.sthloc.screen-hop.app (no --host yet, so nothing asks for Screen Recording before Shane is there). STHDEV: deploy/install-linux.sh --host, user units hopd, hop-viewer, hop-host enabled (binaries in ~/.local/bin). hop init mac-mini / sthdev, keys pinned both ways by hand (hop pair), policy mac-mini<->sthdev all channels; work-mac entries are commented placeholders on both (a rule needs the key, which only exists after the work Mac install). Proof: hop status on both: 'mac-mini over lan at 192.168.0.219:49380' / 'sthdev over lan at 192.168.0.149:...', all five channels each way; handshake 2.3 ms, round trip about 0.4 to 0.5 ms. Wake round trip each way: sthdev->mac-mini enqueue_to_ack 22 ms, in mac-mini inbox (shown=false until the app has notification permission); mac-mini->sthdev enqueue_to_ack 7 ms, wake_shown on STHDEV 7 ms after receipt (D-Bus notification). Found: the Mac mini's launchd hopd cannot dial LAN addresses (macOS Local Network privacy; nc from the same context fails too), so its tailnet dial replaced the LAN link; the mini's policy now has no reach and STHDEV dials (lower key). Thunderbolt: cable not connected (no thunderbolt-net interface on STHDEV, ASM4242 controller present; bridge0 members en2/en3 inactive on the mini). Open: reboot survival not tested, Thunderbolt link, Local Network grant. Monday steps: ~/tmp/investigations/screen-hop/monday.html
