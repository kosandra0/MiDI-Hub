# MIDI Hub 1.0.0

A local Windows utility to route, filter, map, monitor and record MIDI, which keeps running in the notification area.

**Status: paused (30 November 2026). A release candidate for personal use, not a released v1.0.0.** Several release
gates are still open; see
[implementation status](docs/IMPLEMENTATION_STATUS.md) and [known limitations](docs/KNOWN_LIMITATIONS.md).

## What it does

- Routes MIDI 1.0 between devices: fan-out, merge, internal buses, per-route delay and channel mask.
- Ordered filters and mappings (channel, transpose, note maps, velocity curves, CC, program, pitch bend,
  duplicate, block) with a preview that sends nothing.
- Loop warnings, a flood circuit breaker, note-safe cleanup and Panic.
- Live monitor, recorder and playback with Standard MIDI File export, profiles with import/export, diagnostics.
- A Dashboard showing each route as a cable, a live keyboard, and a **PC sound** switch for the Windows synth.
- Version number and update log inside the app.
- Tray, close-to-tray, optional start at sign-in, single instance, suspend/resume handling.

## Dependency on loopMIDI and similar tools: read this first

**MIDI Hub is not fully independent and is not a loopMIDI replacement.** Programs such as browsers, DAWs, games and
piano apps can only receive MIDI from a port that Windows lists. Creating such a port needs a MIDI driver. The standard
build includes none.

| What you want to do | Extra tool needed? |
|---|---|
| Play a keyboard through the Windows synth (**PC sound**) | No |
| Send to real MIDI devices | No |
| Filter, map, monitor, record and export MIDI | No |
| Route between ports that already exist | No |
| **Send MIDI into another program** | **Yes: loopMIDI or another loopback tool** |

### Setting it up
1. Install [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html) (a separate product with its own terms).
2. Create one port for each program, and leave loopMIDI running.
3. Restart MIDI Hub and any program that was already open if a new port does not appear.
4. In MIDI Hub, route your keyboard to the port; in the program, choose that port as its MIDI input.

MIDI Hub does not ship, download or install loopMIDI or any driver.

### The optional local build
The source contains an adapter for an installed teVirtualMIDI driver (the driver loopMIDI installs), off by default.
With it MIDI Hub can create ports itself, so loopMIDI need not be running, but the driver must still be installed. It
has passed engine-level port tests and has not been run inside the app. **Do not distribute such a build:** the vendor
states that software linking to the SDK may not be distributed without prior clearance
([decision 0002](docs/decisions/0002-virtual-endpoint-provider.md)). Review those terms before making this repository
public.

### Ways to remove the dependency later
| Option | Windows 10 | What it needs |
|---|---|---|
| Licence the teVirtualMIDI driver | Yes | Written clearance, probably a fee |
| Write and sign a MIDI Hub driver | Yes | Months of specialist work, paid signing, upkeep |
| Windows MIDI Services | No (Windows 11 25H2+ per Microsoft's notes) | A new backend and a PC to test it |

None is built. Details: [feasibility study](docs/driver-strategy/MIDI_HUB_VIRTUAL_DRIVER_FEASIBILITY.md). MIDI Hub never
simulates a system-wide port.

## Supported and tested

| Environment | Routing (WinMM) | Windows MIDI Services | Virtual port creation | Tested |
|---|---|---|---|---|
| Windows 10 22H2 x64 | Yes | Not supported by Microsoft's API | Optional local build only | Yes, one PC ([report](docs/PHASE2_FINAL_REPORT.md)) |
| Windows 11 23H2 / 24H2 x64 | Expected | API unavailable | Optional local build only | **Not tested** |
| Windows 11 25H2+ x64 | Expected | Detected; **no adapter yet** | Optional local build only | **Not tested** |

## Build and test

Requirements: Windows x64, Rust (MSVC toolchain), Node.js 22+, WebView2.

```
npm install
npm run check                 # types, lint, UI tests, rustfmt, clippy, Rust tests
npm run tauri dev             # run from source
npm run visual                # headless layout, accessibility and leak checks (uses Edge, opens no window)
npm run bench -- ABCDEFGHIJKLMNOPQ   # routing benchmark on an in-memory backend (no MIDI devices)
npm run tauri build           # public build and installer (target/release/bundle/nsis)
```

Local virtual-port evaluation (needs loopMIDI or the driver installed; do not distribute):

```
npm run tauri build -- --features tevirtualmidi --no-bundle
cargo build --release -p midi-hub-engine --example midi_probe
cargo test --release -p midi-hub-provider-tevirtualmidi -- --ignored --test-threads=1
```

## Layout

Candidate build helper: `scripts/build-candidate.ps1` (builds, copies aside and checks; installs nothing). Built files
are not stored in the repository; the unsigned installer is attached to the pre-release on GitHub.

Reports: [performance](docs/PERFORMANCE_BENCHMARKS.md), [feature parity](docs/FEATURE_PARITY.md),
[security](docs/SECURITY_AUDIT.md), [virtual port study](docs/driver-strategy/MIDI_HUB_VIRTUAL_DRIVER_FEASIBILITY.md),
[latest sprint report](docs/THREE_HOUR_ENGINEERING_REPORT.md).

`crates/engine` message model, pipeline, runtime, backends, configuration · `crates/provider-tevirtualmidi` optional
provider · `src-tauri` desktop shell and IPC · `src` React UI · `tests/midi-vectors` cases from the specification ·
`docs` guides, decisions and evidence.

## Install, upgrade, uninstall and backup

The installer is per user and unsigned. Upgrading keeps settings. Uninstalling removes the sign-in entry and keeps
settings. Settings live in `%APPDATA%\com.midihub.desktop\` (`config.json`, `config.backup.json`, `logs\`); copy that
folder to back them up, or use Profiles → Export.
