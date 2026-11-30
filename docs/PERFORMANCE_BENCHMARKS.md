# Performance benchmarks (30 November 2026)

Machine: Intel Pentium G3240 (2 cores), 8 GB RAM, Windows 10 22H2, with other programs of the owner running (one
unrelated build ran at the start; measurements waited for it). One run per scenario unless stated, so treat small
differences as noise: the same binary varied between about 30 and 90 µs median from run to run.

## How to reproduce
```
npm run bench -- ABCDEFGHIJKLMNOPQ     # engine, in-memory backend only
npm run visual -- memory               # interface memory in headless Edge, sample data
```
The benchmark opens no Windows MIDI device. Latency is measured outside the engine, from handing a message in until the
in-memory output is asked to send it, so it **excludes real drivers, loopMIDI and receiving programs**. "Before" is the
Build 4 engine (plus only the hook that sets thread priority).

## Scenarios, before and after
Latency in µs.

| Scenario | Before p50 / p99 / max | After p50 / p99 / max | Lost |
|---|---|---|---|
| A idle, 5 routes, 10 s | CPU 0 ms; 2.5 MB private | CPU 0 ms; 1.6 MB private | — |
| B 1→1, 500/s | 46 / 176 / 9,877 | 109 / 357 / 4,516 | 0 |
| C 1→3, 500/s | 49 / 433 / 4,607 | 110 / 318 / 3,411 | 0 |
| D 1→5, 500/s | 47 / 210 / 1,660 | 123 / 306 / 2,667 | 0 |
| E 4 inputs→4 outputs, 250/s each | 38 / 165 / 1,682 | 105 / 424 / 6,155 | 0 |
| F notes 1→3, 2,000/s | 35 / 275 / 15,798 | 102 / 332 / 3,543 | 0 |
| G controllers 1→3, 2,000/s | 35 / 222 / 41,149 | 103 / 386 / 9,404 | 0 |
| H clock and sensing 1→5, 500/s | 43 / 276 / 20,383 | 118 / 359 / 3,150 | 0 |
| I SysEx 64 B–64 KB, 50 each | median 14–222 | median 112–544 | 0 |
| J burst 1,000 → 5 | 70 / 502 / 630 | 72 / 1,478 / 1,657 | 0 |
| K burst 10,000 → 5 | 63 / 6,249 / 6,935 | 81 / 7,552 / 8,301 | 0 |
| L 5 mapped and filtered routes, 500/s | 69 / 606 / 20,022 | 132 / 512 / 4,028 | 0 |
| N one output 5 ms slow, 500/s | others: 68 / 279 | others: 118 / 390 | slow output only (about 500) |
| O Panic with a 50 ms output stuck | **Panic call 1,654 ms** | **Panic call 1 ms** | stuck output only |

The single final run above reads higher at p50 than the single baseline run. To check, B, D, E and F were run **six
times each, alternating old and new**:

| Scenario | Build | p50 µs, median (range) | p95 | p99 | Engine CPU ms (8 s) |
|---|---|---|---|---|---|
| B | before | 79 (30–90) | 175 | 309 | 78 |
| B | after | 78 (29–89) | 191 | 372 | 109 |
| D | before | 81 (35–86) | 184 | 343 | 94 |
| D | after | 88 (79–94) | 189 | 363 | 133 |
| E | before | 70 (61–76) | 179 | 293 | 109 |
| E | after | 79 (72–82) | 187 | 314 | 125 |
| F | before | 72 (60–76) | 166 | 273 | 235 |
| F | after | 69 (28–72) | 168 | 255 | 227 |

**Reading:** routing latency is unchanged or up to about 10 µs higher; the new timing records cost about 0.4–0.5 % of
one core at 500 messages a second. Nothing was made faster in ordinary traffic, and nothing needed to be: the engine
delivers in well under a millisecond. The real gain is isolation (scenario O).

The "after" benchmark binary was built before the later PC sound and Note Off pairing changes. Pairing runs only for
routes with a velocity-limited mapping rule and was **not** benchmarked.

## Where the time goes (after, p99 µs)
Ingress wait 95–373; routing one message 25–103; loop protection 1–15; filters and mappings 1–6; output queue wait
24–247 and driver call under 1 for healthy outputs. SysEx and burst figures include queueing.

## Thread priority, 500/s to 5 outputs with 2 busy threads
| Priority | Before p50 / p99 | After p50 / p99 |
|---|---|---|
| Normal | 11,514 / 47,289 | 6,215 / 40,386 (earlier run 17,716 / 56,103) |
| Above normal | 59 / 318 | 76 / 421 |
| Highest (default) | 63 / 264 | 70 / 254 |

Raised priority matters a great deal on a saturated processor; above normal and highest are equivalent here. **Default
left at highest:** no clear gain from changing it, and no harm was seen (the forwarding threads sleep unless a message
arrives). Starvation of other programs by a flooding input was not measured.

## Congestion
A slow output fills its own queue (2,048) and then drops its newest messages, counted; other outputs are unaffected.
A full queue behind a 5 ms driver is about 12 s of delay on **that** output. That bound is a design choice that
deserves review: a shorter or time-based limit would drop sooner instead of playing very late.

## Status snapshots (what the window asks every second)
Median call about 0.3 ms before and 0.4–0.9 ms after (more series are reported); percentile work now happens on the
caller's thread instead of the routing thread. Routing p99 with 10 snapshots a second: 198–327 µs before, 160–257 µs
after.

## Memory
| What | Value | How measured |
|---|---|---|
| Rust engine alone | 1.6–11 MB private | benchmark process (more with traffic and rings) |
| Installed Build 4, idle in tray, main process | 7.6 MB private, 31 MB working set | read-only, 34 s, 0 % CPU |
| Its six web view processes | 151.2 MB private | same: renderer 48.0, GPU 47.6, browser 35.0, network 10.6, storage 7.4, crash handler 2.7 |
| Installed Build 4 total | **158.9 MB private**, 287.7 MB working set (shared pages counted per process) | same |
| Interface script memory, headless | 5–8 MB; level across 7 visits to every screen and 30 dialogs | `visual -- memory` |
| Interface DOM | 390 elements; Monitor open 2,017, released on leaving | same |
| Timers and event listeners | none accumulate; none run while hidden | same |
| Engine requests, Dashboard shown / Settings / hidden | about 13 / 1 / 0 per second | same |

Earlier readings of Build 4 were 176 MB (hidden, just after use) and Build 1 151 MB. After idling it reads 158.9 MB, so
most of the reported increase was temporary; the remaining few MB are unexplained. Almost all memory is the Windows web
view. **No memory change was made.** Options for later, each needing measurement on the real app: ask WebView2 for its
low memory target while hidden; turn off GPU rendering (trades about 48 MB for processor time).

## Not measured
The candidate running on this PC (not installed or started), real drivers and loopMIDI, receiving applications,
graphics processor use, CPU while playing with the Dashboard open, a long soak.
