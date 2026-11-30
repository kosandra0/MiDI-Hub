# MIDI Hub redesign, "patch bay" (design, 2026-11-30)

Status: **approved by the owner on 2026-11-30**, with these additions in their words: "also add smoothening animations and
transitions between menus, must look minimalistic, these must not consume ram,cpu and gpu usage, and then rebuild v1.0.0 and
also add a update logs button and mention the current version fo the app and then change the current logo to
...Logo_Concepts\MIDI_Hub_Dark_03_Keyboard_Fanout.png after this rebuild and ununtall the current and install the latest".

## Additions
- **Motion:** short CSS transitions only (opacity and transform): page change, sidebar highlight, hover, dialogs, toasts,
  cable and key light-up. No animation library, nothing that repeats while idle. The existing animation setting and the
  Windows reduced-motion preference still switch it off (light theme stays still unless set to On).
- **Update log:** a sidebar button "Update log v1.0.0" opens the notes from `CHANGELOG.md`, included at build time.
- **Logo:** the Keyboard Fanout dark concept becomes the app, tray, installer and in-app logo.
- **Delivery:** rebuild 1.0.0, uninstall the current copy keeping settings, install the new one.

## Why
The owner asked for a professional, elegant, modern interface, a way to silence the piano sound MIDI Hub produces on the PC,
and a corner-rounding slider that works. Reference: the owner's BTRP app ("something like this, but not exactly like this,
create something unique").

## Goals
1. One consistent, calm, rounded look on all ten screens, in dark and light themes.
2. A Dashboard that shows at a glance what is routed where and what is being played.
3. A "PC sound" switch on the Dashboard and in the tray menu.
4. A corner-rounding slider that drags smoothly and visibly changes every rounded surface.

## Not goals
- No new routing features, no change to the saved settings format, no change to BTRP, Piano Logger or Music Lab.
- No restructuring of the other eight screens: they get the new look and spacing only.
- No new libraries, web fonts or network requests.

## Would count as failure
Any current function removed or harder to reach; lag made worse; keyboard or screen-reader access lost.

## Approaches considered
| | What | Trade-off |
|---|---|---|
| A | Restyle only | Quick and safe; Routing and Settings still read like forms |
| **B (chosen by the owner)** | Restyle, plus new Dashboard and Routing | Most visible gain where the time is spent |
| C | New layout for every screen | Most distinctive; several times the work and risk |

## Look
Idea: studio patch bay. Signals travel along cables from sources on the left to destinations on the right. The cables are the
one bold element; everything else stays quiet. This differs from BTRP's plum cards.

| Role | Dark | Light |
|---|---|---|
| Background | `#172023` | `#EEF2F1` |
| Panel | `#1F2A2E` | `#FFFFFF` |
| Raised control | `#28353A` | `#E3EAE9` |
| Line | `#35454B` | `#CBD7D6` |
| Text / quiet text | `#E8EEEC` / `#9DB0B0` | `#17262A` / `#526568` |
| Route signal (teal) | `#63D3BE` | `#0F766A` |
| Note activity (amber) | `#F2B35B` | `#955700` (darkened from `#9A5B00`: 4.45:1 on raised) |
| Danger | `#F0847A` | `#A8332B` |

Text contrast must reach 4.5:1; adjust a shade if a pair fails and record it.
Type: the existing font setting (Segoe UI by default); light weight for the large note name; tabular figures for counters.
Corners: three sizes derived from the slider (half, exact, one and a half times) used by controls, panels and the shell.

## Shell
Sidebar with a hand-drawn line icon beside each name (icons only when collapsed, names still read by screen readers).
Slim status bar with state, profile, active routes, issues, Commands and Panic.

## Dashboard
Top to bottom:
1. Status panel: routing state in words, Pause/Resume, Panic, **PC sound** switch.
2. Patch bay: each source with cables to its destinations; each destination shows state and a Mute button. A cable lights
   briefly when its source plays a note and the route is forwarding. Muted, stopped and unresolved cables are dashed and
   labelled in words.
3. Live keys: last note, velocity, held notes, and a 61-key keyboard (C2 to C7) that lights held keys; notes outside that
   range show in the text and as an arrow at the matching end.
4. Compact figures: messages per second, delay inside MIDI Hub, open endpoints. "Needs attention" and the MIDI system list
   remain below. With no routes, the patch bay is replaced by the existing "Create the first route" invitation.

## Routing
Routes grouped by source, each as one row joined to its source by a cable: enable switch, destination, state and detail,
sent / filtered / lost, and Mute, Edit, Duplicate, Panic, Delete. "Reset breaker" and "Use present device" appear as today.
Delay and loop notes stay. The cables replace the separate table and diagram. The route form is restyled, not changed.

## PC sound
- Controls every route in the active profile whose destination is the Microsoft GS Wavetable Synth. Off mutes them, on
  unmutes them (existing mute, which releases held notes and is saved). Shown "on" if any of them is unmuted.
- If no route goes to that synth, the switch is replaced by "Set up PC sound", which opens the route form with the synth
  chosen. Nothing is created without Save.
- Tray menu: a ticked "PC sound" item with the same behaviour; greyed out when there is no such route.
- It does not affect sound made by other programs (browser piano, Music Lab, Roblox).

## Corner slider
First reproduce the fault with a test. Expected fix: the slider keeps its own value and previews it while dragging, and
saves once when released (pointer or keyboard).

## Live activity and performance
- The engine keeps, per source, the held notes, the last note and velocity, and a note counter, updated where messages are
  received, with no extra work per message beyond that. A new read-only command returns it.
- The interface asks for it about 12 times a second, only while the Dashboard is on screen and the window is visible.
  A note shorter than the gap still flashes (the engine reports when each note was last struck).
- The only motion is the cable and key light-up, off when animation is turned off.
- Acceptance on this PC: window hidden, processor use no higher than before (under 1 % of one core with a route idle);
  Dashboard visible during fast playing, all MIDI Hub processes together under 8 % of the whole processor. If that fails,
  lower the rate; if it still fails, add a "Live view" switch that is off by default. Report the measured numbers.

## Checks
Failing tests first for: PC sound (including the no-route case), slider save-on-release, engine note activity (held, short
note, release on device loss and Panic), patch bay states, and every existing screen test still passing. Screenshots of
every screen in both themes, at minimum and maximized size. Building an installer is included; **installing it is asked
separately.**

## Left to the builder
Icon drawings, exact spacing and type sizes, how the patch bay scrolls when there are many routes.
