---
id: sh-4eeh
status: open
deps: [sh-7ela]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, macos, linux-viewer]
---
# M2 lossy hardware path for slow links

VideoToolbox HEVC encode on macOS hosts, VAAPI decode on Linux and VideoToolbox decode on macOS viewers, chosen automatically when the link is LAN or tailnet or measured throughput is too low for lossless tiles.

## Acceptance Criteria

Viewing over the tailnet stays interactive (frame rate and latency recorded by hop bench); switching link mid-session switches codec without a reconnect. Proof: hop bench JSON over tailnet before and after.

