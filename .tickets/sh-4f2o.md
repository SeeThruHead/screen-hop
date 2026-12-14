---
id: sh-4f2o
status: open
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

