---
id: sh-aqg5
status: in_progress
deps: [sh-zmsk]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 1
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, e2e]
---
# Record the performance baseline

Run hop bench on the Mac mini and STHDEV pair over Thunderbolt and LAN and commit the numbers as the baseline the hill-climb compares against.

## Acceptance Criteria

bench/baseline.json committed with machine, link, build SHA and all six measurements. Proof: the committed file.


## Notes

**2026-12-14T11:44:16Z**

Baseline recorded in 8af2151 under bench/baseline/ (README says what each covers): headless pair on STHDEV (loopback, 1920x1080, pixman): input to photon 26.7 ms, full-screen 58.9 fps, SSIM 1.0 / PSNR lossless, click to screen 24 ms, CPU hopd host side 162%, hopd viewer side 119%, hop-viewer 104%, hop-host 23%, GPU 0 (pixman); back waits. Real link STHDEV->Mac mini over LAN: round trip 0.51 ms, wake enqueue to ack 16 ms, STHDEV hopd 19.9% and hop-host 5.6% CPU while linked; everything needing the Mac's screen waits on Screen Recording/Accessibility; Thunderbolt not connected. Left in progress until the real-link and Thunderbolt runs after Monday's grants.
