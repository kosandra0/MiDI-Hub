# MIDI Hub 1.0.0: overnight engineering report

30 November 2026, about 02:59 to 04:40 IST. Labels: **VERIFIED** observed on this PC · **TESTED** shown by automated
tests or a test backend only · **FAILED** · **NOT TESTED** · **UNKNOWN** · **BLOCKED**.

## 1. Executive summary
- **Three real defects found and fixed in source** (TESTED): a stuck output froze all routing during Panic (1.65 s in
  the benchmark, 4.6 s in the test); a velocity-limited mapping left notes sounding for ever; PC sound showed "on" when
  nothing could play.
- The live keyboard now stays on screen (TESTED in a headless browser at nine sizes).
- New: stage and per-output timings, a routing benchmark, headless layout and leak checks, four research and audit
  documents.
- **No new installer or program exists** (BLOCKED): the candidate build was stopped for low memory. **The installed app
  is unchanged and has none of tonight's fixes.**
- The memory shortage was probably caused by my own layout test, which left 51 invisible Edge processes running.
  They are closed and the test is fixed.
- **Not solved:** lag on a full PC, shippable virtual ports, signing, Windows 11, release readiness.
- The session used under two hours, not the six to seven planned; work stopped where the tasks were done or blocked.

## 2. Initial application state
VERIFIED: Build 4 installed (`b33c95fe…56d`). Its source had 62 Rust and 28 interface tests recorded as passing. Full
baseline: [OVERNIGHT_BASELINE.md](OVERNIGHT_BASELINE.md).

## 3. Source files changed
| Area | Files |
|---|---|
| Engine | `runtime/{core,handle,mod,output}.rs`, `stats.rs`, `diagnostics.rs`, `Cargo.toml`, new `examples/bench.rs` |
| Engine tests | `tests/runtime.rs` (+8 tests), `tests/protocol.rs` (one type annotation) |
| App shell | `src-tauri/src/lifecycle.rs` |
| Interface | `types.ts`, `Dashboard.tsx`, `Diagnostics.tsx`, `PatchBay.tsx`, `ui.tsx`, `app.css`, `App.test.tsx` |
| Test tools | new `tests/visual/`, `package.json` (`visual`, `bench` scripts) |
| Documents | changelog, README, limitations, user guide, driver notes, and the new reports |

A copy of the starting source is in the session scratchpad (temporary). No Git repository exists.

## 4. MIDI engine improvements
| Change | Result |
|---|---|
| Output queue: releases and Panic never wait; emergency stop jumps the backlog; ordinary limit unchanged | TESTED |
| Note Off follows its Note On through velocity-limited mappings | TESTED |
| Stage timings and per-output congestion, shown on Diagnostics and in the report | TESTED |
| Percentile work moved off the routing thread; one lock per send; faster percentiles | TESTED |
| Thread priority | Compared; **unchanged** (see 6) |
| Retry, routing, ordering behaviour | Unchanged; existing tests pass |

## 5. Latency before and after
TESTED on the in-memory backend; full tables in [PERFORMANCE_BENCHMARKS.md](PERFORMANCE_BENCHMARKS.md).

| | Before | After |
|---|---|---|
| Panic call with one stuck output | 1,654 ms | 1 ms |
| Typical delivery, 1 to 5 outputs at 500/s (p50, six alternating runs) | 81 µs | 88 µs |
| Same, p99 | 343 µs | 363 µs |
| 10,000-message burst, p99 | 6.2 ms | 7.6 ms (single runs) |

Ordinary routing was **not made faster**; it was already well under a millisecond. The new timing records add about
0.4–0.5 % of one core at 500 messages a second. **The lag you hear on a full PC is not shown to be improved** (NOT
TESTED): it involves real drivers and receiving programs, which this benchmark excludes.

## 6. CPU and memory
- Thread priority with the processor saturated (TESTED): normal p50 6–18 ms, p99 40–56 ms; above normal or highest
  p50 under 0.1 ms, p99 under 0.5 ms. Highest kept.
- Installed Build 4, idle (VERIFIED, read-only): 0 % CPU over 34 s; 158.9 MB private in 7 processes, 151 MB of it the
  web view. Earlier 176 MB readings were taken just after use.
- Interface (TESTED): script memory 5–8 MB and level; no leaked timers or listeners; nothing runs while hidden.
- No memory reduction was made. Candidate memory and CPU: NOT TESTED.

## 7. Queue analysis
Healthy outputs: queue high water under 70 of 2,048. A slow output fills its own queue and drops its newest messages,
counted, without delaying others. A full queue behind a 5 ms driver means about 12 s of delay for that output; the
earlier real session reached 1,060 and 2,035. Recommendation: decide on a shorter or time-based limit.

## 8. Dashboard and interface
TESTED in headless Edge with sample data: keyboard visible without scrolling at nine window sizes with 5 and 12 routes
(failed on Build 4's layout, passes now); all ten screens without sideways overflow, with named controls and one
heading; light theme and reduced motion without animation; forced colours; Tab order. Real window, real scaling and a
screen reader: NOT TESTED.

## 9. Tray and background
TESTED: Open, Pause, Resume, Panic, Exit, PC sound and close-to-tray decisions (logic extracted, behaviour unchanged).
PC sound: only synth routes change, held notes released there only, other profiles untouched, remembered after restart,
safe while the synth is missing, and now enables disabled synth routes when switched on. Single-instance handling: NOT
TESTED automatically. **Clicking the tray PC sound item: NOT TESTED** (needs you).

## 10. MIDI message correctness
TESTED: every channel message on channels 1 and 16 at value limits, system common, real time including Reset, SysEx
up to 4,000 bytes byte for byte; route isolation at note and channel limits; existing 1,180 specification cases.
Limit: two keys clamped to the same transposed note share one release.

## 11. Feedback prevention
TESTED: existing loop, flood, repeat and healthy-traffic tests pass; Panic works while a breaker is tripped, the route
stays tripped, and recovers after reset.

## 12. Driver feasibility
[Study](driver-strategy/MIDI_HUB_VIRTUAL_DRIVER_FEASIBILITY.md). Microsoft's release notes say Windows MIDI Services
works only on Windows 11 25H2 and later and not on Windows 10; releases read are previews. teVirtualMIDI software may
not be distributed without clearance. Recommendation: keep requiring loopMIDI now; ask the vendor; prototype a Windows
MIDI Services backend on 25H2. Nothing implemented.

## 13. loopMIDI and MIDI-OX parity
[Matrix](FEATURE_PARITY.md). Not at parity: shippable virtual ports (BLOCKED), Standard MIDI File export and scripting
(not implemented), SysEx librarian and keyboard/control-panel input (partial). Only the official feature pages were read.

## 14. Security findings
[Audit](SECURITY_AUDIT.md). No exploitable defect found by the author's inspection (not an independent review). Open:
unsigned binaries; some `unsafe` blocks lack comments; release messages are no longer capped (bounded in practice).

## 15. Dependencies
VERIFIED: `cargo audit` 0 vulnerabilities, 6 warnings, none in the Windows build; `npm audit` 0. No runtime dependency
changed. Notices regenerated (241 Rust, 4 npm).

## 16. Build information
- **No candidate.** `npm run tauri build` with one compile job was started at about 04:31 and stopped by Claude Code for
  critically low system memory (BLOCKED). Its compiler processes were still running afterwards; I stopped them. It was
  not restarted.
- Unchanged (VERIFIED): `target/release/midi-hub.exe` and `release/build4/midi-hub.exe`
  `280931c4a6b9c6b0a2174d3793db9dd6758f16a355cd3304984b1df9f27e93bd`; installer
  `2a714c86b5f6a8ca541ece28bff0eeaaca758806af2f47208d4bd55680fd3b2d`; installed program
  `b33c95fe963bc160d8274dda0df537c7727ab459c871a01c8b4d89c9dbe4956d`.

## 17. Passed
| Check | Result |
|---|---|
| `npm run check` (type check, lint, interface tests, format, strict clippy, `cargo test --workspace`) | exit 0 |
| Rust tests | 72/72 (app 3; engine unit 6, conformance 6, protocol 17, runtime 40) |
| Interface tests, after the final changelog and test edit | 30/30 |
| Clippy with the optional own-ports feature (compile only) | clean |
| Headless layout, accessibility and leak checks | all passed (memory part rerun after the shutdown fix) |

## 18. Failed (all resolved)
The congestion, timing, velocity-pairing, PC sound, keyboard-layout and Diagnostics tests failed first by design.
Test mistakes corrected: pausing also sends Panic; unknown profile fields are kept on purpose; two 1.0.0 changelog
headings; a theme test that raced the first paint; one clippy lint in the benchmark.

## 19. Blocked
Candidate build (memory) · shippable virtual ports (licence) · Windows 11 and Windows MIDI Services (no machine) ·
signing and project licence (your decision).

## 20. Needs you
Build and install the candidate when memory is free · then: ST-50 on the new Dashboard, tray PC sound click, Piano
Logger, Music Lab, BTRP and browser, sleep and wake, one fast-playing session with **Diagnostics → Where the time
goes** open afterwards to see which output lags.

## 21. Release readiness
**Not ready for public release.** More reliable in source than Build 4, but untested as a built program. Open: signing,
licence, virtual ports, clean PC and Windows 11, soak, lag, and everything in section 20.

## 22. Next session
1. Close heavy programs, build the candidate, record checksums, install with your approval.
2. Capture the new timings during real fast playing and act on the slow output they name.
3. Decide the output queue bound.
4. Ask the teVirtualMIDI vendor for terms.
5. Add Standard MIDI File export.
