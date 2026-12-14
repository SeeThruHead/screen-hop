---
id: sh-v8lc
status: open
deps: []
links: []
created: 2026-12-14T11:44:16Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
---
# Encode pixels for a link only while the peer has a viewer attached

Measured 2026-12-14: with hop-host running on STHDEV and a link to the Mac mini but nobody viewing, STHDEV hopd uses about 20% CPU and hop-host about 5% (bench/baseline/sthdev-to-mac-mini-link.json): hopd encodes and sends every captured frame to every link with pixels agreed outbound. A viewer-attached signal from the peer (new Message variant) would let a link encode nothing until someone watches.

