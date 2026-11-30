# MIDI Hub 1.0.0: Phase 2 final report

Written 30 November 2026 (IST). One PC: Windows 10 Enterprise 22H2 (build 19045), Pentium G3240 (2 cores), 8 GB RAM,
1920×1080 at 100 % scaling. Nothing was published, pushed or committed.

**Verdict: good for your own use on this PC. Not ready for a public v1.0.0 release.**

Labels: **VERIFIED** observed here (measurement, log, screen, or what you reported hearing or seeing) · **FAILED**
did not work · **NOT TESTED** not run · **UNKNOWN** could not be established · **BLOCKED** cannot be done yet.

## Which build was tested
Testing led to fixes, so four builds were installed one after another. Each result below names its build.

| Build | Installed | What changed |
|---|---|---|
| 1 | 29 Nov evening | First installer |
| 2 | 29 Nov 23:46 | Right-click menu, Ctrl+K, startup registration, thread priority |
| 3 | 30 Nov 00:42 | Retry after sleep |
| **4 (installed now)** | 30 Nov 02:11 | New design, PC sound, slider fix, live keyboard, update log, new logo |

Installed now: installer `MIDI Hub_1.0.0_x64-setup.exe`, 3,020,234 bytes, SHA-256
`2a714c86b5f6a8ca541ece28bff0eeaaca758806af2f47208d4bd55680fd3b2d`. Built program 11,983,872 bytes, SHA-256
`280931c4a6b9c6b0a2174d3793db9dd6758f16a355cd3304984b1df9f27e93bd`; installed program SHA-256
`b33c95fe963bc160d8274dda0df537c7727ab459c871a01c8b4d89c9dbe4956d` (differs by 3 bytes, the installer-type marker).

Automated checks on build 4's source: interface tests 28/28, Rust tests 62/62, type check, lint, strict clippy and
formatting clean. The tests on real virtual ports (`end_to_end`, `public_path`) were **NOT TESTED** after these changes.

## A. Installation
| Check | Result |
|---|---|
| Checksums before first install | VERIFIED |
| Per-user silent install, no admin-only location, shortcuts and uninstall entry | VERIFIED (build 4, exit 0) |
| Nothing else changed (drivers, startup, loopMIDI) | VERIFIED by before/after inventory |
| No restricted virtual-MIDI or debugging code in the program or installer | VERIFIED (build 4) |
| Code signature | VERIFIED unsigned |
| Windows SmartScreen on a downloaded copy | NOT TESTED |

## B. Launch and screens
| Check | Result |
|---|---|
| Ten screens, device list, route creation, filter, mapping, monitor, recorder save/load/playback | VERIFIED (build 1) |
| Window resizing (minimum size held), maximise, keyboard navigation | VERIFIED (build 1) |
| New design, logo, version number, update log, saved settings carried over | VERIFIED (build 4) |
| PC sound switch mutes and restores the Windows synth route | VERIFIED (build 4, state in saved settings; you have not reported listening) |
| Corner slider previews while dragging and saves on release | VERIFIED (build 4, real mouse) |
| All screens in both themes | VERIFIED in a preview with sample data only; in the installed build only Dashboard, Settings and the update log were looked at |
| Live keyboard with the ST-50 | NOT TESTED (build 4) |
| Other display scaling, screen reader, high contrast | NOT TESTED |
| Errors in the app log | None besides device messages; errors inside the web view: UNKNOWN |

## C. Tray and background
| Check | Result |
|---|---|
| Minimise, close to tray, one-time notice, routing while hidden | VERIFIED (build 1) |
| Tray menu by real mouse: Open, Pause, Resume, Panic, Exit | VERIFIED (build 1) |
| Exit releases the keyboard; second launch shows the one running copy | VERIFIED (build 1) |
| Close to tray | VERIFIED (build 4) |
| **"PC sound" item in the tray menu** | **NOT TESTED** |

## D. Start at sign-in
| Check | Result |
|---|---|
| Build 1, enabled while running as administrator | **FAILED**: registered for all users; the normal app could not switch it off. Fixed in build 2 |
| Per-user registration; enable and disable from both kinds of app | VERIFIED (build 2) |
| The startup command starts hidden, single copy | VERIFIED (build 1) |
| After a real sign-out or restart | NOT TESTED |
| Current state | VERIFIED off, no startup entries |

## E. Physical keyboard (ST-50)
All VERIFIED with build 1: input and output listed; 93 notes in a 283-second take, each with a matching release;
velocities 3–108; channel 1; sustain pedal and pitch bend; 14,695 messages received and sent, none lost; Panic released
a held note; switching the keyboard off and on recovered by itself. Cable unplugging: NOT TESTED. Playing into build 4:
NOT TESTED.

## F–I. Your applications (through your loopMIDI ports)
MIDI Hub did **not** create these ports; loopMIDI did. MIDI Hub cannot create system-wide ports.

| App | Result (what you reported) |
|---|---|
| F. Piano Logger | VERIFIED "All correct" (build 1). Used 62 % of the processor during fast playing and caused lag |
| G. Music Lab | VERIFIED "all perfect" (build 1). Ordering and duplicates were not measured separately |
| H. BTRP into Roblox | VERIFIED "works perfectly" (build 1), with lag during fast playing |
| I. Browser piano in Chrome | VERIFIED "yes all works together" (build 1), with lag during fast playing. Page name UNKNOWN; browser sending MIDI back and other browsers NOT TESTED |

All four with build 4: NOT TESTED.

## J. Performance
| State | MIDI Hub processor use (share of one core) | Private memory, all 7 processes |
|---|---|---|
| Build 1, hidden, keyboard routed | 0.92 % | 151 MB (main program 11 MB) |
| Build 1, window open | 2.89 % | 152 MB |
| **Build 4, hidden** | **0.72 %** | **176 MB** (main 12.5 MB) |
| **Build 4, window open, nobody playing** | **1.29 %** | **181 MB** (main 12.6 MB) |
| Build 4, Dashboard open while playing | NOT TESTED | NOT TESTED |
| Graphics processor use | NOT TESTED | |

Memory is about 25–30 MB higher than build 1; the cause is UNKNOWN (one measurement each). Almost all of it is the
Windows web view that draws the interface. The processor targets for the new design (under 1 % hidden) were met when
hidden; the target while playing has not been measured.

Lag during fast playing (delay inside MIDI Hub):

| Run | What was running | Median | 99 % under | Processor | You felt |
|---|---|---|---|---|---|
| A (build 1) | All routes incl. Piano Logger | 133 ms | 446 ms | 100 % | lag |
| B (build 1) | Piano Logger route muted | 0.21 ms | 26 ms | 30–82 % | smooth |
| C (build 1) | Muted; browser + Music Lab | 0.30 ms | 33 ms | 36–65 % | smooth |
| D (build 1) | Roblox + BTRP + others, Logger muted | 100 ms | 768 ms | 100 % | lag |
| D again (build 2) | Same apps, higher priority | 0.28 ms | 5.9 ms | 78–97 % | **"Same"** |

**The lag is not fixed.** It appears when this two-core PC is full, mainly from Piano Logger or Roblox. The two D runs
had different load, so their numbers cannot be compared; one output queue reached 2,035 of 2,048 in the second, with
nothing lost.

## K. Sleep and reconnection
| Check | Result |
|---|---|
| Sleep and wake, build 2 | **FAILED**: keyboard not reopened until Refresh. Fixed in build 3 |
| Sleep and wake, build 3 | VERIFIED: you heard notes without touching anything |
| Sleep and wake, build 4 | NOT TESTED (same fix included) |
| New loopMIDI ports appearing while running | VERIFIED (build 1) |
| Output port removed and returned, restart notice, feedback-loop breaker, profile switching, import and backup restore in the installed app | NOT TESTED (earlier automated and real-port tests only) |

## L. Uninstall
| Check | Result |
|---|---|
| Silent uninstall removes program, shortcuts and uninstall entry; no process left | VERIFIED (twice) |
| Settings kept unchanged | VERIFIED |
| Left behind | Settings folder, web view data folder, and the registry key `HKCU\Software\MIDI Hub` |
| "Delete application data" option; removal of an enabled startup entry | NOT TESTED |

## M. Remaining defects and limitations
1. Lag when the PC is full (see J).
2. No virtual ports of its own: loopMIDI is still required (BLOCKED on a driver licence).
3. Unsigned; project licence not chosen (BLOCKED on your decision).
4. On the default window size with five routes, the live keyboard is below the visible area.
5. Keyboard timing messages are forwarded to every app unless a route filter blocks "Real-Time".
6. Disabling start at sign-in leaves a harmless Windows flag until uninstall.
7. Windows may need MIDI Hub restarted after devices change; Windows MIDI Services is only detected.
8. A keyboard unavailable for more than about a minute after waking still needs Refresh.

## Mistakes made during testing
- An automated click meant for MIDI Hub's tray menu closed your **KeyClick Tracker**. You reopened it.
- For the first part of testing MIDI Hub ran as administrator, because the testing shell was.
- Early mouse clicks were right-clicks (your buttons are swapped), and one question was asked before the window had
  actually minimised; both were repeated.
- A test route played piano sound through your speakers without that being made clear.

## N. Release readiness
**Not ready to publish.** Needed first: code signing and a licence; the NOT TESTED rows above on build 4; a clean-PC and
Windows 11 test; a decision on lag; and clear wording that loopMIDI is required for virtual ports.

## Your settings now
Muted by you or as found: Windows synth, Music Lab, Chrome. Active: Piano Logger, Roblox. Start at sign-in off. Two
settings backups are in `%APPDATA%\com.midihub.desktop\` (`config.pre-reinstall-2026-11-29.json`,
`config.pre-redesign-2026-11-30.json`).
