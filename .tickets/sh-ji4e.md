---
id: sh-ji4e
status: open
deps: [sh-r2z0]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [linux-viewer]
---
# Linux notification click opens the sender's screen

Wire the notifier's Show action to the viewer: hop view <peer> asks hopd to bring the peer's screen up; record view_shown time from click to first frame.

## Acceptance Criteria

Clicking a wake-up notification from the Mac mini on STHDEV shows the Mac mini's screen; wake_clicked and view_shown events logged. Proof: metrics lines and a screenshot.

