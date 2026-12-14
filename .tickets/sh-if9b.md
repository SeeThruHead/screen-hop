---
id: sh-if9b
status: open
deps: [sh-ji4e, sh-yv0u, sh-ixuh, sh-0ujq, sh-l8ky, sh-4f2o, sh-pqb8]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [e2e]
---
# End-to-end journey on the Mac mini and STHDEV pair

One scripted journey on the real pair: wake-up sent, notification shown, click, remote screen shown, back action, both directions; run after every deploy to these machines as a live check that fails loudly.

## Acceptance Criteria

Script exits non-zero on any broken step and prints each step's timing. Proof: two passing runs (each direction) attached to the ticket.

