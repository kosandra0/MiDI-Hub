# Known limitations

Updated 2026-11-30 (project paused that day) from tests on one Windows 10 22H2 (build 19045) PC. Details: [Phase 2 final report](PHASE2_FINAL_REPORT.md).

## Public build and local build are different

| Capability | Public build (distributable) | Local evaluation build (**do not distribute**) |
|---|---|---|
| Route, filter, map, monitor, record between existing devices | Yes | Yes |
| **Create virtual MIDI ports** | **No** | Yes, through an installed teVirtualMIDI driver |
| Needs loopMIDI (or similar) for virtual ports | **Yes, installed separately by the user** | Needs the driver that loopMIDI or rtpMIDI installs |

**MIDI Hub is not a loopMIDI replacement.** In the public build you must install loopMIDI (or another loopback tool)
yourself to get virtual ports. MIDI Hub does not ship, download or install any driver. Redistribution permission for
teVirtualMIDI has not been obtained.

## Device lists in running programs (Windows behaviour)
- Windows can leave a **running** program with an outdated MIDI device list after devices are removed and added again:
  a returned or new port stays missing until that program restarts, while newly started programs see it. Observed
  repeatedly with software ports; rescanning inside the program does not repair it.
- It is more likely when the list is read while devices are still arriving. MIDI Hub waits for 2.5 s without further
  changes before reading it. This helped markedly but does not eliminate it (see the figures below).
- MIDI Hub removes vanished devices from its own list by asking Device Manager, and when a route's missing device is
  visible to a new process it shows **"Restart needed"** with a restart button.
- It can also happen at start-up if ports are appearing at that moment (for example at sign-in, before loopMIDI has
  finished). Roughly 1–2 of 14 test starts under heavy load saw a partial list.
- **Other programs are affected too**: a DAW, browser or piano app that was already open may need a restart after a
  port is created, renamed or removed.
- Not tested: whether unplugging a physical USB keyboard behaves the same way.

Measured reconnects (software ports removed and returned): with the 2.5 s quiet period, one series resumed without a
restart in 7 of 8 three-port runs and 32 of 32 single-port reconnects; a later series under heavy CPU load also had
runs that needed a restart; on the final code one run of each test resumed (3/3 rounds in the app, 8/8 single port).

## Lag on a busy PC
- On the two-core test PC, fast playing while Piano Logger or Roblox filled the processor produced delays of up to about
  1 second, partly inside MIDI Hub. Raising MIDI Hub's thread priority did not remove the lag the owner heard.
- Muting the busy app's route removed it in the Piano Logger case.
- Keyboard clock and "active sensing" messages (about 40 or more a second from the ST-50) are forwarded to every route
  unless a filter blocks the Real-Time group.

## Newest features are barely tried on hardware
The installed app (30 November) has been seen to reconnect the keyboard and forward notes inside MIDI Hub. Shared-note
handling, MIDI file export, congestion states, PC sound and sleep/resume have not been tried on real devices with it.

## A stuck or slow output
- It fills its own queue (2,048 messages) and then drops its newest messages, counted. Other outputs continue.
- Behind a 5 ms driver a full queue is about 12 seconds of delay on that output. Diagnostics now shows this as
  Delayed or Critical; the drop policy itself is unchanged (see the queue policy below).
- The release of an accepted note, and Panic, are accepted beyond that limit, up to an absolute ceiling of 65,536
  queued messages that only a driver call that never returns could reach.

## Queue policy: decision for the owner
| Option | Behaviour | For | Against |
|---|---|---|---|
| A. Keep (current) | Refuse new messages at 2,048 queued | No message delayed is ever discarded; simple | Can play many seconds late |
| B. Time limit for new notes | Refuse new Note Ons while the oldest waits over e.g. 250 ms; releases still accepted | Bounds lateness; cannot strand notes | Notes are missed sooner; controllers need their own rule |
| C. Discard stale notes | Drop queued Note Ons older than a limit, with their releases | Recovers fastest | Reorders the work of tracking ownership; more complex and riskier |
| D. Per-route setting for A or B | User chooses per destination | Flexible | More settings to explain |

Recommendation: B as an opt-in per route (D), default A, after measuring real outputs with the new diagnostics. Not
implemented.

## Notes shared by several keys
- Keys or routes sent to one output note share it: releases are held until the last one, then one Note Off is sent for
  each key that joined.
- Striking one key again while held does not add a release. A receiver that stacks a voice per Note On could keep one
  sounding in that case (unchanged from before; MIDI 1.0 cannot identify instances).

## MIDI file export
- Fixed 120 BPM, 960 ticks per quarter (events within about 0.26 ms of recorded time). No tempo map, bars or markers.
- Real-time messages (clock, start, stop, sensing, reset) are left out and counted.
- Notes held when recording stopped are ended at the last event.
- Export only; no MIDI file import.

## Interface
- The live keyboard shows notes C2 to C7 and updates about 12 times a second while notes change.
- Memory is about 160 MB when idle, almost all of it the Windows web view.
- "PC sound" covers only routes into the Microsoft GS Wavetable Synth; it cannot silence other programs.

## Sleep and startup
- A device that cannot be opened for more than about a minute after waking needs Refresh.
- Switching off start at sign-in leaves a harmless Windows approval value until uninstall.
- Uninstalling keeps the settings folders and the key `HKCU\Software\MIDI Hub`.

## Safety breaker
- Limits per route per second: 3000 messages; 500 for a route on a loop you acknowledged; 300 byte-identical
  messages. All scale with the flood-limit setting.
- A legitimate source that repeats one identical message more than 300 times a second will be muted; raise the flood
  limit if you need that.
- A slow echo through another program that stays under these limits is not detected.

## Virtual ports (local build)
- Ports exist only while MIDI Hub runs; "persistent" means recreated at start. Renaming removes and recreates.

## Devices
- WinMM may let only one program open a device. Seen here: MIDI-OX held the ST-50 keyboard, and opening it failed with
  Windows error 7 ("not enough memory"), which in this case means **in use**.
- Software ports are identified by name, manufacturer and product; USB devices also by their device path, so moving a
  keyboard to another USB socket may require choosing it again.
- Identical devices that cannot be told apart stay unresolved; MIDI Hub never rebinds a route by name or index.

## Not implemented
Windows MIDI Services adapter (detected only) · MIDI 2.0/UMP · native driver · network and Bluetooth MIDI · driver
signature checks · timestamped sending · route metadata in recordings · port client counts · custom tooltips.

## Behaviour to know
- If Windows ends the process at sign-out before cleanup, a device can keep a held note: use Panic afterwards.
- A removed destination cannot be sent releases. A full queue drops the newest messages and counts them.
- Delayed messages of a stopped route are cancelled.
- A sounding Note On is never mapped to velocity 0. Transposed notes clamp at 0 and 127.
- The monitor samples above its rate limit and keeps only 8 bytes of SysEx.
- Under heavy CPU load, latency rises: bursts of 1000 messages showed 4–22 ms at the 95th–99th percentile.

## Not verified
Windows 11 · a clean PC · SmartScreen on a downloaded copy · a real sign-out or restart · cable unplugging · the "PC
sound" tray item · the redesigned build with the keyboard and the four apps · processor and graphics use while playing ·
custom title bars, screen reader, real Windows scaling (only simulated in a headless browser, as was high contrast) ·
24-hour soak · uninstall with "delete data" · code signing · most of the installed 30 November build outside automated
tests.
