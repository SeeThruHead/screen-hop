---
id: sh-kt1f
status: open
deps: [sh-jdwz]
links: []
created: 2026-12-14T10:15:05Z
type: task
priority: 1
assignee: Shane Keulen
parent: sh-8m9a
tags: [core]
---
# Send hopd traces, logs and timing events to the homelab Grafana stack

o11y from the first real install: export metrics::Event and errors as OTLP (logs plus spans) to Alloy when HOP_OTLP_ENDPOINT is set; keep metrics.jsonl as the local copy. Never send wake-up text, only ids and timings.

## Acceptance Criteria

With the endpoint set, link_up, wake_* and round_trip events appear in Loki/Tempo labelled by machine; unset or down endpoint changes nothing. Proof: Grafana query output showing events from an STHDEV run; a test that the daemon starts and delivers with the endpoint unreachable.

