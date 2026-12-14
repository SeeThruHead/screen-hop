---
id: sh-74ip
status: closed
deps: []
links: []
created: 2026-12-14T12:06:49Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
---
# macOS capture source speaks frame socket 2 and captures only on Demand

The Swift capture source (macos/, HopHost and hop-probe) still says frame socket version 1, so hopd never sends it Demand and ScreenCaptureKit captures continuously while the app hosts, even with nobody watching. Speak version 2, run the SCStream only between Demand 1 and Demand 0 (first frame after Demand 1 without waiting for a screen change), stay working against a hopd that welcomes version 1. Swift unit tests for Demand against the Rust golden bytes; synthetic proof on the Mac mini; live capture pending Shane's Screen Recording grant.


## Notes

**2026-12-14T12:13:58Z**

Done in bc5fec4, CI green (Gitea run on bc5fec4: fmt, clippy, cargo test). Swift: 54 tests pass on the Mac mini, including Demand golden bytes (0x91 1 / 0x91 0), version 2 capture Hello and Welcome (pinned on the Rust side too in frames_wire.rs), CaptureDemand over a socket pair (v2: false at Welcome, true/false by Demand; v1 Welcome: true) and the StreamSwitch rules (one start or stop in flight, settles on the newest demand, failure waits for next Demand). Synthetic proof on the Mac mini (macos/Scripts/proof-demand.sh, isolated pair on loopback): capture attached at frame socket 2 sent 0 frames in 3.8 s with no viewer, 290 while a viewer watched 5 s (bit-exact 9/9, 0 mismatched), stopped when it left; hopd metrics capture_demand false/true/false. proof-pipeline.sh still passes (57.5 batches/s, echo p50 16.6 ms); its one mismatch is the attach picture showing the socket bench's earlier frame, which hopd keeps after a capture source detaches (Rust behaviour, not this change). Deployed to the Mac mini with install-home.sh (no --host), installed from bc5fec4; hop status shows the link up both ways over lan. Pending Shane: the live ScreenCaptureKit path needs Screen Recording granted and install-home.sh --host; check 2b on ~/tmp/investigations/screen-hop/monday.html. Raw output: ~/tmp/investigations/sh-v8lc/swift-demand-proof.txt
