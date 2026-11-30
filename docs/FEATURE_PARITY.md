# Feature parity with loopMIDI and MIDI-OX (30 November 2026, updated after the three-hour sprint)

Evidence for the other products is limited to their official pages, fetched 30 November 2026:
[loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html) and [MIDI-OX program page](http://www.midiox.com/app.htm).
MIDI-OX's change history, help file and forum were **not** read, so it certainly has features not listed here. Neither
product was run for this comparison. **MIDI Hub does not have full parity with either.**

Status: **COMPLETE** works in MIDI Hub and has been tested · **PARTIAL** · **NOT IMPLEMENTED** · **BLOCKED** needs a
licence or decision · **NOT VERIFIED** built but not proven on real hardware or applications.

## Virtual ports (loopMIDI's job)
| Capability | loopMIDI | MIDI Hub public build | Status |
|---|---|---|---|
| Create system-wide ports | Yes (virtualMIDI driver) | No | BLOCKED (local build creates them; not distributable) |
| Delete and name ports | Port configuration | Local build only | BLOCKED |
| Several ports | Yes | Local build only | BLOCKED |
| Ports exist while the app runs | Yes | Same limitation in the local build | BLOCKED |
| Autostart at logon | Yes, from tray menu | Start at sign-in setting | NOT VERIFIED (no real sign-in tested) |
| Run from the tray, disable | Yes | Tray, Pause | COMPLETE |
| Port activity and discovery | Not stated on the page | Device list, counters, per-output timings | COMPLETE |
| Port limit | Not stated | 128 per profile, warning at 16 | NOT VERIFIED |
| Driver/backend choice | virtualMIDI | WinMM; Windows MIDI Services detected only | PARTIAL |

## Routing
| Capability | MIDI-OX page | MIDI Hub | Status |
|---|---|---|---|
| Pass input to an output | Yes | Routes | COMPLETE |
| One-to-many, many-to-one, many-to-many | Not stated | Yes | COMPLETE (many-to-one tested with a test backend only) |
| Two-way routing | Not stated | Two routes, loop warning | NOT VERIFIED in the installed app |
| Loop protection | Not stated | Cycle warning and rate breaker | COMPLETE |
| Device reconnection | Not stated | Automatic retry; Windows may require restart | PARTIAL |

## Processing, monitoring and recording
| Capability | MIDI-OX page | MIDI Hub | Status |
|---|---|---|---|
| Filtering | Yes | Class, channel, note, velocity, CC, program, pitch, SysEx prefix | COMPLETE |
| Data mapping | Yes | Channel, transpose, note and range maps, velocity scale and curves, CC, program, pitch bend, duplicate, block | COMPLETE (scope of MIDI-OX mapping not compared item by item) |
| Display incoming data | Yes | Monitor with filters and export (CSV, JSON) | COMPLETE |
| Generate MIDI from computer keyboard or control panel | Yes | Test message form only | PARTIAL |
| SysEx librarian (store, send, receive dumps) | Yes | Routes SysEx to 1 MB; sends typed hex; records optionally | PARTIAL, no librarian |
| Record and log MIDI | Yes | Recorder with playback | COMPLETE |
| Convert logs to Standard MIDI File | Yes (Text To MIDI) | Recorder exports type 0 and type 1 at a fixed 120 BPM; real-time messages left out | NOT VERIFIED: tested with an independent parser, not opened in another program or exported from the running app |
| Scripting / COM automation | Yes | None (unrestricted scripting is excluded from v1.0 by the specification) | NOT IMPLEMENTED, future development |
| Clock handling | Not stated | Routed and filterable; no clock generation or tempo display | PARTIAL |
| Diagnostics | Diagnostic tool | Capabilities, counters, stage timings, per-output congestion state, report | COMPLETE in tests; new parts NOT VERIFIED in a running build |

## Persistence and background operation
| Capability | MIDI Hub | Status |
|---|---|---|
| Save configuration, profiles, import and export | Yes, with backup and corruption recovery | COMPLETE (import dialog not exercised in the installed app) |
| Restore routes automatically | Yes | COMPLETE |
| Keep running in the background | Tray | COMPLETE |
| Survive sleep | Retry after wake | COMPLETE on build 3; current source NOT VERIFIED on hardware |

## MIDI Hub features not listed for either product
Cabled Dashboard with live keyboard, PC sound switch, per-route delay and channel mask, internal buses, note-safe
cleanup, previewing a mapping without sending. (Not listed on the pages read; not proof they are absent.)

## Gaps to close, in order
1. Virtual ports that can be shipped (licence or Windows MIDI Services).
2. SysEx librarian.
3. A control panel or computer-keyboard input.
4. Standard MIDI File **import**, and a tempo setting for export.
5. Scripting: not before a later version, and only with restrictions.

## How to read the statuses
COMPLETE rows were tested as stated; those changed on 30 November are proven by automated tests only until the
candidate is run on real devices.
