---
id: sh-yv0u
status: in_progress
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


## Notes

**2026-12-14T11:14:58Z**

Built in 22fe430 (crates/linux/src/hyprland.rs, viewer/seat.rs). Proof so far: tests/hyprland.rs against recorded hyprctl JSON (activewindow/activeworkspace/clients from Hyprland 0.56): back focuses the remembered terminal by address, falls back to its workspace when the window is gone, keeps the earlier place when the viewer itself is in front, Lua dispatch with classic fallback; tests/input.rs: Ctrl+Alt+Super+B gives Back and B never reaches the remote (down or up), held keys are released on focus loss (property test). back_done goes to hopd metrics with its duration. NOT yet done: the manual run log on STHDEV (terminal on workspace 3 -> view -> Back) needs a visible window on Shane's live session; a headless Hyprland 0.56 cannot start (aquamarine CBackend::create fails without a session).
