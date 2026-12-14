---
id: sh-r2z0
status: open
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

