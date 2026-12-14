---
id: sh-ehlu
status: open
deps: [sh-4f2o]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 1
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# Work Mac install package ready to run

A signed build of hopd and the app with update checks off, a policy template giving home pixels, input and wakeup only, an install script for a user launchd agent (no admin), and a one-page checklist. Nothing is run on the work Mac by agents.

## Acceptance Criteria

Package builds in CI from source; installing it on the Mac mini as a dry run with the work-Mac policy shows only pixels, input and wakeup agreed. Proof: CI artifact and the dry-run hop status output.

