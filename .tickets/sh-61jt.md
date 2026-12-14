---
id: sh-61jt
status: closed
deps: []
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 1
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Repo, Gitea CI and design doc

Cargo workspace, Gitea repo sth/screen-hop, CI running fmt, clippy -D warnings and tests on the sthdev runner, docs/design.md and AGENTS.md.

## Acceptance Criteria

Push to Gitea runs check.yml green. Proof: Gitea Actions run on main is success; docs/design.md covers architecture, crates, policy example, protocol, transport, wake-up round trip, bug classes.


## Notes

**2026-12-14T10:15:06Z**

Done 14 Dec. Gitea sth/screen-hop, check.yml on runs-on sthdev (fmt, clippy -D warnings, tests, through heavy). Proof: Gitea Actions runs on main succeeded; docs/design.md and AGENTS.md committed.
