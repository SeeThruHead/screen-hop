---
id: sh-abzi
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
# macOS capture host: ScreenCaptureKit and a virtual display

Capture the display (or a private virtual display at the viewer's resolution) with ScreenCaptureKit, use dirty rects as hints, feed tiles to hopd; paint input markers into the next frame. No update checks, nothing phones out.

## Acceptance Criteria

STHDEV viewer shows the Mac mini at full resolution at 60 fps over Thunderbolt; marker echoes measured. Proof: metrics lines with frame rate and input-to-photon.

