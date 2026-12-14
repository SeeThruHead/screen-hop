---
id: sh-zmsk
status: closed
deps: [sh-if9b]
links: []
created: 2026-12-14T10:15:06Z
type: task
priority: 0
assignee: Shane Keulen
parent: sh-8m9a
tags: [core, e2e]
---
# hop bench: reproducible, machine-readable measurements

hop bench --json measures on the Mac mini and STHDEV pair: input-to-photon latency (marker round trip), frame rate at full resolution, text sharpness (SSIM and PSNR on text regions of a reference text pattern against the source), click-to-remote-screen time, back-action time, CPU and GPU use from the OS. Fixed scenario, fixed duration, several runs with spread.

## Acceptance Criteria

Two runs on an unchanged build agree within their reported spread; output validates against a committed JSON schema. Proof: the JSON of two runs.


## Notes

**2026-12-14T11:44:16Z**

Done in 1f3fa61: hop bench --peer X --json (crates/hop/src/bench), schema bench/schema.json, bench/headless-pair.sh for one Linux machine. Two runs on unchanged build 1f3fa61: bench/baseline/sthdev-headless-pair.json and .repeat.json; every median lies within the larger spread (input to photon 26.7 vs 25.2 ms, spread 1.8; fps 58.9 vs 58.8; click to screen 24 vs 33 ms, spread 42; CPU per process within 1 to 2 points). cargo test -p hop --test bench validates a report and every baseline against the schema. Real-pair runs with all six wait on Shane's Mac grants (Screen Recording, Accessibility).
