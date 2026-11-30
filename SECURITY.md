# Security and privacy

- Local only: no network listeners or requests, accounts or telemetry.
- Runs as the current user; never needs elevation to run.
- The web view has a strict content security policy and only window and event permissions. File paths come from native
  dialogs opened by Rust.
- Imported profiles and recordings are size-limited and validated; they cannot run commands or install anything.
- Logs and diagnostic reports contain no MIDI message contents; the account name and profile path are replaced.
- The optional provider loads its DLL from `System32` only.
- Releases are currently unsigned. Verify the published SHA-256 before installing.

Report vulnerabilities privately to the maintainer.
