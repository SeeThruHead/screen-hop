---
id: sh-nfm2
status: in_progress
deps: [sh-lh3z]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# macOS app skeleton talking to hopd over the local socket

Swift package and signed app bundle that connects to hopd's local socket, with the socket-versus-FFI decision measured (frame copy cost across the socket for a 5K changed-tile batch) and justified in the commit message.

## Acceptance Criteria

App connects, shows hopd status, survives hopd restarts. Proof: commit message with the measurement, and a log of reconnects.

