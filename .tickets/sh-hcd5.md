---
id: sh-hcd5
status: open
deps: []
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# M1 lossless changed-tile codec

hop-codec (our own implementation): BGRA frame split into 128x64 tiles; per changed tile choose solid, LZ4 or raw; detect moved regions and send copy-from. Dirty hints from the capture source are optional; a full compare runs once a second. If any structure ends up closely derived from direct-screen-sharing, add its MIT notice to a NOTICE file.

## Acceptance Criteria

Decode(encode(prev, next)) equals next byte for byte (property tests over generated frames and edits); static screen encodes to zero tiles; criterion benchmark of a 5K frame recorded. Proof: cargo test -p hop-codec and benchmark numbers in the ticket.

