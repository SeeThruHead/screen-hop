---
id: sh-yv0u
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
# Back action on Hyprland (Ctrl+Alt+Super+B and a Back button)

Before the viewer comes forward record hyprctl activewindow -j and activeworkspace -j; Ctrl+Alt+Super+B is caught by the viewer and never forwarded; it and an on-screen Back button dispatch focuswindow address:<addr> (or workspace <id> if the window is gone) and emit back_done with its duration.

## Acceptance Criteria

From a terminal on workspace 3, click-to-view then Back returns focus to that terminal; the hotkey never reaches the remote machine (asserted on the remote's input log). Proof: test against a recorded hyprctl fake plus a manual run log on STHDEV.

