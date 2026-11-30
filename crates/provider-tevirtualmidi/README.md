# teVirtualMIDI provider (optional, licence-gated)

Adapter for Tobias Erichsen's virtualMIDI interface. **It is not part of the default or any public MIDI Hub build.**

- Nothing from the vendor is stored in this repository: no SDK, header, import library, DLL or driver.
- At run time it loads `teVirtualMIDI.dll` from `System32`, which exists only if the user installed the vendor's
  software (for example loopMIDI).
- The vendor states that software linking to the SDK may not be distributed without prior written clearance, and
  allows evaluation use with a pre-installed loopMIDI or rtpMIDI. Do not distribute a binary built with the
  `tevirtualmidi` feature until that clearance exists and is recorded in
  `docs/decisions/0002-virtual-endpoint-provider.md`.

Local evaluation build:

```
npm run tauri build -- --features tevirtualmidi --no-bundle
cargo test -p midi-hub-provider-tevirtualmidi -- --ignored --test-threads=1
```
