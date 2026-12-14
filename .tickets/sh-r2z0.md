---
id: sh-r2z0
status: in_progress
deps: [sh-lh3z]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [linux-viewer]
---
# Linux viewer on Hyprland

Rust Wayland viewer: full-screen window on its own workspace, decodes tiles and presents at native resolution (wgpu), captures pointer and keyboard and sends InputEvent with markers, exposes view_shown timing.

## Acceptance Criteria

Viewing the Mac mini from STHDEV shows its screen at full resolution, text readable, input works; frame rate and input-to-photon logged. Proof: screenshot of the viewer showing the Mac mini, and metrics lines from the run.


## Notes

**2026-12-14T11:14:58Z**

Built in bb18f29 (viewer request + timings) and 22fe430 (hop-linux: hop-viewer). Proven headless (crates/linux/tests/headless.rs, CI): real hop-host in headless sway A -> two hopd -> real hop-viewer in headless sway B; grim of B equals A pixel for pixel outside the 40x40 Back button; watcher canvas equals hop-pattern byte for byte; six marked inputs echo. Manual run (~/tmp/investigations/screen-hop-linux/pair.sh, debug build): view_shown open_to_picture 89 ms, view_rate logged. NOT yet done: the acceptance proof itself (screenshot of the viewer showing the Mac mini on STHDEV plus metrics) needs the Mac mini host running and a visible window on Shane's desktop; left in_progress for that run.
