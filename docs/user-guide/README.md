# MIDI Hub user guide

## Directions
MIDI Hub describes everything from its own side. A **source** is something MIDI Hub receives from; a **destination** is
something it sends to. A virtual port called "X" appears to other programs as both a MIDI input and a MIDI output: what
they send to X arrives at MIDI Hub, and what MIDI Hub sends to X arrives at their input.

## First route
1. Connect your keyboard.
2. If another program should receive it, create a port (in loopMIDI, or on Virtual Ports in a build with a provider).
3. Routing → New route → keyboard as source, port as destination → Save.
4. In the other program choose that port as its MIDI input.

## Dashboard
- **PC sound** mutes or restores every route into the Windows synth (also in the tray menu). If no route uses it, press
  **Set up PC sound** and save the route. It does not affect sound made by other programs.
- **Patch bay** shows each source and its destinations; mute one from there. A cable turns amber while its source plays.
- **Live keys** shows what is being played, from C2 to C7.
- **Update log** at the bottom of the sidebar lists what changed in this version.

## Screens
- **Routing** – create, mute, duplicate, delete (with undo). Missing devices show as Unresolved; pick a replacement
  explicitly.
- **Mapping / Filters** – edit rules, check the preview, then Save route. Rules run top to bottom. The first matching
  filter rule decides.
- **Monitor** – tick an input to listen even without a route.
- **Processing** – Panic, recorder, test messages.
- **Profiles** – switch, export, import (preview first; imported loops arrive disabled).
- **Diagnostics** – capabilities, counters, errors, and a report you can read before saving.

Closing the window keeps routing (default). **Exit** in the tray menu or Settings stops it. Ctrl+K opens commands.

## Browser pianos (Web MIDI)
The browser must support Web MIDI, the page must be HTTPS or localhost, and you must grant permission. After creating or
renaming a port, restart the browser if it does not list it. MIDI Hub cannot override browser policy.

## Exporting a MIDI file
**Processing → Recorder**: choose **Type 0** (one track) or **Type 1** (one track per input), then **Export MIDI
file…**. The file plays at 120 BPM with your recorded timing. Clock and similar messages are not included. Saving the
recording in MIDI Hub's own format is separate and unchanged.

## Finding a slow output
**Diagnostics → Where the time goes** lists each output. A long queue wait together with slow driver calls points to
that output or the program reading it. A long wait for the router with quick outputs means the PC is busy.

## Troubleshooting
| Symptom | Try |
|---|---|
| Program does not list a new port | Restart that program. |
| MIDI Hub shows "Restart needed" | Windows did not update its device list. Press **Restart MIDI Hub**. |
| "Open failed … not enough memory" | Another program is using the device (for example MIDI-OX). Close it, then Refresh. |
| "Open failed" / device busy | Close other programs using the device, then Refresh. |
| Route "Breaker tripped" | Look for a loop (an app echoing back), fix it, press Reset breaker. |
| Stuck note | Panic. |
| Notes lag while playing fast | Close or mute the busiest app; add a filter that blocks Real-Time messages. |
| No sound after the PC wakes | Wait a minute, then press Refresh on Virtual Ports. |
| Route "Unresolved" | Reconnect the device or choose a replacement on Routing. |

## FAQ
**Why can't I create ports?** See [decision 0002](../decisions/0002-virtual-endpoint-provider.md).
**Does it send data anywhere?** No. There is no network use, account or telemetry.
