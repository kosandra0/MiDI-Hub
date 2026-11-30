# 0002 Virtual endpoint provider and licensing gate (2026-11-29)

**Context.** Publishing system-visible ports needs a driver. On Windows 10 there is no in-box API. The build PC has
loopMIDI and the teVirtualMIDI driver 1.3.0.43 installed by the user.

**Decision.**
1. Public builds contain no provider. The UI and diagnostics say ports cannot be created.
2. `crates/provider-tevirtualmidi` is an opt-in Cargo feature for local evaluation. It loads the installed DLL from
   `System32` at run time and ships nothing from the vendor.
3. It must not be distributed until written clearance is obtained.

| Gate item (Appendix E) | State |
|---|---|
| Component and version | teVirtualMIDI driver 1.3.0.43 as installed |
| Copyright holder | Tobias Erichsen |
| Licence / written redistribution permission | **Not obtained** |
| Linking, bundling, unattended install | **Unknown / not permitted by default**; nothing is bundled or installed |
| Attribution | Shown in the provider's status text |
| Signature verification | Not checked by MIDI Hub |
| Windows builds tested | 10.0.19045 only |
| Secure Boot / WDAC | Not recorded |

Vendor terms must be re-read before any change:
https://www.tobias-erichsen.de/software/virtualmidi/virtualmidi-sdk.html (not re-fetched during this build; the summary
above follows the specification's Appendix M).

**Open for the owner:** request distribution clearance, or fund a separate driver project, or ship without port
creation. Until then v1.0.0 cannot claim virtual port creation on any Windows version.
