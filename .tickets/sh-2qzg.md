---
id: sh-2qzg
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
# Wake-up message type and rate limit

hop-wakeup: WakeText (1 to 1000 chars, at most 8 lines, plain text) only from parse, WakeId idempotency key, GCRA rate limit (1 per 10 s, burst 5) computed from history, Admitted as the only outbox input.

## Acceptance Criteria

Property tests: accepted text obeys every limit and is unaltered, short plain text never refused, wire round trip, no window admits more than a burst. Proof: cargo test -p hop-wakeup green in CI.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/wakeup. Proof: tests/wakeup.rs (6 property tests) green locally and in CI.
