---
id: sh-lh3z
status: in_progress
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

