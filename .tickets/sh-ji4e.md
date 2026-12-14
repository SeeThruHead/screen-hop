---
id: sh-ji4e
status: in_progress
deps: [sh-r2z0]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [linux-viewer]
---
# Linux notification click opens the sender's screen

Wire the notifier's Show action to the viewer: hop view <peer> asks hopd to bring the peer's screen up; record view_shown time from click to first frame.

## Acceptance Criteria

Clicking a wake-up notification from the Mac mini on STHDEV shows the Mac mini's screen; wake_clicked and view_shown events logged. Proof: metrics lines and a screenshot.


## Notes

**2026-12-14T11:14:58Z**

Built in e72c3e7: hopd's Linux notifier is zbus (Notify + ActionInvoked/NotificationClosed), click marks wake_clicked and sends a click view request to hop-viewer (starting it if needed); hop view <peer> in bb18f29. Proof: crates/hop/tests/desktop_notifier.rs (private dbus-daemon, fake notification server that clicks view, two real hopd, fake viewer.sock): request arrives with peer mac-mini, reason click; wake_shown and wake_clicked recorded. view_shown from click is reported by the viewer (headless e2e). NOT yet done: a real click from a Mac mini wake-up on STHDEV with a screenshot.
