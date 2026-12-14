---
id: sh-0ujq
status: in_progress
deps: [sh-8bwf]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# macOS notifications with click-to-view

hopd delegates showing to the app on macOS; the app posts a UserNotifications notification titled by the sender; clicking it brings the sender's screen up in the viewer and reports the click to hopd.

## Acceptance Criteria

Wake-up from STHDEV appears on the Mac mini as screen-hop's own notification; clicking shows STHDEV; wake_clicked and view_shown logged. Proof: metrics lines.


## Notes

**2026-12-14T11:14:30Z**

Built: hopd --notifier app plus take_wakeups/clicked/view_shown/back_done control requests (Rust e2e test the_mac_app_takes_each_wakeup_once_and_reports_the_click_and_the_view), WakeupNotifications in the app. Pending Shane (allow notifications from the menu): desk-check.sh notify.
