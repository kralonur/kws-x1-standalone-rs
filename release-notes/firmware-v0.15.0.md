Full Scan now tests Samsung AFC at 9 V and 12 V separately. The meter also handles interruptions during USB PD negotiation more reliably, and the hosted Web Viewer lets you explore saved sessions without installing desktop software.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.15.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.15.0/SHA256SUMS) · [Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.15.0/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.15.0/docs/meter-guide.md)

> **Before updating**
>
> Back up the CHARGE LOG drive and use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. The log format and storage area are unchanged from v0.14.0. Updating from v0.13.x or earlier can overwrite older logs.

## Highlights

- **AFC 12 V:** choose 5 V, 9 V or 12 V manually, or use Full Scan to see which voltages the charger actually reaches. #42
- **USB Power Delivery:** updated PD 3.3 handling, clearer charger diagnostics and better recovery when messages overlap. #73
- **Web Viewer:** open a copy of `STORAGE.BIN` or an exported CSV in the [Web Viewer](https://kralonur.github.io/kws-x1-standalone-rs/). Files are processed locally. Try the example session if you don’t have a recording yet.

## What's changed

### Samsung AFC

The manual voltage choices are requests, not a list of confirmed charger capabilities. Full Scan now checks the measured output and reports each result on the Charger page.

| Result | Meaning |
| --- | --- |
| `VERIFIED` | The measured voltage reached the requested range. |
| `NOT VERIFIED` | The meter could not confirm that voltage. |

If 9 V cannot be verified, the scan still tries 12 V once the output returns to 5 V. If the meter cannot verify a return to 5 V, it stops instead of starting PD. Cancelling the test also checks recovery to 5 V.

The 12 V request is based on the [scope capture](https://github.com/kralonur/kws-x1-standalone-rs/issues/41#issuecomment-7619351638) that @p26407853 shared in #41.

Related: #42 · #44

### Quick Charge, SCP and FCP

- **QC 2.0:** a steady 5 V reading alone no longer identifies a Quick Charge session. `IN RANGE` means the voltage already matched without a measured transition. Select the same voltage again to retry. #60
- **QC 3.0:** the meter now checks the measured voltage before reporting that it reached the target. #59
- **SCP and FCP:** detection starts automatically after the meter leaves PD. More consistent sampling helps prevent interruptions during SCP activation and voltage changes. #64 · #66
- **Returning to PD:** the meter waits for the data lines to be released and checks a fresh voltage reading. If the charger does not resume PD, the screen explains when to reconnect. #68

### USB PD and cable diagnostics

- On chargers that advertise a PPS range up to 21 V, the meter can request voltages above 20 V without entering EPR. #58 · #74
- The Charger page refreshes affected readings when the charger sends a PD Alert. The viewer decodes combined Alerts and Revision messages. A `PD 3.x` label avoids claiming an exact revision from a packet header alone. #73
- The meter handles battery requests that interrupt a charger information query and continues reading EPR replies while a new voltage request is queued. This avoids unnecessary resets when switching from 28 V to 20 V. #65 · #75
- Rapid voltage adjustments no longer crowd out confirmation or a pending restart. #54
- The cable and port pages show more of the reported speed, lane and power information. #73

### Settings, logs and export

- The meter verifies a new settings copy before retiring the previous one. It can reuse full settings storage without losing the last saved copy, and blocks restarts if a required save fails. #57 · #67
- USB export now tells you when to move the slider to **OFF/PASS**. @venustrg reported seeing the export screen without a USB drive in #31, and @kemp1k asked about exporting in sink mode in #43. Export still requires passthrough mode. #46
- The log menu explains what must be done before an erase can be confirmed. #61
- Charging Logs, snapshots and USB export are included in every firmware build. Recording still starts **off** on a fresh install. #47

### Firmware and tooling

The meter and viewer share screen rendering code. The firmware uses less space for repeated drawing routines and leaves unused PD diagnostics out of normal builds. The scan now tracks each stage explicitly, and the PD driver uses shared session and controller libraries. Release checks run in parallel and report firmware memory use. #45 · #50 · #51 · #55 · #56 · #71

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 144 tests, built and packaged the firmware, and completed the image audit and flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
3304b62cca04f8241758abbc0b40bc890cdd69b4598f126bce500aa49ace8659
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/50192082945)

</details>

<details>
<summary><strong>Merged pull requests (31)</strong></summary>

| PR | Description |
| --- | --- |
| #42 | Add AFC 12 V and check the measured voltage in Full Scan |
| #44 | Verify recovery to 5 V after cancelling AFC and clear stale QC results |
| #45 | Run firmware checks in parallel and cache build dependencies |
| #46 | Explain how to unblock USB export |
| #47 | Include Charging Logs in every build |
| #48 | Group release notes by pull request label |
| #49 | Run host tests for the firmware, PD stack and viewer in CI |
| #50 | Include flash and packaging sizes in release reports |
| #51 | Reduce the flash used by rendering and PD diagnostics |
| #52 | Split the screen renderers into smaller modules |
| #53 | Separate application tasks and frame rendering from startup |
| #54 | Keep rapid PD adjustments and pending restarts |
| #55 | Share UI rendering and status types |
| #56 | Make the stages of a charger scan explicit |
| #57 | Keep verified settings and block restarts after failed saves |
| #58 | Update the charging library for AFC 12 V and SPR PPS |
| #59 | Check measured voltage before confirming a QC 3.0 target |
| #60 | Distinguish a steady voltage from a successful QC 2.0 transition |
| #61 | Explain when charging logs can be erased |
| #64 | Stabilize SCP activation and voltage changes |
| #65 | Recover from overlapping battery and source queries |
| #66 | Start SCP and FCP detection after leaving PD |
| #67 | Recycle settings storage without losing the last saved copy |
| #68 | Wait for line release and a fresh voltage reading before restarting PD |
| #69 | Separate cable queries from PD recovery and validate decoded messages |
| #70 | Update the hardware abstraction layer |
| #71 | Share PD session and controller code |
| #72 | Adopt usbpd 3.1 and rebalance flash use |
| #73 | Update PD 3.3 handling and charger diagnostics |
| #74 | Prepare v0.15.0 and refresh the guides |
| #75 | Keep receiving EPR replies while a new selection is pending |

</details>

**Full changelog:** [v0.14.0 → v0.15.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.14.0...firmware-v0.15.0)
