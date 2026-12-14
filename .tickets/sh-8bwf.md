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


## Notes

**2026-12-14T11:14:30Z**

Built: Metal viewer, 1:1 for 5K on 5K Retina, letterbox otherwise; ⌃⌥⌘B and titlebar Back caught locally (isBack test), held input released on focus loss. Mac mini run (locked screen): attached, painted, view_shown 157918 µs, back_done path ran. Pending Shane at the unlocked desk: desk-check.sh viewer (foreground and back to a real app); STHDEV as source after the Linux host lands.
