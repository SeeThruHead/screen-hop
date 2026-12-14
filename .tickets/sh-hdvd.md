---
id: sh-hdvd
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
# Reload policy without restarting and close links whose agreement shrank

hopd watches policy.yaml (and SIGHUP); on change it re-parses, refuses a broken file (keeps the old policy and logs why), renegotiates every link, and closes links whose agreed set shrank so a removed channel stops at once.

## Acceptance Criteria

Removing wakeup from a running receiver's policy stops delivery within 2 s; a syntax error leaves the old policy in force. Proof: e2e test that edits a policy file under a running pair.

