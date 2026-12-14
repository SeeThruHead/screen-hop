---
id: sh-74ip
status: open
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

