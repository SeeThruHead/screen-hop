# screen-hop on the work Mac

This folder installs screen-hop for your user only. No admin password, nothing outside your home folder, no update checks and nothing that phones out: hopd only dials the two home machines named in its policy.

What the work Mac may do, whatever the home machines' files say:

| Channel | Work Mac | Meaning |
|---|---|---|
| pixels | sends | its screen can be shown on the Mac mini and STHDEV |
| wakeup | sends | it can ask you to come and look |
| input | receives | the Mac mini and STHDEV can move its mouse and type |
| clipboard, files | never | not in the policy, so never opened in either direction |

## Before you start

On the Mac mini and STHDEV, run `hop pair` and note each `name: key` line.

## Install

```sh
cd screen-hop-work-mac
./install.sh --mac-mini-key <mac-mini key> --sthdev-key <sthdev key>
```

It copies `ScreenHop.app` to `~/Applications`, `hopd` and `hop` to `~/.local/bin`, makes this Mac's key (`~/.config/screen-hop/identity.json`, mode 600), writes `~/.config/screen-hop/policy.yaml` from `policy.work-mac.yaml`, and starts two user agents (`vip.sthloc.screen-hop.hopd` and `vip.sthloc.screen-hop.app`). It ends by printing `work-mac: <key>` and a fingerprint.

Paste that line under `machines:` in `~/.config/screen-hop/policy.yaml` on the Mac mini and on STHDEV (their `allow` rules for `work-mac` are in docs/design.md), compare the fingerprint on both screens, and restart hopd there.

## Permissions to grant (System Settings, Privacy & Security)

1. **Screen & System Audio Recording: ScreenHop.** macOS asks the first time it captures. Without it no pixels leave the Mac.
2. **Accessibility: ScreenHop.** Needed to inject the mouse and keys sent from home. Without it the app never starts an input reader; viewing still works.
3. If macOS asks whether **hopd may accept incoming connections** or **find devices on your local network**, allow it: the Mac mini dials in over Thunderbolt and the LAN.

Nothing else: the work Mac never shows notifications from home, so it does not ask for them.

The app is signed ad hoc unless you built it with `SIGN_IDENTITY`. An ad-hoc signature changes with every build, so after installing a new build grant Screen Recording and Accessibility again (remove the old ScreenHop entry first).

## Check it

```sh
~/.local/bin/hop status
```

shows each home machine linked, with `sends [pixels, wakeup], receives [input]`. The menu bar shows `hop ●2` when both are linked. Logs are in `~/Library/Logs/screen-hop/`.

`~/.local/bin/hop wake --to mac-mini "Work Mac needs you"` sends a wake-up home.

## Home Macs install from Homebrew instead

The Mac mini does not use this folder's copies. It installs `seethruhead/tap/screen-hop`, which builds `hopd`, `hop` and `ScreenHop.app` on the Mac, then runs the same script from the formula:

```sh
brew install seethruhead/tap/screen-hop
$(brew --prefix)/opt/screen-hop/share/screen-hop/install.sh --name mac-mini --home --brew
```

`--brew` copies nothing: it re-signs the brew build's app, `hopd` and `hop` with the Apple Development identity when the keychain has one (Homebrew's build sandbox cannot reach the keychain, so brew builds them signed ad hoc), and points the agents at `$(brew --prefix)/bin/hopd` and `$(brew --prefix)/opt/screen-hop/ScreenHop.app`. Every upgrade has to run it again, or Screen Recording and Accessibility stop matching the new build. On the Mac mini sth-update does that itself, from this line in `~/.config/sth-update/config.toml`:

```toml
[restart]
screen-hop = ["/opt/homebrew/opt/screen-hop/share/screen-hop/install.sh", "--name", "mac-mini", "--home", "--brew"]
``` The work Mac keeps using this folder.

## Undo

```sh
./uninstall.sh           # keeps the key and policy
./uninstall.sh --purge   # removes them too
```
