---
id: sh-pqb8
status: in_progress
deps: [sh-jdwz]
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Find peers on Thunderbolt Bridge and USB links automatically

Thunderbolt Bridge and USB links use self-assigned link-local addresses that change, so static reach entries are not enough. Add a UDP beacon on link-local interfaces carrying only the machine key fingerprint and port (no name, no model), accept candidates only for keys in the policy, and exchange candidates in Hello so both ends learn each other's addresses.

## Acceptance Criteria

Unplugging and replugging the Thunderbolt cable brings the link back on Thunderbolt within 10 s without editing policy; beacons from unknown keys are ignored. Proof: link_up events with kind thunderbolt-bridge after a replug on Mac mini and STHDEV; unit tests for beacon parsing and key filtering.


## Notes

**2026-12-14T10:42:32Z**

Implemented in 5292340 (beacon codec + discovery + Hello candidates). Unit tests for beacon parsing and key filtering, e2e: two hopd with no reach link up by beacon; strangers ignored. Left open: the acceptance proof (link_up kind thunderbolt-bridge within 10 s after a physical replug on Mac mini and STHDEV) needs the real pair.
