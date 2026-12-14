---
id: sh-nlw0
status: closed
deps: []
links: []
created: 2026-12-14T12:29:47Z
type: feature
priority: 1
assignee: Shane Keulen
parent: sh-8m9a
---
# Agents hop the seat: hop to, hop back, hop seat, hop mcp

Any agent on a linked machine moves the screen Shane is sitting at with no confirmation. hopd decides the seat from each machine's last real local input (hop-idle on Linux, ioreg on macOS; input screen-hop injected is excluded), exchanged as Presence over links that agree the new steer channel. hop to/back act on the seat's viewer through the same paths as a wake-up click and the Back action. Policy: steer is a new closed-set channel, default deny, granted between mac-mini and sthdev only.

## Acceptance Criteria

e2e: seat detected from reported input; hop to from a non-seat machine drives the seat's viewer; refused without steer or when the seat may not view the target; hop back reaches the seat; the Mac app hand-off; hop mcp. Both home machines redeployed with steer granted; hop status and hop seat on both.


## Proof (2026-12-14)

- Commit 2f75e95 on main; Gitea CI run 17 (check.yml) for 2f75e95: success.
- `cargo test --locked -p hop --test e2e`: 16 passed, including the_seat_follows_real_input_but_not_input_screen_hop_injected, an_agent_on_any_machine_hops_the_screen_the_user_is_sitting_at, hopping_needs_steer_from_both_policies, the_seat_refuses_to_show_a_machine_its_policy_does_not_let_it_watch, the_mac_app_takes_a_hop_and_reports_what_it_did, hop_mcp_lists_the_three_tools_and_answers_the_seat.
- STHDEV `hop status`: `mac-mini over lan at 192.168.0.219:49380: sends [pixels, input, clipboard, files, wakeup, steer], receives [pixels, input, clipboard, files, wakeup, steer]`. hop-idle runs as hopd's child (`hop-idle --idle-after-ms 1000`).
- Mac mini `hop status`: `sthdev over lan at 192.168.0.149:34684: sends [pixels, input, clipboard, files, wakeup, steer], receives [pixels, input, clipboard, files, wakeup, steer]`.
- `hop seat` on both, from Shane's real use: Mac mini `you are at mac-mini (last real input: mac-mini 1.0 s ago, sthdev 28.0 s ago)`; STHDEV `you are at mac-mini (last real input: sthdev 66.2 s ago, mac-mini 0.8 s ago)`.
- Dry runs on STHDEV: `hop to mac-mini --dry-run` -> `you are at mac-mini already; nothing to do`; `hop back --dry-run` -> `dry run: would ask mac-mini to go back`.
- Mac mini ScreenHop.app built 07:43 from the 2f75e95 checkout; the launchd instance (vip.sthloc.screen-hop.app) holds an open hopd.sock connection (its take_steer wait).
