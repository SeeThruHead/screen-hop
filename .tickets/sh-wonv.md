---
id: sh-wonv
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
# Durable wake-up outbox and inbox

hop-store: SQLite outbox (row per recipient, one id, retry with backoff until ack) and inbox keyed by (id, sender); rate limit checked in the inserting transaction; shown/clicked times.

## Acceptance Criteria

Queued wake-ups survive reopening; duplicates are recognised after reopening; flood gets Busy; any order of redeliveries stores each once (property test). Proof: cargo test -p hop-store green in CI.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/store. Proof: tests/store.rs green locally and in CI.
