# Implementation status (30 November 2026, IST): project paused

Development was paused by the owner on 30 November 2026.

**Version 1.0.0 is installed on the test PC and usable there for routing between existing MIDI devices. It is not a
released v1.0.0 and is not ready for other people to rely on.** The source is in a private GitHub repository, with
the installer as a pre-release.

The installed app is the engineering candidate of 30 November and matches the source. On real hardware it has so far
only been seen to reconnect the ST-50 and forward to the two unmuted routes inside MIDI Hub. Newer features
(shared-note ownership, stuck-note fixes, MIDI file export, congestion states) are proven by automated tests only.
Details: [sprint report](THREE_HOUR_ENGINEERING_REPORT.md), [overnight report](OVERNIGHT_ENGINEERING_REPORT.md),
[Phase 2 report](PHASE2_FINAL_REPORT.md).

Status: **Verified** = ran on real Windows MIDI or the installed application · **Tested** = automated tests only ·
**Open** = not done or blocked.

## Installed build (candidate of 30 November)
Installer 3,066,388 bytes, SHA-256 `ec81c2ca8f6853bf60e7279090a93f23d9975ae4e52316d75950574f44a5bd24`; unsigned; public
build (no virtual port creation). The earlier Build 4 installer was deleted on 30 November at the owner's request. "Verified on build
N" below refers to earlier builds.

## Automated checks (current source)
| Check | Result |
|---|---|
| Rust tests (engine 86: 7 unit, 6 conformance, 17 protocol, 49 runtime, 7 MIDI file; app 3) | 89/89 |
| Strict clippy, rustfmt | Clean (default features) |
| Interface tests, type check, lint | 32/32, clean, clean |
| Headless layout, accessibility and leak checks (`npm run visual`) | Passed |
| Real virtual port tests (`end_to_end`, `public_path`) | Not rerun after the 29–30 November changes |

## Requirements
| Req | Requirement | Status | Gap |
|---|---|---|---|
| §2.2 | WinMM input and output | Verified, including the ST-50 keyboard | large SysEx |
| §2.2 | Windows MIDI Services | Open | detection only |
| §2.2 | Virtual port provider | Open in the public build | driver licence |
| §3 | Pipeline, threads, queues | Verified | lag when the PC is full |
| §5 | Routing, fan-out, order | Verified | |
| §5.4 | Loop protection | Verified before installation | not retried in the installed app |
| §6 | Filters, mappings, preview | Verified (filter, transpose on hardware) | other transforms tested only |
| §7 | Monitor, recorder, diagnostics | Verified; MIDI file export and congestion states Tested | export dialog, DAW import, diagnostic export |
| §8.1 | Tray, close to tray, Exit | Verified on build 1 | "PC sound" tray item |
| §8.2 | Single instance, start at sign-in | Verified | real sign-out or restart |
| §8.3 | Suspend and resume, device return | Verified on build 3 | cable unplug; build 4 |
| §9 | Interface (redesigned) | Tested; partly verified | live keyboard on hardware, scaling, screen reader |
| §10 | Configuration and backup | Verified (load, save, upgrade) | import in the installed app |
| §12 | Performance | Engine benchmarked ([results](PERFORMANCE_BENCHMARKS.md)); app partly measured | while playing, graphics use, soak |
| §16 | Installer | Verified install, upgrade, uninstall | delete-data option |
| §17 | Piano Logger, Music Lab, BTRP, browser | Verified on build 1 through loopMIDI ports | build 4 |

## Release gates (§14.2)
| Gate | State |
|---|---|
| A endpoint reality | Open: public build creates no ports |
| B route integrity | Verified on hardware |
| C mapping correctness | Tested; transpose verified on hardware |
| D feedback safety | Verified before installation |
| E background lifecycle | Verified apart from a real sign-in |
| F clean installer | Verified on the development PC; clean PC open |
| G performance | Open: engine measured; lag on a full two-core PC unresolved |
| H licensing and signing | Open |
