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


## Notes

**2026-12-14T11:14:30Z**

Built: HopHost ScreenCapture (5K CGVirtualDisplay or --display main, BGRA sRGB, latest-only mailbox, stride sent as is, markers echoed by the first frame captured after injection). Proven without permissions on the Mac mini: synthetic 5K source through two hopds at 59.8 batches/s, bit-exact, input-to-photon p50 12.8 ms. Pending Shane (Screen Recording): macos/Scripts/desk-check.sh capture; then STHDEV viewer over Thunderbolt after sh-4f2o.
