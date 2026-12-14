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
- Linux: the viewer, the host and the notifier are Rust (see "Linux pieces").
- No Effect/Bun piece is planned; nothing here is worth a second runtime.

## Crates

| Crate | What it is | Pure or stateful |
|---|---|---|
| `hop-policy` | Channel set, machine names and keys, the policy file, `Agreed` | Pure |
| `hop-wakeup` | `WakeText` (limits), `WakeId`, rate limit, `Admitted` | Pure |
| `hop-proto` | `Message`, postcard codec, Noise XX handshake, chunked encrypted framing | Pure codec, one stateful session |
| `hop-transport` | Link kinds, candidate ranking, `Backend`, `dial_best`/`dial_faster` | Pure ranking, I/O at the edge |
| `hop-store` | SQLite outbox and inbox | The only persistence |
| `hop-codec` | `Frame`, the changed-tile encoder, `Picture` (decoded tiles), the wire `Tile` | Pure |
| `hop` | `hopd` and the `hop` CLI: sessions, peers, outbox/inbox workers, notifier, control socket, frame socket (with its blocking client and the tile `Canvas` every viewer paints), pixels and input channels, the seat (`presence`, pure; `seat`, `input_watch`) and steering (`steer`, `hop to`, `hop back`, `hop mcp`), metrics, `hop bench` and its reference picture | Orchestration |

| `hop-linux` | `hop-viewer` (Wayland viewer and its launcher), `hop-host` (screencopy capture and virtual input), `hop-idle` (`ext_idle_notifier_v1` input idle, for the seat), `hop-pattern` (shows the bench's reference picture, still or `--scroll`ing one cell row a frame); builds to stubs off Linux | Pure layout, keys, seat; Wayland at the edge |

The macOS side is `macos/`, a Swift package (see "macOS app").

## Changed-tile codec (M1, lossless)

A frame is BGRA, 4 bytes a pixel, rows packed. It is cut into 128x64 tiles, row-major; tiles on the right and bottom edges are cropped to the frame. `encode(previous, next)` compares every tile with the previous frame and sends only changed ones, each as the cheapest of: `Solid` (one colour), `CopyFrom` (a tile-aligned tile of the previous frame with the same bytes, found through an xxh3 index and checked byte for byte), `Lz4` (raw LZ4 block, no size header; the tile's size is known from its rectangle) when smaller, or `Raw`. A static screen encodes to zero tiles; a resize or the first frame on a link sends every tile. The decoder keeps a `Picture`, one shared buffer per tile, so a copy is a reference-count bump and a viewer can be handed only the tiles whose buffer changed. Numbers at 5120x2880 are in the codec commit and `cargo bench -p hop-codec`.

Each link encodes against the last frame it actually sent, so a frame dropped for one slow link never corrupts another. The capture source never encodes; hopd does.

Pixels are demand-driven. A link encodes nothing until the peer says a viewer is attached there (`ViewerWatching { watching: true }`, sent by the side that receives pixels whenever its count of attached viewers for that peer changes), and stops when it says `false` or the link drops. The links being watched live in one set in hopd's context; the frame socket asks the capture source for frames (`Demand`) only while that set is not empty. On attach the link encodes the newest capture hopd already holds straight away (a delta against what it last sent, or a full frame on a link that never sent one), and the capture source's fresh frame follows. Measured on the headless pair at 1920x1080 with a scrolling screen: hopd on the host side went from about 155% CPU linked with no viewer to 0%, and attach to first picture was 4.8 ms median before (a picture already streamed) and 8.2 ms median after, 38 ms for the first view on a fresh link.

## Frame socket (version 2)

Capture sources and viewers talk to hopd over one Unix stream socket, `$STATE/frames.sock` (default `~/.local/state/screen-hop/frames.sock`), next to the JSON control socket `hopd.sock`. They never touch the network or the codec: a capture source writes whole BGRA frames and injects the input it is handed, and a viewer receives raw BGRA tile rectangles to blit and writes input.

Every message is a 4-byte little-endian length of the body, then the body. The body's first byte is its type. All integers are little-endian; `u8` booleans are 0 or 1. Markers are `u64` chosen by the viewer; 0 means none. Bodies over 256 MiB are refused.

The client's first message is `Hello`; hopd answers `Welcome` (echoing the client's version) or `Refused` and closes after `Refused`. hopd waits 5 s for `Hello` and speaks versions 1 and 2. They differ only in `Demand`: a version 2 capture source is sent `Demand` and captures only while it is wanted; a version 1 capture source is never sent it and is read as before. Clients wait for the socket rather than fail when it is not up yet (`attach_when_up`: retries every 50 ms doubling to 1 s, for up to 60 s in `hop-host`).

| Type | Name | Direction | Body after the type byte |
|---|---|---|---|
| `0x01` | Hello | client to hopd | `u16 version` (2; 1 is still accepted), `u8 role` (1 capture, 2 viewer), `u8 name_len`, `name` (UTF-8; the peer machine to watch, empty for capture) |
| `0x81` | Welcome | hopd to client | `u16 version`, `u16 tile_width`, `u16 tile_height` |
| `0x8F` | Refused | hopd to client | UTF-8 reason to the end of the body |
| `0x10` | Frame | capture to hopd | `u64 seq`, `u64 age_micros`, `u64 echoes_marker`, `u32 width`, `u32 height`, `u32 stride`, then pixels: `height` rows of `stride` bytes, each starting with `width * 4` BGRA bytes |
| `0x30` | Input | viewer to hopd, and hopd to capture | `u64 marker`, `u8 kind`, then by kind: 1 move `i32 x, i32 y`; 2 button `u8 button, u8 down`; 3 scroll `i32 dx, i32 dy`; 4 key `u32 code, u8 down, u32 modifiers` |
| `0x91` | Demand | hopd to capture (version 2) | `u8 wanted`: 1 while some link's peer has a viewer attached, 0 when none has; sent right after `Welcome` and on every change |
| `0x90` | Link | hopd to viewer | `u8 up`, `u8 pixels` (the link carries this peer's screen here), `u8 input` (the link carries input from here) |
| `0xA0` | Tiles | hopd to viewer | `u64 seq`, `u64 echoes_marker`, `u64 received_age_micros`, `u32 width`, `u32 height`, `u8 full`, `u32 count`, then `count` times: `u32 x, u32 y, u32 w, u32 h` and `w * h * 4` BGRA bytes, rows packed |

Capture source:

- Refused when this machine's policy sends pixels to no machine. One capture source is attached at a time; a newer one takes input over.
- `seq` is the capture's own frame counter and reaches the viewer unchanged. `age_micros` is how long before writing the message the frame was captured (its own clock); hopd turns it into `captured_at` on its clock, so the two never need a shared clock.
- `echoes_marker` is the newest input marker already painted into this frame, repeated on later frames until a newer one arrives; 0 until the first.
- A version 2 source starts with no frames wanted and captures only between `Demand` 1 and `Demand` 0; its first capture after `Demand` 1 should not wait for a screen change. Version 1 sources write frames as fast as they are captured. hopd keeps only the newest frame for each link; a link busy sending skips to the newest frame when it is free. Nothing queues without bound.
- Inject every `Input` hopd sends, in order. hopd never drops input: a slow capture source holds up the link instead.

Viewer:

- Refused when this machine's policy does not receive pixels from the named machine. Otherwise it stays attached across link drops; `Link` says what the current link carries, sent at attach and on every change.
- The first `Tiles` after attaching, after a resize, or after hopd starts covers the whole screen and has `full` set; later ones carry only changed tiles. Apply them in order onto a `width` x `height` BGRA canvas.
- A slow viewer is never queued for: hopd keeps the newest decoded picture and, once the viewer has read the last batch, sends every tile that changed since the picture that viewer last got.
- Input-to-photon latency: send `Input` with a fresh marker, note the time on your own clock, and stop the clock at the first `Tiles` whose `echoes_marker` is that marker. hopd records the same as `input_echoed` in its metrics.
- Input with no link carrying input is discarded and recorded as `input_discarded`; `Link.input` tells the viewer beforehand.

Input values, the same on every platform, so a viewer never needs to know what the host runs:

- Move: `x`, `y` are absolute pixels in the host's frame, the `width` x `height` of the `Tiles` the viewer paints, origin top left. The host maps them onto its display and clamps them inside it.
- Button: 1 left, 2 right, 3 middle, 4 back, 5 forward.
- Scroll: `dx`, `dy` in frame pixels; positive `dy` moves the view toward the end of the document (wheel turned toward the user without natural scrolling), positive `dx` toward the right. A notched wheel click is 40 pixels.
- Key: `code` is the USB HID usage on the keyboard page (0x07), for example 0x04 for A, 0x28 Return, 0xE0 to 0xE7 the modifier keys themselves. `modifiers` is a bit set of what is held after this event: 1 shift, 2 control, 4 alt or option, 8 super or command, 16 caps lock. Each platform translates HID to its own codes (macOS virtual key codes, Linux evdev) at its edge.
- The viewer's own shortcuts (back, ⌃⌥⌘B or Ctrl+Alt+Super+B) are caught locally and never sent; a key held when the viewer loses focus is sent up so nothing stays stuck on the host.

Channels behind the socket: a link builds its pixel sender only when `Agreed` allows pixels out, its pixel inbox only when pixels in, its input sender only when input out, and its input inbox only when input in. A message for a missing one closes the link as a protocol violation.

## Linux pieces

All three are plain Wayland clients on `wayland-client`'s pure Rust backend (no C libraries at build time) and talk to hopd only through `frames.sock`, `hopd.sock` and `viewer.sock`.

Viewer (`hop-viewer`):

- `hop-viewer serve` is the launcher: it owns `$STATE/viewer.sock` (JSON lines, `{"peer","requested_at_micros","reason":"click"|"command"}` answered by `{"accepted":bool}`, and `{"back":{"requested_at_micros"}}` answered by `{"back":"went_back"|"nothing_to_go_back_to"}` once the back action ran; it went back only if a viewer window had focus and there was a place to return to) and keeps one view per peer attached to `frames.sock` as a viewer, so coming back to a screen already shown is a workspace switch, not a reconnect. `--warm <peer>` attaches before anything is shown. `hop-viewer show <peer>` asks a running launcher, or becomes one.
- Drawing is `wl_shm` with damage, no GPU. The tiles arrive decoded, and at 1:1 there is nothing to scale, so a GPU path would only add an upload and a swapchain frame. Two buffers per window; each repaint writes only what changed since that buffer was last written (a damage log by generation) and hands the compositor exact `damage_buffer` rectangles, paced by frame callbacks. A slow present never queues pictures: tiles keep landing on one canvas and the next frame callback paints whatever is newest.
- HiDPI: `wp_fractional_scale_v1` plus `wp_viewporter` (or the integer `preferred_buffer_scale`), and the buffer is always the window's size in physical pixels, so a picture the size of the view lands pixel for pixel. A smaller picture is centred on black; a larger one is shown 1:1 and pans with the pointer (offset = overflow × pointer position / view size), never scaled.
- Input: `zwp_keyboard_shortcuts_inhibit` while the window has focus, so Super shortcuts reach the remote; keys go out as HID usages from the evdev codes `wl_keyboard` already reports (no xkb in the viewer). Presses and every 30th pointer move carry a fresh marker. The seat is a pure state machine (`Seat::step(event) -> (Seat, actions)`): it catches Ctrl+Alt+Super+B and its release, sends a release for every held key when focus leaves, and turns a click on the Back button subsurface into Back.
- Hyprland: the window has app id `screen-hop` and title `screen-hop <peer>`, and comes forward on the workspace `name:screen-hop`.

Host (`hop-host`):

- Capture is `zwlr_screencopy_manager_v1` into a `wl_shm` buffer. The ScreenCast portal was the other choice; it needs a consent dialog per session (or restore tokens), PipeWire's C library and its bindgen, and one more process between the compositor and hopd. Screencopy is a direct, pure-Rust request that Hyprland and every wlroots compositor serve (xdg-desktop-portal-hyprland itself is built on it), it runs inside a headless test compositor, and `copy_with_damage` makes the compositor wait for a change, so a still screen costs nothing.
- Frames go out latest-only: a writer thread takes the newest captured frame from a one-slot box, so capture never waits on the socket.
- It speaks frame socket version 2 and asks the compositor for nothing while hopd's `Demand` is 0; the first capture after `Demand` 1 is a plain `copy`, so it does not wait for damage.
- Input is injected with `zwlr_virtual_pointer_v1` (absolute motion with the frame as extent, on the captured output) and `zwp_virtual_keyboard_v1`, keyed with the seat's own keymap (or `xkbcli compile-keymap` when the seat has no keyboard yet). uinput would need root or a udev rule and would type into whatever session owns the console, including a test's; the virtual protocols stay inside the compositor that is being shown. Neither device exists until hopd hands the host its first input, and hopd only does that when a link agreed input inbound.
- Markers: after injecting a marked input the host does a Wayland round trip (the compositor has applied it), then takes the next frame with a plain `copy` rather than waiting for damage, so the echo comes back even when the input changed nothing on screen.
- `--output <name>` picks the output; `--cursor` paints the cursor into frames (off by default, since viewers draw their own).

Units for all three are in `deploy/systemd/` (user units bound to `graphical-session.target`, running the stable brew paths `/home/linuxbrew/.linuxbrew/bin/*`). screen-hop ships through the `seethruhead/tap/screen-hop` formula, which builds from the tagged Gitea source and installs `hop`, `hopd`, `hop-viewer`, `hop-host` and `hop-idle` plus the units under `share/systemd/user`. hopd finds `hop-idle` and `hop-viewer` beside its own resolved executable, so all of them always come from the same keg. `deploy/install-linux.sh [--host]` runs `brew install`, copies the units into `~/.config/systemd/user`, runs `hop init --name sthdev` if there is no identity, and enables hopd and the viewer launcher; `--host` also enables `hop-host`, for a machine whose policy shows its screen somewhere. `--dev` instead builds this checkout into `~/.local/bin` and writes units pointing there, for testing a change before it is released. Policy is never written by the script. `hop-host` is part of `hopd.service`, so restarting hopd restarts it; it waits for `frames.sock` instead of failing while hopd binds it, and when hopd closes the socket it exits cleanly and `Restart=always` brings it back, so a hopd restart logs no failure.

## Policy

One file per machine, `~/.config/screen-hop/policy.yaml`, in the shape of sth-seat's policy: pinned keys under `machines`, rules under `allow`, anything not listed gets nothing.

Channels are a closed set: `pixels`, `input`, `clipboard`, `files`, `wakeup`, `steer`. Rules are directional: `send` is what flows from this machine to the peer, `receive` is what this machine accepts from it, and `channels` means both. What opens for a pair is, in each direction, the intersection of the sender's `send` and the receiver's `receive`. Widening one machine's file never opens anything the other did not grant.

For pixels, "send" means "my screen is shown there"; for input, "send" means "I control the peer"; for steer, "send" means "I may hop the peer's viewer" (see "Hopping the seat"). A work Mac never steers a home machine: neither home file grants it `steer`.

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
    channels: [pixels, input, clipboard, files, wakeup, steer]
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
    channels: [pixels, input, clipboard, files, wakeup, steer]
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
| `ViewerWatching { watching }` | pixels, reply | the receiving side has a viewer of this peer attached, or no longer has one; the sender encodes only while it is true |
| `Presence { last_input_age_micros }` | steer, reply | how long ago this machine last saw real local input (none yet: `None`); sent to every machine that may steer it, at link up and whenever it changes |
| `Steer { id, action: To { machine } or Back }` | steer, forward | hop the receiver's viewer: show `machine`, or go back |
| `SteerDone { id, outcome }` | steer, reply | `Shown`, `WentBack`, `NothingToGoBackTo`, `Refused { reason }` or `Failed { reason }` |

Wire rule: postcard has no field tags, so an existing variant never changes shape. New data comes as a new variant at the end of `Message`, and `Hello.protocol` names the version. Old messages stay as golden-byte fixtures that must keep decoding. Protocol 2 added `ViewerWatching`; a protocol 1 peer could not decode it, so the two refuse each other at `Hello` with a clear reason instead of dropping the link on the first unknown message. `Presence`, `Steer` and `SteerDone` came without a protocol bump: they flow only on a link that agreed `steer`, and an older peer can never agree it, because it cannot name the channel. The one way to break a link is to grant `steer` in a policy while the peer still runs a build without it: its `Hello` offer then carries a channel the old build cannot decode and the link fails at `Hello`. Upgrade both machines before granting `steer`.

## Transport selection and failover

Each address a peer can be reached at (from `reach`, from its link-local beacon, and from the `Hello.candidates` it sent on any earlier link) becomes a candidate, classified by the local interface whose subnet holds it:

1. Thunderbolt Bridge (`thunderbolt*`, `bridge*`, driver `thunderbolt-net`)
2. USB networking (`usb*`, drivers `cdc_ether`, `cdc_ncm`, `rndis_host`, `ipheth`, `cdc_eem`)
3. LAN
4. Tailnet (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`, `tailscale*`)

then by interface link speed. Per peer, a state machine runs `Dial -> Run -> Wait -> Dial`. `Dial` tries candidates fastest first with a 3 s timeout each. `Run` races the session against a probe every 5 s that only tries strictly faster candidates; when one connects, the new session replaces the old. When a session ends, the next dial falls through to whatever is up. Lossless pixels need Thunderbolt or 10GbE; on slower links the M2 lossy path (VideoToolbox HEVC encode, VAAPI decode) takes over.

Discovery: Thunderbolt Bridge and USB links get self-assigned addresses that change on every replug, so `reach` cannot name them. Every 2 s hopd broadcasts a UDP beacon (port 49381, `--beacon-port`) from each Thunderbolt, USB-network or link-local IPv4 interface to that subnet's broadcast address. A beacon is 23 bytes: `HOPB`, version `1`, a 16-byte key fingerprint (xxh3-128 of a fixed domain string and the machine key, not the key itself), and the TCP port, big-endian. No name, no model. A receiver turns a beacon from a key in its policy into a candidate (the sender's address and the announced port, kept 30 s) and ignores everything else; its own beacons are ignored too. The beacon only says where to dial: the Noise handshake still authenticates the key. `Hello.candidates` carries the addresses a machine listens on (every non-loopback address when it listens on `0.0.0.0`), kept 10 minutes, so a link that starts on the LAN learns the cable addresses and the 5 s probe upgrades to them. A machine with `reach` entries for a peer dials it as before; for a peer known only through discovery, only the machine with the lower key dials, so the two never race into two links. On Linux a `thunderbolt-net` interface needs a link-local IPv4 address (NetworkManager `ipv4.method link-local`) for the beacon to go out.

## The wake-up round trip

1. Sender: `hop wake [--to machine] "Work Mac is waiting for you to solve a CAPTCHA"`. `WakeText::parse` enforces 1 to 1000 characters, at most 8 lines, plain text. In one SQLite transaction the store computes the rate limit (one per 10 s, burst 5) from the outbox's own rows and inserts one row per recipient with one `WakeId`. Then the CLI pokes hopd.
2. hopd sends `Wakeup` on the recipient's link, if `wakeup` is agreed outbound; otherwise the row waits. Rows retry with backoff (1 s doubling to 30 s) until acked, and become due at once when the peer's link comes up.
3. Receiver: decoding re-runs `WakeText::parse`; the inbox inserts by `(id, sender)` (duplicates are acked, not stored) after its own per-sender rate limit, then acks.
4. The receiver's notifier shows unshown rows: on Linux hopd itself calls `org.freedesktop.Notifications.Notify` over the session bus (zbus) with a "Show <machine>" action and waits for `ActionInvoked` or `NotificationClosed` for that id; macOS the app's own UserNotifications notification.
5. Clicking it marks the row clicked (`wake_clicked`) and brings the sender's screen up in the viewer: on Linux hopd sends a view request (reason `click`) to `hop-viewer` on `viewer.sock`, starting `hop-viewer show` if nothing listens. `hop view <machine>` sends the same request by hand.
6. Back: before coming forward the viewer records what was in front (macOS `NSWorkspace.frontmostApplication`; Hyprland `j/activewindow` and `j/activeworkspace` over its IPC socket, kept from before when the viewer itself is in front). Ctrl+Alt+Super+B (macOS ⌃⌥⌘B), caught locally and never forwarded, or the on-screen Back button, returns there (`activate()`; on Hyprland focus that window by address if `j/clients` still lists it, otherwise its workspace by id). Hyprland 0.56 with a Lua config takes `dispatch hl.dsp.focus({ window = "address:…" })`; when that answers `error`, the classic `focuswindow address:…` / `workspace <id>` is sent instead.

## Hopping the seat

An agent on any linked machine can move the screen Shane is sitting at, with no confirmation: "hop me to the work Mac", "hop me back".

```
hop to <machine> [--json] [--dry-run]
hop back [--json] [--dry-run]
hop seat [--json]
hop mcp
```

Each prints one plain line (or one JSON object with `outcome`, `seat`, `machine`, `message`, `micros`). Exit codes: 0 done or a no-op that says so (`shown`, `went_back`, `already_there`, `nothing_to_go_back_to`, `would_hop` for a dry run), 1 failed (hopd down, no viewer, no answer), 2 refused by policy or no link, 3 seat unknown. `hop to` the seat itself and `hop back` with no viewer in front are no-ops.

The seat is the machine with the most recent real local input. Each hopd keeps a `LocalPresence`, a fold over observed input times and the times hopd handed input to its capture source: an input observed from 2.5 s after to 0.5 s before an injection is screen-hop's own and is ignored, so the machine being driven never looks like the seat. Observations come from the platform: on Linux hopd runs `hop-idle --idle-after-ms 1000` (or `swayidle` when `hop-idle` is missing), which uses `ext_idle_notifier_v1` input idle (version 2, so idle inhibitors such as a playing video do not hide input) and prints `idle`/`active`; while active hopd counts input every second, and on `idle` the last input was one second earlier. On macOS hopd reads `HIDIdleTime` from `ioreg -c IOHIDSystem` every second. `--input-watch off` turns both off; `{"request":"local_input","idle_micros"}` on `hopd.sock` adds an observation by hand (tests use it). A machine sends its last real input time as `Presence` only to machines that may steer it, so a machine without `steer` never learns when Shane last typed at home. The seat is computed from those facts when asked, never stored.

Policy decides twice. The machine running the command needs a link to the seat with `steer` agreed outbound; then the seat checks its own link to the target: it hops to X only if its `Agreed` with X receives pixels and sends input (`Agreed::lets_this_side_view_and_drive`). A seat with no link to X refuses. Handlers follow the channel rule: `SteerSender` exists only with `steer` outbound, `SteerInbox` only with `steer` inbound, and a `Steer` on a link without them closes it.

On the seat, `to` takes the same path as clicking a wake-up: on Linux a view request (reason `command`) to `hop-viewer` on `viewer.sock`, which records the back target before coming forward; `back` is the launcher's back request, the same Hyprland back as Ctrl+Alt+Super+B. On macOS hopd runs with `--viewer app` (the default with `--notifier app`): the app keeps a `{"request":"take_steer"}` waiting on `hopd.sock` (answered within 25 s with `{"answer":"steer","steer":{"id","action":"to"|"back","machine"}}` or `"steer":null`), does it (`to` opens the viewer as a click would, recording the frontmost app; `back` runs the hide-then-activate `BackPlan`) and answers `{"request":"steered","id","outcome":"shown"|"went_back"|"nothing_to_go_back_to"|"failed","detail"}`. A hop that finds no app waiting fails at once, and one queued for more than 5 s is dropped rather than run late.

Metrics: `hop_asked` on the machine that ran the command (action, target, seat, outcome, dry run, command received to outcome in µs), `steer_done` on the seat (who asked, outcome, received to viewer handed over or back done), and the viewer's own `view_shown` measured from the moment the seat received the command. `input_watch` records which watcher runs.

`hop mcp` is a stdio MCP server (newline-delimited JSON-RPC, no SDK) with tools `hop_to {machine}`, `hop_back` and `hop_seat`, each answering the same line as the CLI plus the JSON report as `structuredContent`; register it as a stdio server running `hop mcp`.

## Measurement

Performance is hill-climbed later with the autoresearch skill, keeping only changes that improve fixed measurements, so the core is measurable from the start:

- Every frame carries `captured_at` and `encoded_at`; every input event carries `sent_at` and an optional `marker`. The host paints the marker into the next frame and echoes it in `echoes_marker`, so the viewer measures input-to-photon latency from its own clock. `Ping`/`Pong` give round trip and clock offset.
- Frames and input add `frame_sent` (capture to encode, encode time, tiles, bytes), `frame_received` (decode time), `frame_delivered` (receive to viewer), sampled every 30th `seq` so a long session does not fill the disk; `input_sent`, `input_delivered` for marked input; `input_echoed` (input to the frame that echoes its marker, viewer side, one clock); `input_discarded` always.
- hopd writes typed timing events to `metrics.jsonl` (later also OTLP to the homelab Grafana stack): link up with handshake time, upgrades, round trips, wake sent, acked (enqueue to ack), received, shown (receive to show), clicked (show to click). Viewer and back action add `view_shown` and `back_done` with their durations, `view_rate` (frames presented and tile batches applied over about 5 s) and `input_painted` (a marked input to the first presented frame that echoes it, viewer clock); viewers report all four to hopd over the control socket (`view_shown`, `back_done`, `view_rate`, `input_painted` requests) so they land in the same `metrics.jsonl`.
- `hop bench --peer <machine> --json` attaches to the local `frames.sock` as one more viewer of that peer, for `--runs` runs of `--seconds` each, and reports the six measurements in the shape of `bench/schema.json`:
  - input to photon: a marked absolute move every `--marker-every-ms` (default 250) once the first picture is in, timed on the bench's own clock to the first `Tiles` echoing it (`--no-input` sends none, for a host whose screen is someone's live desktop);
  - full-screen frame rate: tile batches covering at least 90% of the frame, per second after the first picture;
  - text sharpness: SSIM (8x8 windows on luma) and PSNR on the final picture against the reference text pattern (`hop::bench::reference`, the picture `hop-pattern` shows), at whichever of its 8 scroll steps matches; a lossless link reports PSNR as `lossless`, a screen without the pattern reports it as waiting;
  - click to remote screen: `view_shown` from the viewer, after a click-reason view request when `--open-view` is passed, otherwise only from real clicks during the run;
  - back action: `back_done` events that returned to a window;
  - CPU per `--process label=pid` (`/proc` on Linux, `ps` on macOS) and GPU busy (`gpu_busy_percent` on Linux, `ioreg` Device Utilization on macOS).
  Each value is the median of its run's samples; the report gives the median of those run medians, their range (`spread`) and the per-run values, so two runs on one build agree when each median falls within the other's spread. Anything with no samples is `waiting` with the reason. `supporting` adds hopd's own `input_echoed`, the viewer's presented frame rate, batches per second, link round trip and wake-up enqueue to ack (`--wakes N` queues N wake-ups per run). `bench/headless-pair.sh` runs it on one Linux machine against two headless sway compositors and two isolated hopd; `bench/baseline/` holds the recorded baseline.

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
| Frames pile up behind a slow link or viewer | Captures and decoded pictures sit in latest-only `watch` slots; a link encodes against what it last sent, a viewer gets tiles changed since what it last got | 1 |
| Input dropped under load | Input sends are awaited end to end (socket, link queue, capture queue); only a missing link or capture source discards, and says so in metrics | 1 |
| A work Mac (or any machine not granted it) drives a home viewer | `steer` is a channel like any other: default deny, `SteerInbox` exists only when both files grant it, a `Steer` without it closes the link | 1, 2 |
| screen-hop's own injected input makes the driven machine look like the seat | `LocalPresence` folds observations and injections; an observation explained by an injection never moves the last real input, in any order | 1, 5 |
| A stale seat after a link drops | Peer presence is keyed by link id and removed when that link unregisters; the seat is recomputed on every ask | 1 |
| Corrupt or partial picture shown | `Picture::decode` refuses unknown, duplicate, wrong-length or source-less tiles and a first frame with gaps; the link closes | 3, 5 |

## Ports

hopd listens on TCP 49380 and UDP 49381 (beacons; a taken beacon port only turns discovery off, recorded as `discovery_off`) by default; an explicitly set `--listen` that is taken fails with a clear message. Ports are explicit because peers reach each other through `reach` entries.

## macOS app

`macos/` is a SwiftPM package (`swift build`, `swift test`, no Xcode project); `macos/Scripts/bundle.sh` makes `ScreenHop.app`.

| Target | What it is |
|---|---|
| `HopWire` | Pure: frame socket messages byte for byte (golden bytes shared with `crates/hop/tests/frames_wire.rs`), input values and HID to macOS key codes, control socket JSON, `Canvas`, `EchoClock` |
| `HopLink` | POSIX Unix socket, the Hello handshake (5 s), `Attachment` that reconnects with backoff (0.25 s doubling to 5 s), control client (5 s) |
| `HopHost` | ScreenCaptureKit capture, `CGVirtualDisplay`, latest-only `Mailbox` to `frames.sock`, `MarkerLedger`, `Injection` (pure) and `Injector` (CGEvent) |
| `HopViewer` | Metal tile presentation, `InputMapping`, `ViewerSession` with the back action |
| `ScreenHop` | The menu bar app: `AppState` reduced from actions, the menu a pure function of it, UserNotifications |
| `hop-probe`, `hop-socket-bench` | Headless proof tools: synthetic 5K capture source, bit-exact verifying viewer, socket timing |

Capture. By default a private 5120x2880 virtual display in a HiDPI 2560x1440 mode (`CGVirtualDisplay`, private API, as the reference app does), so the shared desktop is a 5K screen of its own; `--display main` captures the main display instead. The app speaks frame socket version 2: hosting makes the display and the stream settings but runs no `SCStream` until `Demand` 1, stops it on `Demand` 0 or when hopd goes away, and starts a fresh one on the next `Demand` 1, whose first frame ScreenCaptureKit delivers at once rather than on the next screen change. `StreamSwitch` (pure) keeps one start or stop in flight and settles on the newest demand when it finishes; a failed start waits for the next `Demand` 1 instead of retrying in a loop. A hopd that welcomes version 1 never sends `Demand`, so the app then captures from attach as before. ScreenCaptureKit delivers BGRA sRGB frames at up to 120 Hz; each complete one goes into a latest-only mailbox and the sender writes the locked `CVPixelBuffer` to the socket with its own stride, with no copy in Swift. `age_micros` comes from the frame's display time. A marker is echoed by the first frame whose display time is after the marker's injection. The cursor is drawn into the capture only when input is not agreed inbound; otherwise the viewer's own cursor stands in for it.

Input. `Injector.make` returns an injector only when Accessibility is granted and a link agrees input inbound; otherwise none exists and input from hopd is never posted. Drags follow held buttons, a second click within 500 ms and 4 points is a double click, scroll is a pixel wheel event with the sign the input values define, and modifier keys post `flagsChanged`. Held keys and buttons are released when the capture source detaches.

Viewer. A full-screen window in its own Space. Each changed tile is copied from the received batch into a shared `MTLTexture`, which is blitted to a `CAMetalLayer` drawable of the frame's size: a 5K frame on a 5K Retina screen is 1:1 pixels, other sizes are letterboxed. Before coming forward it records `NSWorkspace.frontmostApplication`; ⌃⌥⌘B or the titlebar Back button yields activation to that app and activates it, and the time until macOS reports it active is `back_done`. Focus loss releases held keys and buttons on the host.

Wake-ups. hopd runs with `--notifier app` on macOS and leaves received rows unshown. The app, once UserNotifications is allowed, asks for them every second and posts "<sender> needs you"; a click reports it and opens that sender's screen. Requests on `hopd.sock` for this, one JSON line each way:

| Request | Answer | Effect |
|---|---|---|
| `{"request":"take_wakeups"}` | `{"answer":"wakeups","wakeups":[{"from","id","text"}]}` | hands over unshown rows once, marks them shown, records `wake_shown` |
| `{"request":"clicked","from","id"}` | `{"answer":"recorded","known":bool}` | marks the row clicked, records `wake_clicked` |
| `{"request":"view_shown","peer","open_to_picture_micros"}` | `{"answer":"recorded","known":true}` | records `view_shown` |
| `{"request":"back_done","back_micros","returned"}` | `{"answer":"recorded","known":true}` | records `back_done` |

Socket cost, measured on the Mac mini: a whole 5K frame crosses a Unix socket in 4.8 ms (a memcpy of it takes 1.2 ms), and writing it into a running hopd takes 8.3 ms. That is under a third of a 60 Hz frame even when every pixel changes, so the socket stays; IOSurface handles are the upgrade if 5K at 120 Hz with full-screen changes is wanted.

Install. `macos/Scripts/package-work-mac.sh` builds `screen-hop-work-mac.zip` (app, `hopd`, `hop`, user launchd agents, the work Mac policy template, `install.sh`, `INSTALL.md`). It installs into the user's home only; `INSTALL.md` lists the permissions to grant. Grants follow the code signature: `bundle.sh` signs with an Apple Development identity when the keychain has one, so grants survive rebuilds; an ad-hoc build must be granted again after each install. On the Mac mini, screen-hop comes from the `seethruhead/tap/screen-hop` formula: it builds `hop`, `hopd` and `ScreenHop.app` from source on the Mac and puts `install.sh` and the plists in `share/screen-hop`. There is no cask: the app has to carry the Mac mini's own Apple Development identity, and Homebrew's build sandbox cannot reach the keychain, so the keg comes out signed ad hoc and `install.sh --brew` re-signs the app, `hopd` and `hop` in place before it (re)starts the agents. `macos/Scripts/install-home.sh [--host]` refuses without that identity, runs `brew install`, then `install.sh --name mac-mini --home --brew`, which writes the agents against `/opt/homebrew/bin/hopd` and `/opt/homebrew/opt/screen-hop/ScreenHop.app` instead of copying anything. sth-update's `[restart]` entry for `screen-hop` on the Mac mini runs the same `install.sh` after each upgrade, so the new build is signed before it runs; `--dev` builds the work Mac package from this checkout and installs that instead. Either way the agents run hopd with `--notifier app`, the app with no arguments (menu bar, wake-up notifications, viewer on demand) or `--host` once Screen Recording is granted, and the policy is left as it is. Starting the app without `--host` keeps it from asking for Screen Recording before someone is at the desk to answer.
