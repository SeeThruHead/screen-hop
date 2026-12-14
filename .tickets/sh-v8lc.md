---
id: sh-v8lc
status: closed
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


## Notes

**2026-12-14T12:04:15Z**

Done in ef20da6 (bench metric a27020f), CI green, deployed 2026-12-14 to STHDEV (deploy/install-linux.sh --host) and the Mac mini (install-home.sh, no --host). hop status shows the link up both ways (STHDEV: mac-mini over lan 192.168.0.219; mini: sthdev over lan). Installed STHDEV, linked, no viewer, 30 s: hopd 20.9% -> 0.0%, hop-host 5.8% -> 0.0%. Headless pair 1920x1080 scrolling pattern, linked no viewer: host-side hopd 155% -> 0%, hop-host 16% -> 0%. Attach to first picture (hop bench supporting.attach_to_first_picture_ms, 7 runs): before 4.8 ms median (picture already streamed), after 8.2 ms median, first view on a fresh link 38 ms; frame rate watching 60.6 -> 60.8 fps. Protocol 2 (ViewerWatching), frame socket 2 (Demand); protocol 1 peers refuse at Hello. hop-host waits for frames.sock and is PartOf hopd: systemctl restart hopd logs no hop-host failure (NRestarts 0). Swift capture stays on frame socket 1 (not sent Demand; hopd still encodes only while watched). Raw files: ~/tmp/investigations/sh-v8lc/
