---
id: sh-oyc8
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
# Policy: parse, default deny, directional intersection

hop-policy: closed Channel enum, ChannelSet, MachineName and MachineKey brands, policy.yaml in sth-seat's shape with directional send/receive, Agreed only from negotiate.

## Acceptance Criteria

Unlisted machine gets nothing; Agreed is the per-direction intersection; property tests for mirroring, subset, one-sided deny and grant monoid laws. Proof: cargo test -p hop-policy green in CI.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/policy. Proof: tests/policy.rs (examples plus 6 property tests) green locally and in CI.
