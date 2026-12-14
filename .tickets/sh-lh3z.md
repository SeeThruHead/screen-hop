---
id: sh-lh3z
status: closed
deps: [sh-jdwz, sh-hcd5]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Pixels and input channels through hopd and a local frame socket

Local API for platform pieces on hopd's socket: a capture client streams encoded tile batches, a viewer client subscribes to a peer's frames and sends input, view and back requests, notifier clients report clicks. hopd forwards only on links where the channel is agreed, keeps only the latest frame under backpressure, and builds the input reader only when input is agreed inbound.

## Acceptance Criteria

A fake capture client on machine A and a headless viewer client on B (localhost e2e) see byte-identical frames; with pixels denied no frame or input socket is opened; frame timestamps and markers survive end to end. Proof: e2e test green in CI.


## Notes

**2026-12-14T10:37:46Z**

Done in be71170, CI run 6551 green on d7e6912. e2e (crates/hop/tests/e2e.rs): two hopd on localhost; fake capture pushes padded synthetic frames, fake viewer rebuilds them bit for bit, marked input reaches the capture and comes back as echoes_marker with seq intact; pair without pixels grant refuses the viewer on both sides and never sends a frame. Frame socket protocol v1 documented in docs/design.md.
