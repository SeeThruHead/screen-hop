# screen-hop design

Show one machine's screen on another and hop between them. Three machines: the work Mac (managed, macOS), the Mac mini (macOS, home) and STHDEV (Linux, Hyprland). Viewers run on the Mac mini and STHDEV; the work Mac only hosts.

## Architecture

Every machine runs `hopd`, a Rust daemon that owns everything that crosses between machines: keys, policy, links, wake-ups. Platform pieces sit beside it and never talk to the network themselves.

```
          machine A                                   machine B
 +-----------------------------+            +-----------------------------+
 | capture / viewer / notifier |            | capture / viewer / notifier |
 | (Swift on macOS, Rust on    |            |                             |
 |  Linux)                     |            |                             |
 +--------------+--------------+            +--------------+--------------+
                | local socket (control, frames)           |
 +--------------v--------------+   Noise    +--------------v--------------+
 | hopd: policy, links,        |<==========>| hopd                        |
 | transport, outbox/inbox,    |  TB / USB  |                             |
 | metrics                     |  LAN / ts  |                             |
 +-----------------------------+            +-----------------------------+
```

- macOS: a Swift app does ScreenCaptureKit capture (with a virtual display), CGEvent input injection, the viewer window and UserNotifications. It talks to hopd over a local Unix socket: control as JSON lines, frames as length-prefixed tile batches. A local socket rather than an FFI static library keeps the Swift app and the daemon on separate lifecycles: the permissions (Screen Recording, Accessibility) attach to the signed app bundle, the daemon stays headless and restartable, a crash in either does not take down the other, and the Linux viewer speaks the same local protocol. If measured frame copies across the socket cost too much, frames move to shared memory (IOSurface on macOS, memfd on Linux) with only handles on the socket. The Swift ticket confirms this choice with numbers in its commit message.
- Linux: the viewer (Rust, Wayland), notifications (notify-send with actions now, a native D-Bus client later) and capture for STHDEV as a host (PipeWire screencast portal) are Rust.
- No Effect/Bun piece is planned; nothing here is worth a second runtime.

## Crates

| Crate | What it is | Pure or stateful |
|---|---|---|
| `hop-policy` | Channel set, machine names and keys, the policy file, `Agreed` | Pure |
| `hop-wakeup` | `WakeText` (limits), `WakeId`, rate limit, `Admitted` | Pure |
| `hop-proto` | `Message`, postcard codec, Noise XX handshake, chunked encrypted framing | Pure codec, one stateful session |
| `hop-transport` | Link kinds, candidate ranking, `Backend`, `dial_best`/`dial_faster` | Pure ranking, I/O at the edge |
| `hop-store` | SQLite outbox and inbox | The only persistence |
| `hop` | `hopd` and the `hop` CLI: sessions, peers, outbox/inbox workers, notifier, control socket, metrics | Orchestration |

Later: `hop-codec` (changed-tile codec), `hop-viewer` (Linux viewer), `macos/` (Swift package).

## Policy

One file per machine, `~/.config/screen-hop/policy.yaml`, in the shape of sth-seat's policy: pinned keys under `machines`, rules under `allow`, anything not listed gets nothing.

Channels are a closed set: `pixels`, `input`, `clipboard`, `files`, `wakeup`. Rules are directional: `send` is what flows from this machine to the peer, `receive` is what this machine accepts from it, and `channels` means both. What opens for a pair is, in each direction, the intersection of the sender's `send` and the receiver's `receive`. Widening one machine's file never opens anything the other did not grant.

For pixels, "send" means "my screen is shown there"; for input, "send" means "I control the peer".

Work Mac:

```yaml
machines:
  mac-mini: <mac-mini key>
  sthdev: <sthdev key>
reach:
  mac-mini: ["169.254.20.2:49380", "mac-mini.local:49380"]
  sthdev: ["169.254.30.1:49380", "sthdev.local:49380", "100.x.y.z:49380"]
allow:
  - with: [mac-mini, sthdev]
    send: [pixels, wakeup]
    receive: [input]
```

Mac mini:

```yaml
machines:
  work-mac: <work-mac key>
  sthdev: <sthdev key>
reach:
  sthdev: ["169.254.30.1:49380", "sthdev.local:49380"]
allow:
  - with: [work-mac]
    receive: [pixels, wakeup]
    send: [input]
  - with: [sthdev]
    channels: [pixels, input, clipboard, files, wakeup]
```

STHDEV:

```yaml
machines:
  work-mac: <work-mac key>
  mac-mini: <mac-mini key>
reach:
  mac-mini: ["169.254.20.2:49380", "mac-mini.local:49380"]
allow:
  - with: [work-mac]
    receive: [pixels, wakeup]
    send: [input]
  - with: [mac-mini]
    channels: [pixels, input, clipboard, files, wakeup]
```

The work Mac never receives pixels, clipboard or files from home, and never sends clipboard or files, whatever the home files say.

Pairing: `hop init --name <machine>` makes the machine's Curve25519 key (mode 600 in `identity.json`, never in any repo). `hop pair` prints the `name: key` line to paste into the other machine's `machines:` and a fingerprint to compare on both screens. A network pairing flow with a short authentication string from the handshake hash is a later ticket.

## Protocol

TCP, then Noise `XX_25519_ChaChaPoly_BLAKE2s` with prologue `screen-hop/1`. The responder looks the initiator's static key up in its policy and closes the link if it is not pinned. After the handshake each side sends `Hello { protocol, name, offer: { send, receive }, candidates }`; the name must match the key's entry. Both sides compute the same `Agreed` (mirrored).

Messages (postcard, split into Noise records with a more/last flag, 64 MiB cap):

| Message | Flow | Purpose |
|---|---|---|
| `Hello` | control | identity check and offer |
| `Ping`, `Pong` | control | round trip time and clock offset (monotonic micros) |
| `Wakeup { id, text, created_at }` | wakeup, forward | the wake-up itself |
| `WakeupAck { id, outcome: Delivered or Busy { retry_after } }` | wakeup, reply | ack by idempotency key |
| `PixelFrame { seq, captured_at, encoded_at, echoes_marker, width, height, tiles }` | pixels, forward | changed tiles: solid, raw, LZ4, copy-from |
| `InputEvent { seq, sent_at, marker, kind }` | input, forward | move, button, scroll, key |
| `Bye` | control | clean close |

Wire rule: postcard has no field tags, so an existing variant never changes shape. New data comes as a new variant at the end of `Message`, and `Hello.protocol` names the version. Old messages stay as golden-byte fixtures that must keep decoding.

## Transport selection and failover

Each address a peer can be reached at (from `reach`, later also from a link-local beacon and `Hello.candidates`) becomes a candidate, classified by the local interface whose subnet holds it:

1. Thunderbolt Bridge (`thunderbolt*`, `bridge*`, driver `thunderbolt-net`)
2. USB networking (`usb*`, drivers `cdc_ether`, `cdc_ncm`, `rndis_host`, `ipheth`, `cdc_eem`)
3. LAN
4. Tailnet (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`, `tailscale*`)

then by interface link speed. Per peer, a state machine runs `Dial -> Run -> Wait -> Dial`. `Dial` tries candidates fastest first with a 3 s timeout each. `Run` races the session against a probe every 5 s that only tries strictly faster candidates; when one connects, the new session replaces the old. When a session ends, the next dial falls through to whatever is up. Lossless pixels need Thunderbolt or 10GbE; on slower links the M2 lossy path (VideoToolbox HEVC encode, VAAPI decode) takes over.

## The wake-up round trip

1. Sender: `hop wake [--to machine] "Work Mac is waiting for you to solve a CAPTCHA"`. `WakeText::parse` enforces 1 to 1000 characters, at most 8 lines, plain text. In one SQLite transaction the store computes the rate limit (one per 10 s, burst 5) from the outbox's own rows and inserts one row per recipient with one `WakeId`. Then the CLI pokes hopd.
2. hopd sends `Wakeup` on the recipient's link, if `wakeup` is agreed outbound; otherwise the row waits. Rows retry with backoff (1 s doubling to 30 s) until acked, and become due at once when the peer's link comes up.
3. Receiver: decoding re-runs `WakeText::parse`; the inbox inserts by `(id, sender)` (duplicates are acked, not stored) after its own per-sender rate limit, then acks.
4. The receiver's notifier shows unshown rows: Linux `notify-send` with a "Show <machine>" action; macOS the app's own UserNotifications notification.
5. Clicking it marks the row clicked and brings the sender's screen up in the viewer.
6. Back: before coming forward the viewer records what was in front (macOS `NSWorkspace.frontmostApplication`; Hyprland `hyprctl activewindow -j` and `activeworkspace -j`). Ctrl+Alt+Super+B (macOS ⌃⌥⌘B), caught locally and never forwarded, or the on-screen Back button, returns there (`activate()`; `hyprctl dispatch focuswindow address:<addr>` or `workspace <id>`).

## Measurement

Performance is hill-climbed later with the autoresearch skill, keeping only changes that improve fixed measurements, so the core is measurable from the start:

- Every frame carries `captured_at` and `encoded_at`; every input event carries `sent_at` and an optional `marker`. The host paints the marker into the next frame and echoes it in `echoes_marker`, so the viewer measures input-to-photon latency from its own clock. `Ping`/`Pong` give round trip and clock offset.
- hopd writes typed timing events to `metrics.jsonl` (later also OTLP to the homelab Grafana stack): link up with handshake time, upgrades, round trips, wake sent, acked (enqueue to ack), received, shown (receive to show), clicked (show to click). Viewer and back action add `view_shown` and `back_done` with their durations.
- `hop bench --json` (ticketed) reports input-to-photon latency, frame rate at full resolution, text sharpness (SSIM and PSNR on a reference text pattern against the source), click-to-remote-screen time, back-action time, and CPU and GPU use from the OS, on the Mac mini and STHDEV pair.

## Bug classes removed by construction

Levels as in AGENTS.md: 1 impossible state, 2 types, 3 checked constructor, 4 monoid, 5 law tests.

| Bug class | How it cannot happen | Level |
|---|---|---|
| A channel opens that one side denied | `Agreed` has private fields; only `negotiate` makes it, as the intersection of both grants | 1, 3 |
| A denied channel is filtered instead of absent | Channel handlers are `Option`s built from `Agreed`; a message for a missing handler closes the link | 1 |
| Unknown or misspelled channel in a policy | `Channel` is a closed enum; unknown names fail parsing | 2 |
| Rule order changes what is allowed | Grants combine by union, a commutative monoid; the policy is a fold | 4, 5 |
| Oversized or control-character wake-up crosses | `WakeText` only from `parse`; deserializing and reading the store both go through it | 3, 5 |
| Rate-limit counter drifts from reality | No counter: the limit is computed from outbox rows inside the inserting transaction | 1 |
| Wake-up lost on crash or restart | Written to the outbox before anything else; removed only by ack | 1 |
| Wake-up shown twice | Inbox keyed by `(id, sender)`; redelivery is acked as a duplicate | 1, 5 |
| Unpinned machine connects | Noise XX reveals the key; no policy entry, no link | 1 |
| Key or name spoofing in Hello | `Hello.name` must equal the policy name of the authenticated key | 3 |
| Two machines share a key | Policy parse refuses it | 3 |
| Plain-text link | The only way to get a `Session` is the Noise handshake | 1 |
| Stale link entry after a dropped session | Registration is a drop guard; background tasks live in a `JoinSet` dropped with the session | 1 |

## Ports

hopd listens on 49380 by default; an explicitly set `--listen` that is taken fails with a clear message. Ports are explicit because peers reach each other through `reach` entries.
