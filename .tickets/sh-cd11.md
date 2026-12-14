---
id: sh-cd11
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
# Transport discovery, ranking and failover

hop-transport: classify interfaces (Thunderbolt Bridge, USB-net, LAN, tailnet), rank candidates by kind then link speed, dial fastest first, probe only faster links to upgrade.

## Acceptance Criteria

Dial falls through dead links to the next fastest; upgrade probe never tries slower links; ranking sorted and deduplicated (property test). Proof: cargo test -p hop-transport green in CI.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec in crates/transport. Proof: tests/transport.rs green locally and in CI.
