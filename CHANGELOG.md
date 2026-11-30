# Changelog

## 1.0.0 engineering candidate (30 November 2026, overnight; not installed, not released)
- New: export a recording as a Standard MIDI File (type 0, or type 1 with one track per input), at 120 BPM; clock and
  other real-time messages are left out and counted.
- Fixed: when several keys or routes are sent to one note, releasing one no longer silences the others.
- Fixed: a mapping limited to Note On messages could leave a note sounding for ever.
- Fixed: a congested output could drop a note release and leave the note stuck.
- Fixed: recordings with large SysEx data are limited by size, so a saved take can always be loaded again.
- Test messages obey the SysEx size limit; the release queue has an absolute ceiling.
- Diagnostics: current queue, waiting time, failures and a Normal, Elevated, Delayed or Critical state for each output,
  also shown on the Dashboard when an output falls behind.
- Fixed: Panic and note releases no longer freeze all routing while one output is stuck, and Panic skips that output's backlog.
- Fixed: a mapping limited by velocity could leave a note sounding for ever.
- Fixed: the PC sound switch showed "on" when every route into the Windows synth was disabled.
- Dashboard: the live keyboard stays on screen, with a more compact list of routes.
- Diagnostics: time spent in each step and congestion for every output.
- Status updates no longer sort timing samples on the routing thread.

## 1.0.0 (30 November 2026, not publicly released)
- New patch-bay design: line icons, calm graphite and sea-green colours, softer motion between screens.
- Dashboard shows every route as a cable from its source, with a live 61-key keyboard and the last note played.
- PC sound switch on the Dashboard and in the tray menu mutes or restores the Windows synth without touching other routes.
- Routing is now one cabled list with the same controls.
- New application logo, version number in the sidebar and this update log.
- Fixed: the corner rounding slider drags smoothly and applies to every rounded surface.
- Fixed: a keyboard that is not ready after the PC wakes is retried for about a minute.
- Fixed: start at sign-in is registered for your user only, even when the app is run as administrator.
- Fixed: right-click no longer opens the browser menu, and Ctrl+K places the cursor in the search box.
- MIDI forwarding threads run at a higher priority.
- Includes routing, filters, mappings, loop protection, monitor, recorder, profiles, diagnostics, tray and installer.
- Optional, licence-gated virtual port provider for local evaluation (not part of this installer).
