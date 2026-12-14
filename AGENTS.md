# screen-hop for agents

Read `docs/design.md` first. Tickets live in `.tickets/` (the `tk` CLI); the epic is "screen-hop".

## Commands

- `cargo fmt --all --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`. CI runs exactly these on the `sthdev` runner (`.gitea/workflows/check.yml`). Run them before every push.
- On STHDEV wrap full test or clippy runs in `heavy` when other heavy work may be running.
- The end-to-end test (`crates/hop/tests/e2e.rs`) starts real `hop` and `hopd` processes on 127.0.0.1 with temporary config and state directories; it never touches a real install.

## How it starts

- `hop init --name <machine>` writes `~/.config/screen-hop/identity.json` (mode 600) and a default-deny `policy.yaml`.
- `hopd` reads identity and policy, opens `~/.local/state/screen-hop/hop.db`, listens on `--listen` (default `0.0.0.0:49380`), writes the bound address to `hopd.addr`, serves `hopd.sock` (JSON control) and `frames.sock` (capture sources and viewers, see "Frame socket" in the design), and holds a link to every machine that has `reach` addresses and a non-empty grant.
- `--config-dir`, `--state-dir` (or `HOP_CONFIG_DIR`, `HOP_STATE_DIR`) point both binaries at another instance. Test against an isolated instance, never Shane's running one.

## Architecture rules

- Policy decisions live only in `hop-policy`. Nothing else intersects channel sets; everything asks `Agreed`.
- A channel's handler exists only if `Agreed` allows it (`Option` built from `Agreed`). Never add a handler that checks a flag at receive time instead.
- Wake-up text only comes from `WakeText::parse`. Never add a constructor, `From<String>` or unchecked deserialization.
- Persistence lives only in `hop-store`. The rate limit is computed from stored rows, never kept as a counter.
- Every new timing-relevant step emits a typed `metrics::Event`; the benchmarks and the autoresearch loop read these.
- Rust style: no comments, no `for`/`while`/`loop`, no `unwrap`/`expect` outside tests (clippy denies them), no mutation beyond what a library's interface forces (`snow` state, mutex guards); hide that behind a function that reads declaratively.

## Protocol rules

- Postcard has no field tags. Never change the shape of an existing `Message` variant or anything inside it; add a new variant at the end and bump `PROTOCOL_VERSION` only if old peers must refuse.
- Keep golden-byte fixtures for shipped messages; they must keep decoding.
- Policy files and the store are only ever added to: new optional keys, new nullable columns.

## What reviewers check instead of a linter

- Single level of abstraction in orchestrating functions (`session::serve`, `peers::step`, `daemon::run`).
- Names say what a value means in the domain.
- Every external wait has a timeout (handshake, dial, control socket).
- No secret, key or real machine address is committed; example keys in tests are fixed byte patterns.
- No employer names or details in this repo.
