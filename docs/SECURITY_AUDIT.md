# Security and dependency audit (30 November 2026, updated after the three-hour sprint)

Scope: source inspection by the same author who wrote the code, plus `cargo audit` and `npm audit`. This is not an
independent review, penetration test or fuzzing campaign.

## Dependency advisories
`cargo audit` (1,590 advisories loaded, 490 locked crates): 0 vulnerabilities, 6 warnings. Each was checked with
`cargo tree --offline --target x86_64-pc-windows-msvc -e normal,build -i <crate>`, which printed nothing for all six:
**none is part of the Windows build.**

| ID | Crate | Kind | In the Windows build | Action |
|---|---|---|---|---|
| RUSTSEC-2026-0543 | chrono 0.4.45 | unmaintained | No | None |
| RUSTSEC-2024-0370 | proc-macro-error 1.0.4 | unmaintained | No | None |
| RUSTSEC-2026-0371 | zbus_names 4.3.5 | unmaintained | No | None |
| RUSTSEC-2026-0370 | zvariant 5.15.1 | unmaintained | No | None |
| RUSTSEC-2026-0372 | zvariant_derive 5.15.1 | unmaintained | No | None |
| RUSTSEC-2024-0429 | glib 0.18.5 | unsound iterator | No (Linux GTK) | None; revisit if Linux is ever targeted |

`npm audit` and `npm audit --omit=dev`: 0 vulnerabilities. Runtime packages: `@tauri-apps/api` 2.12.5, `react` and
`react-dom` 19.3.1. Newer major versions of some development tools exist; not upgraded (no advisory, compatibility
risk). No runtime dependency was changed in either session; development-only additions are Windows API features for the
benchmark and `midly` for the export tests.

## Review findings
| Area | Observation | State |
|---|---|---|
| `unsafe` Rust | In `backend/winmm.rs`, `backend/windows.rs`, two priority/test lines, and the optional provider. The sites found without an explanation (input callback, one transmute, the provider's function types) were commented | No defect found |
| Input callback bounds | Short messages are cut to the length for their status; SysEx copy is clamped to the 4,096-byte buffer; buffer index comes from the header the app set | OK |
| Driver buffer lifetime | Memory is leaked rather than freed if a close or unprepare fails | Deliberate |
| Release queue | Releases and Panic are accepted past 2,048 so notes are not stranded; **now capped** at 65,536 per output (test: hung driver) | Fixed |
| Recorder memory | Was limited by event count only: 200,000 SysEx messages of up to 1 MB could exhaust memory and save a file too large to load. **Now** also limited to an estimated 32 MB saved size (test) | Fixed |
| Test messages from the interface | Accepted any SysEx length; **now** limited by the SysEx setting (test) | Fixed |
| MIDI file export | Output limited to 32 MB, track count checked, times validated, written atomically to a path chosen in a native dialog | OK |
| Other queues | Ingress 8,192; ordinary output 2,048; delayed 16,384; note ownership bounded by outputs × channels × notes | OK |
| New note pairing | At most one entry per route, channel and note; cleared on release | OK |
| SysEx parsing | Size limit, timeout, invalid-input counters; parser fuzz-style test | OK |
| Imports | 2 MB profile limit, 32 MB recordings, structural validation, nesting limit (tested with 200,000 levels), loops disabled, new ids; unknown fields kept as inert data; nothing executed | OK |
| File access | The interface cannot name a path; native dialogs open in Rust. Saves are atomic. One temp-file removal | OK |
| Metadata check then read | A file could grow between the size check and the read | Theoretical, local user only |
| Tauri permissions | Event listen/unlisten and basic window controls only | Least privilege |
| Content security policy | `default-src 'self'`; inline styles allowed (React style attributes); no inline or remote script; no `innerHTML` or `eval` in the UI | OK |
| Network | No sockets or URLs opened by the app | OK |
| Processes | Runs only its own executable with `--list-midi` | OK |
| DLL loading | Optional provider loads `teVirtualMIDI.dll` from System32 only. Its signature is not verified | Local build only |
| Elevation | The app does not request it. If a user runs it elevated, startup is still registered per user (fixed earlier) | OK |
| Logs and reports | No message contents; user name and profile path replaced; device and route names remain | OK, previewed before saving |
| Distribution | Binaries and installer unsigned; users cannot verify origin beyond a checksum | **Open** (release blocker) |

## Sprint dependency change
`midly` 0.5.3 added as a **development-only** dependency (independent MIDI file parser for tests; already in the local
package cache; not part of the application). Rerun with it in the lock file at about 06:19: `cargo audit -n` (the
advisory database fetched earlier the same night) ended with the same 6 allowed warnings; `npm audit` found 0.

## Not done
Independent review, long fuzzing of the parser and importer, Miri or sanitizer runs, WebView2 hardening review,
installer privilege testing on another account.
