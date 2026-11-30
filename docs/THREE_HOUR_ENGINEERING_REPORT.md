# MIDI Hub 1.0.0: three-hour engineering sprint report

30 November 2026, 05:25 to about 06:25 IST. Labels: **VERIFIED** observed on this PC · **TESTED** automated tests on a
test backend (not real Windows MIDI) · **FAILED** · **NOT TESTED** · **BLOCKED** · **UNKNOWN**.

**Summary:** the source work is done and passes every automated check. **A candidate was built later the same
morning** (about 09:00, at your request). It was not run during the
sprint. **Update 2026-11-30 09:10 IST:** at your request it was installed over Build 4 and started; see the note at the end.

## 1. Initial source state
VERIFIED: source as left by the overnight session (never built); 72 Rust and 30 interface tests; Build 4 backup hashes
matched; no leftover compiler or test processes; 2.1 GB RAM free. A copy of the starting source is in the session
scratchpad (temporary; there is no Git repository).

## 2. Source files modified
| Area | Files |
|---|---|
| Note ownership | `engine/notes.rs` (rewritten), `runtime/core.rs`, `runtime/output.rs` |
| MIDI file export | new `engine/smf.rs`; `engine/mod.rs`, `core/error.rs`, `runtime/handle.rs`, `src-tauri/src/commands.rs`, `Processing.tsx` |
| Congestion | `runtime/{mod,core,output,handle}.rs`, `Diagnostics.tsx`, `Dashboard.tsx`, `ui.tsx`, `types.ts` |
| Security bounds | `recorder.rs`, `output.rs`, `handle.rs`; comments in `winmm.rs`, `windows.rs`, provider |
| Tests and tools | `tests/{runtime,protocol,smf}.rs`, `App.test.tsx`, `tests/visual/{run.mjs,preview.tsx}`, new `scripts/build-candidate.ps1` |
| Dependencies | `midly` 0.5.3, development only |
| Documents | changelog, README, user guide, status, limitations, parity, security audit, this report |

## 3. Note collision defect and fix (TESTED)
**Defect:** when two keys (or two routes) went to one output note, releasing one silenced the other. Testing also found
two further stuck-note cases: a mapping limited to Note On changed the note but not its release, and a full queue could
drop the release of an accepted note.

**Fix and policy**
- Each sounding output note (destination, channel, note) records which keys hold it: route (which fixes the source
  input), input channel and input note. The sustain pedal is treated the same way.
- A release is held back while another key still holds the note (shown in the monitor as "held by another key"). The
  last release sends one Note Off for each key that joined, so a synthesiser that stacks voices is silenced.
- Striking one key again while held adds nothing; one release lets it go.
- Stopping a route, changing its mapping or losing its input releases only what no other route holds. Panic releases
  everything.
- The release of an accepted note is never refused by a full queue and keeps its route delay. A tripped breaker no
  longer discards queued releases.

## 4. New regression tests
Each failed before its fix, except the exporter's tests, which were written with the new module.

| Test | Covers |
|---|---|
| `keys_that_map_to_one_note_share_it_until_the_last_release` | both release orders, repeated strikes, channels |
| `routes_sharing_a_destination_do_not_release_each_others_notes` | several routes and destinations, route disable, device removal |
| `panic_stop_and_mapping_changes_release_shared_notes` | pedal, mapping change, Panic, several rules |
| `note_off_follows_its_note_on_through_type_limited_mappings` | type-limited rule |
| `an_accepted_note_is_never_left_without_its_release_on_a_congested_output` | full queue (failed with a stuck note) |
| `tests/smf.rs` (7) and `a_recording_exports_as_a_midi_file_and_keeps_the_original` | export |
| `a_backlog_is_attributed_to_the_output_that_has_it` | congestion states, failures |
| `a_hung_driver_cannot_grow_the_queue_without_end` | queue ceiling |
| `a_recording_is_bounded_by_size_and_can_always_be_loaded_again`, `a_test_message_obeys_the_sysex_limit` | bounds |
| Interface: two export tests; Diagnostics and Dashboard congestion | screens |

## 5. Standard MIDI File export (TESTED)
Type 0, or type 1 with a tempo track and one named track per recorded input. 960 ticks per quarter at a declared
120 BPM (events within about 0.26 ms of recorded time; no tempo map is claimed). Channel messages with full status
bytes, SysEx, system common as escape events; real-time messages left out and counted; held notes ended; 32 MB limit;
atomic write to a path chosen in the Windows save dialog. The recording format is unchanged.
Checked byte by byte and with the independent `midly` parser. **NOT TESTED:** the Export button in a running app, and
opening a file in a DAW or player.

## 6. Queue congestion diagnostics (TESTED)
Per output: queued now and capacity, how long the message being sent has been due, sent, slow driver calls, dropped,
failed, longest queue, wait and driver percentiles, and a state judged only on that output: **Normal**; **Elevated**
(20 ms or 256 queued); **Delayed** (100 ms); **Critical** (1 s, or full). Delayed or Critical outputs are named on
Diagnostics and under "Needs attention" on the Dashboard. A failing output is not called slow.
**The drop policy is unchanged**; options and a recommendation are in [known limitations](KNOWN_LIMITATIONS.md) for
your decision. Whether the thresholds suit your real outputs: NOT TESTED. A state is a reading at that moment; the
99 % and longest figures keep the history.

## 7. Benchmarks, before and after (TESTED, in-memory backend)
Five alternating runs; "before" is last night's final benchmark program, "after" was built mid-sprint (before the small
security bounds).

| Scenario | p50 µs before → after | p99 µs before → after | Engine CPU ms (8 s) |
|---|---|---|---|
| 1→1, 500/s | 90 → 91 | 374 → 339 | 62 → 78 |
| 1→5, 500/s | 91 → 94 | 319 → 355 | 78 → 78 |
| 4→4, 250/s each | 70 → 78 | 263 → 335 | 125 → 125 |
| 1→3, 2,000/s | 71 → 72 | 267 → 311 | 188 → 203 |

Reading: typical delivery is unchanged apart from 0–8 µs; upper percentiles moved in both directions, mostly a little
up, within the run-to-run spread seen on this PC. Note ownership adds two small lookups per note. Panic with a stuck
output still takes about 1 ms. 1,000-message bursts varied from 0.2 to 5 ms at p99 for **both** versions: no
conclusion. This says nothing about lag with real drivers and applications (NOT TESTED).

## 8. Security findings (TESTED)
Fixed: recorder memory was bounded only by event count (large SysEx could exhaust memory and produce an unloadable
file); the release queue had no ceiling (now 65,536); test messages ignored the SysEx limit. Three `unsafe` sites were
explained. Details: [audit](SECURITY_AUDIT.md). Still open: unsigned binaries; no independent review.

## 9. Dependency findings
VERIFIED: `cargo audit` 6 warnings (as before; none in the Windows build), `npm audit` 0. Only change: `midly` for
tests. Notices regenerated (241 Rust, 4 npm; development-only crates are not listed).

## 10. Test results (VERIFIED as runs of automated tests)
| Check | Result |
|---|---|
| `npm run check` on the final code | exit 0 |
| Rust | 89 passed (app 3; engine unit 7, conformance 6, protocol 17, runtime 49, MIDI file 7); 5 real-port tests skipped |
| Interface | 32 passed |
| Clippy with the optional own-ports feature | clean (compile only) |
| `npm run visual` | all passed; no browser processes or folders left behind |

Failures met and resolved: two wrong expectations in new tests; a pre-existing race in one test's folder clean-up; the
leak check failed when it ran after many page loads in one tab (it now runs first; a separate run was level). The one
extra timer it counts is the development server's 30-second keep-alive.

## 11. Candidate build: built (VERIFIED), not run (NOT TESTED)
| Attempt (IST) | Result |
|---|---|
| 06:18 | BLOCKED: Claude Code stopped it for low memory; four leftover build processes stopped |
| about 08:50 | FAILED: the running MIDI Hub was `target\release\midi-hub.exe`, which locks the file the build replaces |
| about 08:56 | Succeeded in 4.7 minutes after you quit it, using `scripts/build-candidate.ps1` |

Folder: `release/candidates/MIDI-Hub-v1.0.0-engineering-candidate/` (program, installer, checksums, third-party notices).
VERIFIED: product "MIDI Hub", version 1.0.0; both unsigned; no teVirtualMIDI or debug-port strings in the program; the
same strings absent from the installer file (compressed, so that check says little about its contents); notices
identical to the project's; checksums recomputed and matching.

## 12. Checksums (VERIFIED)
| File | Bytes | SHA-256 |
|---|---|---|
| Candidate installer | 3,066,388 | `ec81c2ca8f6853bf60e7279090a93f23d9975ae4e52316d75950574f44a5bd24` |
| Candidate program | 12,195,328 | `2253563c365685351881ee03290db997c1dd139b625892c77641f245ac7e7194` |
| Build 4 installer (`release/build4`) | unchanged | `2a714c86b5f6a8ca541ece28bff0eeaaca758806af2f47208d4bd55680fd3b2d` |
| Build 4 program (`release/build4`) | unchanged | `280931c4a6b9c6b0a2174d3793db9dd6758f16a355cd3304984b1df9f27e93bd` |
| Installed program | unchanged | `b33c95fe963bc160d8274dda0df537c7727ab459c871a01c8b4d89c9dbe4956d` |

`target/release` now holds the candidate, not Build 4.

## 13. Not performed
Anything on a running candidate or real MIDI: GUI, installation, the Export
dialog, DAW import, ST-50, Piano Logger, Music Lab, BTRP, browser, tray, sleep, Windows 11, soak. The five real-port
tests were not run.

## 14. Decisions for you
1. Queue policy (A–D in known limitations).
2. Whether to install the candidate.
3. teVirtualMIDI licence enquiry, code signing, project licence.

## 15. Remaining defects and limits
Lag on a full PC; no shippable virtual ports; a stuck output can still play many seconds late; a single key re-struck
while held may leave a stacked voice on some receivers; MIDI file export has no import or tempo setting; everything
from the last two sessions is unproven outside automated tests, although it now builds.

## 16. Release readiness
**Not ready for public release.** The source is more correct than Build 4, but the candidate has not been run as an
application.

## Later update: installation (2026-11-30 09:10 IST)
VERIFIED: silent install exit 0; no change to uninstall entries, Run keys, shortcuts or drivers; settings byte-identical
(backup `config.pre-candidate-2026-11-30.json`); installed program `21dd81424cb6f144cc170942b0cd0783b70065b4477e65a9945fdff13e64d69d`
(3 bytes differ from the built file, as with earlier installs); one process, not elevated, window responding; five routes
listed, all Unresolved because Windows listed no ST-50 input. NOT TESTED: forwarding, sound, export, any real-device
behaviour. Sections 11, 12 and 16 describe the state before this installation.

## Later update: clean-up and private publication (30 November 2026)
At the owner's request the Build 4 installer and program (`release/build4`), the `target` and `dist` build folders and
the unused old icons were deleted, so paths to them above no longer exist and going back to Build 4 is no longer
possible from this PC's project folder. The source was pushed to a private GitHub repository and the candidate
installer attached to a pre-release.
