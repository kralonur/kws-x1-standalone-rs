This update improves SCP and FCP detection on USB-A chargers. If a charger briefly cuts power during a Full Scan, the meter can now identify both protocols after restarting without automatically requesting a higher voltage.

[Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.1/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.1/docs/meter-guide.md)

> **Before updating**
>
> Back up the CHARGE LOG drive and use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. The charging log format and storage area are unchanged from v0.14.0 through v0.16.0. Updating from v0.13.x or earlier can overwrite older logs.

## Highlights

- **USB-A Full Scan:** the meter waits for you to release **OK** before testing, so the initial button hold no longer blocks recovery if power drops.
- **Charger diagnostics:** the Charger page and saved snapshots show where a scan stopped and whether identification ran after the restart.
- **SCP controls:** the meter explains why it sometimes shows voltage and current ratings without offering adjustment.
- **USB Power Delivery:** a second **OK** hold no longer replaces a scan waiting for a restart.

## What's changed

### USB-A scans and power interruptions

Some chargers briefly switch off their output as the meter starts Quick Charge detection. The meter previously returned to Overview, leaving no indication of which test was interrupted. It now returns to **Charger** and shows `SCAN INTERRUPTED`.

> **Disconnect the load before a Full Scan.** The scan can request up to 20 V. Hold **OK** on Charger until `RELEASE OK TO START` appears, then release it.

- If power drops at `QC DIVIDER` or `QC HANDSHAKE`, the meter waits for a stable 5 V supply and idle data lines. It can then check SCP and FCP once, without changing the output voltage.
- Leave the buttons untouched until the results appear. A button held at startup prevents recovery. Pressing any button during identification, including the snapshot shortcut, cancels it.
- Quick Charge and Samsung AFC voltage tests do not resume automatically. The meter cannot tell a brief power cut from a connection to a different charger. Hold and release **OK** again on the same port to run a new Full Scan.
- If a standalone SCP or FCP test loses power, the meter returns to that tab and can retry identification once. It never restores an output request.

@venustrg [recorded a power drop lasting about 120 ms](https://github.com/kralonur/kws-x1-standalone-rs/issues/85#issuecomment-8175389207). Their [follow-up snapshots](https://github.com/kralonur/kws-x1-standalone-rs/issues/85#issuecomment-8190237573) showed SCP at 40 W and FCP at 24 W after the restart. A second scan verified Quick Charge 2.0 and 3.0 and AFC at 9 V and 12 V.

Related: [#85](https://github.com/kralonur/kws-x1-standalone-rs/issues/85) · [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)

### SCP and FCP

- The meter now uses the charger's first valid reply to start reading its capabilities. It retries discovery and register reads separately.
- A silent retry no longer hides the original read error. The Charger page and saved snapshots show the register address and the stage that failed.
- The SCP page now explains `READ ONLY` results. A short **OK** press no longer starts another test. Hold **OK** to rescan.

| Message | Meaning |
| --- | --- |
| `STEPS MISSING` | The voltage or current increment is missing. The `STEP` row shows `NACK` for a rejected read and `0x00` or `0x80` for a zero increment. |
| `POWER MISSING` | The charger did not report its maximum power. |
| `RATINGS MISSING` | The meter identified the charger but could not read its ratings. |
| `NO SAFE SETPOINT` | The meter could not find an output setting within the allowed limits. |

Related: [#85](https://github.com/kralonur/kws-x1-standalone-rs/issues/85) · [#86](https://github.com/kralonur/kws-x1-standalone-rs/pull/86) · [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)

### Quick Charge

- Full Scan now checks both data lines before starting the handshake and verifies that the supply is still at 5 V before testing higher voltages.
- `ENTRY NOT VERIFIED` means the meter could not confirm the handshake. It no longer labels the port as unable to charge.
- `0.2V STEPS NOT VERIFIED` means the meter did not measure the expected voltage change. It does not rule out Quick Charge 3.0 support.

Related: [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)

### USB Power Delivery and 5 A cable testing

- On a quiet USB-A port, Charger now shows `NO PD SESSION` instead of `PD STOPPED, ERROR 0002` when no PD session started. The PD Session page retains the diagnostic code.
- While a Full Scan or 5 A cable test is waiting for a restart, the trigger tabs show `SCAN PENDING`. You can still scroll and save snapshots without replacing the pending test.

Related: [#88](https://github.com/kralonur/kws-x1-standalone-rs/pull/88) · [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)

### Snapshots and documentation

- The [Web Viewer](https://kralonur.github.io/kws-x1-standalone-rs/) shows the new diagnostics in saved snapshots. Older snapshots remain readable.
- The [setup guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.1/README.md#try-the-viewer-without-a-meter) now walks through a sample 5 V to 9 V negotiation and explains how to record and export your own sessions.

Related: [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90) · [#91](https://github.com/kralonur/kws-x1-standalone-rs/pull/91)

## Firmware memory usage

The v0.16.1 test build used **11,168 more bytes of flash** than v0.16.0. Charging log capacity is unchanged.

| Resource | [v0.16.0](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/52036020342) | [v0.16.1 test build](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/52583714129) | Difference |
| --- | ---: | ---: | ---: |
| Main flash | 199,016 B | 209,456 B | +10,440 B |
| Upper flash | 117,420 B | 118,148 B | +728 B |
| **Total installed firmware** | **316,436 B** | **327,604 B** | **+11,168 B** |

<details>
<summary><strong>Validation and testing</strong></summary>

- 195 automated tests passed on the v0.16.1 test build.
- Formatting, strict Clippy checks, firmware compilation, packaging, image audit and flasher dry run passed.
- The firmware and both license files matched the test build's SHA-256 checksums. A local rebuild of the same source revision produced an identical firmware image.
- In 5,310 simulated scan starts, the meter waited for **OK** to be released before driving the data lines.
- The physical charger tests in [#85](https://github.com/kralonur/kws-x1-standalone-rs/issues/85) confirmed scan recovery on an earlier experimental build. The v0.16.1 checks above were offline.

[View firmware checks](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/52583714129)

</details>

<details>
<summary><strong>Merged pull requests (6)</strong></summary>

| PR | Description |
| --- | --- |
| [#86](https://github.com/kralonur/kws-x1-standalone-rs/pull/86) | Separate SCP and FCP discovery from register retries |
| [#87](https://github.com/kralonur/kws-x1-standalone-rs/pull/87) | Archive published release notes and sync corrections |
| [#88](https://github.com/kralonur/kws-x1-standalone-rs/pull/88) | Distinguish a quiet port from a failed USB PD session |
| [#89](https://github.com/kralonur/kws-x1-standalone-rs/pull/89) | Check release notes before publishing firmware or flasher updates |
| [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90) | Recover interrupted USB-A scans and protect pending USB PD and cable tests |
| [#91](https://github.com/kralonur/kws-x1-standalone-rs/pull/91) | Update the setup guide, charging log instructions and Web Viewer walkthrough |

</details>

**Full changelog:** [v0.16.0 → v0.16.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.16.0...firmware-v0.16.1)
