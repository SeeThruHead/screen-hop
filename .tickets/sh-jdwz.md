---
id: sh-jdwz
status: closed
deps: [sh-oyc8, sh-2qzg, sh-d91g, sh-cd11, sh-wonv]
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, e2e]
---
# hopd and hop CLI with end-to-end wake-up test

hopd: sessions, policy check, channel handlers built from Agreed, per-peer Dial/Run/Wait machine with upgrade probe, outbox and inbox workers, notifier, control socket, metrics.jsonl. hop: init, pair, wake, status, inbox.

## Acceptance Criteria

Two hopd instances on localhost: allowed pair delivers exactly once across restarts of both; denied pair gets nothing; unpinned machine never gets a link; CLI refuses disallowed recipients and text. Proof: crates/hop/tests/e2e.rs green in CI; breaking the intersection fails it.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/hop. Proof: tests/e2e.rs (4 journeys) green locally and in CI; replacing the intersection in Agreed::negotiate with the local grant made the denied-pair journey fail.
