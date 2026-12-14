---
id: sh-hcd5
status: closed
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


## Notes

**2026-12-14T10:26:24Z**

Done in 2b5a05e. cargo test -p hop-codec green (property tests: decode(encode(prev,next))==next, static -> 0 tiles). 5120x2880 on STHDEV: first frame 1800 tiles 2.44 MB enc 0.83 ms dec 0.92 ms; static 0 tiles enc 0.46 ms; typing 1 tile 1.9 KB enc 0.84 ms dec 0.03 ms; scroll 37px 1292 tiles 2.40 MB enc 1.71 ms dec 0.91 ms; 720p video 132 tiles 3.74 MB enc 1.15 ms dec 0.17 ms.
