---
id: sh-l8ky
status: in_progress
deps: [sh-nfm2]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [macos]
---
# macOS input injection

Rebuild CGEvents from InputEvent and post them only when Accessibility is granted and input is agreed inbound; the reader is never started otherwise.

## Acceptance Criteria

STHDEV controls the Mac mini (move, click, scroll, keys with modifiers); with input denied no reader exists. Proof: e2e run log and a test that the reader is absent when denied.


## Notes

**2026-12-14T11:14:30Z**

Built: Injection (pure, unit-tested: drags, double click, scroll sign, flagsChanged modifiers) and Injector (CGEvent). Injector.make returns nil without Accessibility or without input agreed inbound (test noInjectorExistsWithoutAccessibilityOrInboundInput). Pending Shane (Accessibility): desk-check.sh capture shows input_delivered and input_echoed; STHDEV control after sh-4f2o.
