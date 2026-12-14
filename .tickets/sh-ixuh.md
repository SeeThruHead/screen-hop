---
id: sh-ixuh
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
# Linux host: capture STHDEV's screen and inject input

So the Mac mini can view STHDEV: capture through the xdg-desktop-portal ScreenCast (PipeWire) or wlr-screencopy on Hyprland, feed hop-codec, inject input with virtual pointer and keyboard protocols (or uinput), started only when the channel is agreed.

## Acceptance Criteria

Mac mini viewer shows STHDEV at full resolution and controls it; with input denied no injector exists. Proof: screenshot from the Mac mini viewer and metrics lines.


## Notes

**2026-12-14T11:14:58Z**

Built in 22fe430 (crates/linux/src/host): wlr-screencopy capture (copy_with_damage, immediate copy after a marked input), latest-only frame slot, wlr-virtual-pointer + virtual-keyboard injection created lazily on first input from hopd (so with input not agreed inbound no injector exists: hopd never builds the input inbox). Proof: headless e2e in CI, host frames reach a viewer byte for byte and move/button/key/wheel markers echo. NOT yet done: Mac mini viewer screenshot of STHDEV; that needs the macOS viewer and Shane.
