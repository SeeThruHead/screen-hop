# screen-hop

Show one machine's screen on another and hop between them, over whatever link is fastest (Thunderbolt Bridge, USB networking, LAN or a tailnet), with a per-pair policy of what may cross (pixels, input, clipboard, files, wake-ups) and default deny.

A machine can also wake another one up: a short plain-text message ("Work Mac is waiting for you to solve a CAPTCHA") that shows as a notification on the other machine; clicking it brings the sender's screen up, and a hotkey takes you back to where you were.

Status: the Rust core (policy, wake-ups, encrypted protocol, transport selection, durable outbox, `hopd` and `hop`) works. Screen capture, the codec and the viewers are next; see `docs/design.md` and `.tickets/`.

```sh
cargo build --release
hop init --name sthdev
hop pair                       # paste the printed line into the other machine's policy.yaml
hopd &
hop wake --to mac-mini "Build finished"
hop status
```

MIT licensed.
