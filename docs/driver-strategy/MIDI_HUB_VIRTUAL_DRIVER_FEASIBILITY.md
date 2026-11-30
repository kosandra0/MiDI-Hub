# Virtual MIDI ports for MIDI Hub: feasibility study (30 November 2026)

**Bottom line.** On Windows 10 (this PC) there is no supported way for MIDI Hub to create system-wide MIDI ports
without a driver that someone else licenses or that MIDI Hub writes and signs. Keep requiring loopMIDI there. On
Windows 11 25H2 and later, add a Windows MIDI Services backend once Microsoft's API is final.

Nothing in this study was built or tested. No driver, INF or registry change was made.

## Five things that are not the same
| Kind | What other programs see | MIDI Hub today |
|---|---|---|
| 1. Internal bus | Nothing; it exists inside MIDI Hub | Implemented |
| 2. User-mode virtual endpoint from a third-party driver | Normal MIDI ports, while the creating program runs | Local evaluation build only (teVirtualMIDI) |
| 3. Windows MIDI Services virtual device | An endpoint hosted by an app, gone when the app disconnects | Not implemented |
| 4. Windows MIDI Services loopback pair | A configured, app-independent endpoint pair | Not implemented (not creatable by MIDI Hub today) |
| 5. Own kernel-mode driver | Whatever the driver registers, including classic WinMM ports | Does not exist |

## Windows MIDI Services (official pages)
Sources, all fetched 30 November 2026; the documentation pages show no publication date:
[overview](https://microsoft.github.io/MIDI/overview/),
[virtual device](https://microsoft.github.io/MIDI/kb/virtual-device-app/),
[loopback](https://microsoft.github.io/MIDI/kb/virtual-loopback/),
[backwards compatibility](https://microsoft.github.io/MIDI/kb/api-back-compat/),
[releases](https://github.com/microsoft/MIDI/releases) (read only in part).

- **Supported Windows:** release notes for previews 13 and 14 state it "works only on Windows 11 25h2 and later"; Windows
  10 "will not work properly and is not supported". No 32-bit systems. Third-party reports of 24H2 support conflict
  with this and were not relied on.
- **Status:** every release read is labelled a pre-release "in-box preview"; preview 11 is stated to be the API to
  build against. Whether the planned general availability in late November 2026 happened is **unverified**.
- **Virtual device:** only apps using the new SDK can create and host one. Its lifetime follows that app's connection.
  Microsoft's table lists classic WinMM and WinRT MIDI 1.0 programs as able to *use* it but not host it; for WinMM it
  notes "challenges around port numbers" and that ports are "optionally available".
- **Loopback pair:** configured through Microsoft's MIDI Settings app (direct editing of the configuration file is not
  supported), not tied to any app's lifetime, usable by WinMM and WinRT MIDI 1.0 programs, creatable only through the
  new API. It mutes itself on feedback on supported versions.
- **Redistribution of the SDK runtime and language bindings:** the pages read do not say. Check the preview 11 notes and
  the licence before writing code. Whether a Rust binding exists: unknown.
- **Browsers (Web MIDI):** none of the pages mention them. Chrome and Edge on Windows use Windows MIDI APIs, so
  visibility is plausible but **untested**; verify on real 25H2 hardware.

## teVirtualMIDI
From the [vendor's SDK page](https://www.tobias-erichsen.de/?p=343) (copyright 2010–2022): the SDK needs a driver
already installed by loopMIDI or rtpMIDI; it is not freeware; "Software linking to this SDK MAY NOT BE DISTRIBUTED in
any way without prior clearance"; an MSI module for bundling the driver exists for licensees.

## A MIDI Hub driver
From search results summarising Microsoft Learn (current English pages **not** verified): kernel-mode drivers must be
signed through the Windows Hardware Dev Center (attestation or HLK), which requires an EV code-signing certificate and
a business-style registration. Engineering work would include a kernel streaming or MIDI Services transport driver,
PnP and power handling, multi-client behaviour, an installer with elevation and rollback, Driver Verifier and
Secure Boot testing, and long-term maintenance for each Windows release. A defect can crash the PC. INFERRED effort:
months for one experienced driver developer; not estimated further.

## Comparison
| | A. Licensed third-party driver | B. Own driver | C. Windows MIDI Services | D. Backend selection (A + C) |
|---|---|---|---|---|
| Windows 10 | Yes | Possible | **No** | Yes through A |
| Windows 11 before 25H2 | Yes | Possible | No (per Microsoft's notes) | Yes through A |
| Windows 11 25H2+ | Expected, untested here | Possible | Yes | Yes |
| Classic WinMM programs | Yes | If written for it | Yes as users (port-number caveats for virtual devices) | Yes |
| Browser Web MIDI | Works today through loopMIDI ports (owner observed) | Expected | Untested | Mixed |
| Creating ports from MIDI Hub | Yes (engine-level tests) | Yes | Virtual devices yes; loopback via new API | Yes |
| Signing and install | Vendor's signed driver; vendor MSI with elevation | EV certificate, Microsoft signing, elevation | In-box service; SDK runtime packaging to be checked | Both |
| Ports survive MIDI Hub closing | No | Possible | Loopback yes, virtual device no | Mixed |
| Distribution | **Needs written clearance, likely a fee** | Own rights | Microsoft's terms (to be read) | Both |
| Maintenance | Low | Very high | Medium (new API) | Medium |

## Recommendation
1. **Now:** keep the public build honest: it routes between existing ports and requires loopMIDI for new ones.
2. **Owner decision:** ask Tobias Erichsen for distribution terms (A). This is the only route that covers Windows 10.
3. **For your own PC only:** the existing local build can create ports using the driver loopMIDI installed. It has not
   been run inside the app and must not be shared; read the vendor's terms first.
4. **Next engineering step:** on a Windows 11 25H2 machine, prototype a Windows MIDI Services backend behind the
   existing provider interface, and test WinMM and browser visibility before claiming anything.
5. **Do not** start a kernel driver without a decision to fund signing and long-term maintenance.

## Still to verify
General availability date and builds · SDK redistribution terms and bindings · WinMM naming and numbering of virtual
devices · Web MIDI visibility · loopback behaviour with MIDI Hub's feedback breaker · current Microsoft signing rules
· current teVirtualMIDI terms and price.
