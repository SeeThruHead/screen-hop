---
id: sh-d91g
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
# Protocol framing and Noise handshake

hop-proto: Message set with Flow per channel, postcard codec, Noise XX 25519/ChaChaPoly/BLAKE2s with prologue, chunked records with a 64 MiB cap, timestamps and markers on frames and input.

## Acceptance Criteria

Both ends learn each other's key; messages over a Noise record cross intact and in order; oversized wake-ups are refused on decode; golden bytes pinned. Proof: cargo test -p hop-proto green in CI.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/proto. Proof: tests/secure.rs green locally and in CI.
