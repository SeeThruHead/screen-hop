---
id: sh-iypi
status: open
deps: [sh-61jt]
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 2
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Public GitHub mirror (blocked: needs the homelab agent or the GitHub projector)

Home projects are mirrored to a public GitHub repo with the same history. Dev machines may not touch GitHub (no gh, no PATs), so the mirror must be set up server-side: the GitHub projector, or the homelab agent running homelab/scripts/mirror screen-hop, then setting the repo public once Shane's go-ahead for making repos public is confirmed.

## Acceptance Criteria

github.com/SeeThruHead/screen-hop exists, receives every push to Gitea main, history identical. Proof: the mirror's last sync has no error in Gitea's push_mirrors API and the GitHub head SHA equals Gitea's.


## Notes

**2026-12-14T10:15:06Z**

Blocked 14 Dec: Shane's rule is no GitHub access from dev machines (no gh, no PATs), GitHub is a projection done server-side. The Gitea repo is public; the mirror needs the homelab agent (homelab/scripts/mirror screen-hop) or the GitHub projector, and making it public waits on Shane's go-ahead for public repos.
