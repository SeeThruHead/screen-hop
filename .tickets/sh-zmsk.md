---
id: sh-zmsk
status: open
deps: [sh-if9b]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, e2e]
---
# hop bench: reproducible, machine-readable measurements

hop bench --json measures on the Mac mini and STHDEV pair: input-to-photon latency (marker round trip), frame rate at full resolution, text sharpness (SSIM and PSNR on text regions of a reference text pattern against the source), click-to-remote-screen time, back-action time, CPU and GPU use from the OS. Fixed scenario, fixed duration, several runs with spread.

## Acceptance Criteria

Two runs on an unchanged build agree within their reported spread; output validates against a committed JSON schema. Proof: the JSON of two runs.

