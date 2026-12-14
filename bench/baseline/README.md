# Performance baseline

Every file here is the unedited output of `hop bench --json` and validates against `bench/schema.json` (`cargo test -p hop --test bench` checks every file in this folder). Each file names its machine, peer, transport, commit and scenario in its own `notes`.

| File | Where it ran | Transport | What it covers |
|---|---|---|---|
| `sthdev-headless-pair.json` | STHDEV, `bench/headless-pair.sh` (two headless sway at 1920x1080, pixman, `hop-pattern --scroll` on the host side, two isolated hopd) | loopback | Five of the six measurements: input to photon, full-screen frame rate, text sharpness, click to remote screen (a click-reason view request straight to `hop-viewer`), CPU and GPU. Back action waits: it needs a viewer in front of a real desktop. |
| `sthdev-headless-pair.repeat.json` | Same scenario, run straight after on the same build | loopback | The reproducibility check: every median lies within the larger of the two runs' spreads. |
| `sthdev-to-mac-mini-link.json` | STHDEV viewing the Mac mini through the installed user services (`hop bench --no-input --wakes 1`) | LAN | Link round trip, wake-up enqueue to ack, and the CPU of STHDEV's `hopd` and `hop-host` while linked. Everything that needs the Mac's screen waits on Shane's grants. |

## What waits on Shane

| Measurement | Needs |
|---|---|
| Input to photon and frame rate, STHDEV viewing the Mac mini | Screen Recording and Accessibility for ScreenHop on the Mac mini (`macos/Scripts/desk-check.sh capture`), then `hop bench --peer mac-mini` on STHDEV |
| Text sharpness on the real link | The reference pattern on the source screen: `hop-pattern --scroll` on a headless or spare Hyprland output for STHDEV as the source, or a full-screen pattern window on the Mac's virtual display |
| Click to remote screen, real | A wake-up notification clicked at the desk on each machine |
| Back action | Ctrl+Alt+Super+B in `hop view mac-mini` on STHDEV, ⌃⌥⌘B in the Mac viewer |
| Thunderbolt numbers | The Thunderbolt cable connected (no `thunderbolt-net` interface on STHDEV and both `bridge0` members inactive on the Mac mini when this was recorded) |

## Re-running

```sh
cargo build --release -p hop -p hop-linux
heavy bench/headless-pair.sh > bench/baseline/sthdev-headless-pair.json
target/release/hop bench --json --peer mac-mini --runs 3 --seconds 10 --wakes 1 --no-input \
  --process hopd=$(systemctl --user show -p MainPID --value hopd) \
  --process hop-host=$(systemctl --user show -p MainPID --value hop-host) \
  --commit $(git rev-parse HEAD)
```
