# 0001 Core architecture decisions (2026-11-29)

| Topic | Decision | Alternatives, consequence | Revisit when |
|---|---|---|---|
| Process model | One Tauri process; engine on its own thread, alive while the window is hidden. | A companion process would isolate UI crashes but needs authenticated IPC. If the process dies, routing stops. | UI crashes are observed to stop routing. |
| Code split | `midi-hub-engine` crate with no UI dependency; provider in its own optional crate. | Spec suggests modules inside `src-tauri`; separate crates test faster and keep licensed code out. | — |
| Backends | WinMM implemented; Windows MIDI Services detected only. | The modern API needs Windows 11 25H2; this build machine is Windows 10. Reported as "no adapter", never ready. | A 25H2 test machine exists. |
| Event queues | Bounded channel from callbacks (8192), one ordering engine thread, one worker and queue (2048) per output. Full queue drops newest and counts it. | Per-input workers would parallelise but complicate merge ordering. | Measured queue overflow in real use. |
| Delays | Per output worker, ordered by due time; cancelled with the route. | No driver timestamp scheduling. | Timestamped backend added. |
| Profile storage | One versioned JSON file, atomic replace, previous valid file kept as backup, unreadable files copied aside. | SQLite not needed. | Queryable history is required. |
| Identity | Hash of device name, manufacturer, product and interface path; duplicates marked ambiguous. | Some drivers give no path; identical devices then stay unresolved. | A better identifier is available. |
| Loops | Graph check by device name (same-named input and output count as one node), explicit acknowledgement, per-route rate breaker, hop limit for internal buses. | Name matching can warn about a harmless keyboard in→out route. | Providers expose real loopback pairing. |
| MIDI representation | MIDI 1.0 byte messages with a semantic view. | UMP is not represented yet; adding it means a second payload type. | MIDI 2.0 work starts. |
| Startup | Tauri autostart plugin (per-user Run key), verified after change; installer removes it. | No service or scheduled task. | — |
| IPC | Tauri commands only; no network listener; file paths come from native dialogs opened in Rust. | — | — |
| Signing | Unsigned. | SmartScreen will warn. | A certificate is obtained. |
