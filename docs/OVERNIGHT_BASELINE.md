# Engineering baseline before the overnight session (30 November 2026, 03:00 IST)

Established by reading the current source and tests. "Build 4" is the installed 1.0.0.

## Inputs read
`MASTER_DEVELOPMENT.md` (current state and recent entries), Phase 2 report, status, limitations, README, changelog,
notices, decisions 0001 and 0002, and `IMPLEMENTATION.md` sections 11–14 (plus its headings). The 1.9 MB specification
was read in full at the first build session, **not** reread in full tonight.

## Artefacts
| Item | SHA-256 |
|---|---|
| Installed program | `b33c95fe963bc160d8274dda0df537c7727ab459c871a01c8b4d89c9dbe4956d` |
| Build 4 installer (kept in `release/build4/`) | `2a714c86b5f6a8ca541ece28bff0eeaaca758806af2f47208d4bd55680fd3b2d` |
| Build 4 program as built (kept in `release/build4/`) | `280931c4a6b9c6b0a2174d3793db9dd6758f16a355cd3304984b1df9f27e93bd` |

## Architecture
```
React UI (src/) ──Tauri commands + "engine-changed" event── src-tauri/ ── Engine handle (engine crate)
WinMM callback ─► bounded ingress (8192) ─► "midi-engine" thread ─► per-output queue (2048) ─► "midi-out" thread ─► driver
                                              │ routes, filters, mappings, breaker, note tracker
                                              └─ telemetry (mutex) and monitor ring (mutex) ◄─ UI reads
```
| Rust module | Responsibility |
|---|---|
| `core/{message,parser,model,error}` | One MIDI 1.0 message, stream parser, endpoint types, typed errors |
| `backend/{mod,winmm,windows,fake}` | Backend traits; WinMM devices; power events and Windows MIDI Services detection; test double |
| `engine/{filter,mapping,pipeline}` | channel mask → input filter → mappings → post filter |
| `engine/{graph,guard,notes}` | Cycle detection, per-route breaker, held-note tracking and Panic messages |
| `engine/{monitor,recorder,stats,route}` | Bounded history, recording, counters and latency ring, route model |
| `engine/runtime/{core,handle,output,activity,mod}` | Engine thread, public API, output workers, live-key state, telemetry |
| `config`, `diagnostics` | Versioned JSON with atomic save and backup; rotating log and report |
| `provider-tevirtualmidi` | Optional virtual ports through an installed driver; excluded from public builds |
| `src-tauri/{lib,commands,lifecycle,main}` | IPC, tray, single instance, startup, close-to-tray |

**Input lifecycle:** `midiInOpen` with a callback and four 4 KB SysEx buffers; a helper thread requeues them. Closing
stops, resets, unprepares and closes; memory is deliberately leaked if close fails.
**Output lifecycle:** one worker per open output; short messages via `midiOutShortMsg`, SysEx via `midiOutLongMsg`.
**Device changes:** notification → 2.5 s quiet period → re-read, plus a 2 s follow-up; failed reopen retried at
1, 2, 4, 8, 16, 30 s.
**UI:** ten screens in `src/features`; one snapshot poll per second while visible; live keys 3–12 polls per second on
the Dashboard only.
**Persistence:** `%APPDATA%\com.midihub.desktop\config.json` (schema 1), backup on save, corrupt files preserved.

## Limits (from source)
Ingress 8192; output queue 2048; delayed messages 16,384 per output; internal bus queue 1024; monitor 20,000 rows
maximum (2000 and 1000 rows/s by default); recording 200,000 events / 32 MB; config 8 MB; import 2 MB; 64 profiles,
512 routes, 128 ports; delay 10 s; SysEx limit 64 KB by default; log 3 × 512 KB.

## Performance counters that exist
Messages received, parsed, invalid, filtered, mapped, sent, send failed, queue overflow; breaker trips; reconnect
attempts and failures; SysEx bytes; queue high-water marks; receive-to-send latency (last 4096, overall and per route).
**Missing:** waiting time in each queue, engine processing time, driver send time, per-output congestion.

## Test coverage at the start
62 Rust (engine unit 6, conformance 6, protocol 17, runtime 32, app 1) and 28 interface tests, all passing. Ignored
tests that need real ports (`end_to_end`, `public_path`) were not run tonight.

## Requirements traceability
| Spec | Requirement | Source | Tests | State |
|---|---|---|---|---|
| §2 | WinMM backend | `backend/winmm.rs` | 5 unit; real tests earlier | Implemented |
| §2 | Windows MIDI Services | `backend/windows.rs` | none | Detection only |
| §2, §4 | Virtual ports | provider crate, `handle.rs`, `VirtualPorts.tsx` | fake provider; ignored real tests | Not in public build |
| §3 | Threads and bounded queues | `runtime/` | runtime stress and slow-output tests | Implemented; one stall defect found tonight |
| §5 | Routing, fan-out, merge, buses, delay | `core.rs`, `output.rs` | runtime | Implemented |
| §5.4 | Loop protection | `graph.rs`, `guard.rs` | protocol, runtime | Implemented |
| §6 | Filters and mappings | `filter.rs`, `mapping.rs` | 1,180 specification cases | Implemented |
| §7 | Monitor, recorder, diagnostics | `monitor.rs`, `recorder.rs`, `diagnostics.rs` | runtime, UI | Implemented |
| §8 | Tray, startup, sleep | `lifecycle.rs`, `windows.rs` | startup registration unit test; fake suspend | Tray logic has no automated tests |
| §9 | Interface | `src/` | 28 | Implemented; scaling and screen reader unverified |
| §10 | Configuration | `config/mod.rs` | runtime persistence/import | Implemented; large and hostile import cases thin |
| §11 | Security | capabilities, validation | partial | Audit tonight |
| §12 | Performance budgets | — | no benchmark suite before tonight | Partly measured |
| §16 | Installer | `tauri.conf.json`, NSIS hooks | manual | Implemented, unsigned |
| §17 | Piano Logger, Music Lab, BTRP | none needed | owner-observed on build 1 | Works through loopMIDI |

## Known limitations and open defects at the start
Lag when the PC is full; no virtual ports in the public build; unsigned; project licence unchosen; live keyboard below
the fold with five routes; about 25–30 MB more memory than build 1; tray "PC sound" unverified; build 4 untested with
hardware and applications.
