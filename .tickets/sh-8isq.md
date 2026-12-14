---
id: sh-8isq
status: open
deps: [sh-jdwz]
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Network pairing with a short authentication string

hop pair <address> runs an unauthenticated Noise XX with the other machine, shows a 6-digit code from the handshake hash on both screens, and on confirmation on both writes the other's key into policy machines (adding no channels).

## Acceptance Criteria

Two isolated instances pair and then link; a mismatched code aborts and writes nothing; existing comments in policy.yaml survive. Proof: e2e test driving both sides; manual pairing of Mac mini and STHDEV.

