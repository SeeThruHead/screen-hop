---
id: sh-z37t
status: open
deps: [sh-7ela, sh-aqg5]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, e2e]
---
# Hill-climb performance with the autoresearch skill

After the Monday milestone: run the autoresearch loop (~/.agents/skills/autoresearch) against hop bench's six measurements, keeping only changes that improve them without regressing the others.

## Acceptance Criteria

Each kept change has before and after numbers from hop bench; a final report compares against bench/baseline.json. Proof: the report and the kept commits.

