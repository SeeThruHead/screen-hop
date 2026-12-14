---
id: sh-8bwf
status: in_progress
deps: [sh-nfm2]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# macOS viewer with back action (⌃⌥⌘B and a Back button)

Full-screen viewer window in its own Space, Metal tile presentation, input capture, NSWorkspace.frontmostApplication recorded before coming forward and activate() on back; ⌃⌥⌘B is caught locally and never forwarded.

## Acceptance Criteria

Mac mini views STHDEV; Back returns to the app that was in front; hotkey absent from the remote input log. Proof: run log with back_done timings.

