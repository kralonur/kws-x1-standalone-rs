This release improves charger detection and scan recovery, introduces a new USB Power Delivery stack, fixes several issues with 5 A cable testing, and reduces firmware memory usage.

[Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.0/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.0/docs/meter-guide.md)

> **Before updating**
>
> Back up the CHARGE LOG drive and use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. The log format and storage area are unchanged from v0.14.0 and v0.15.0. Updating from v0.13.x or earlier can overwrite older logs.

## Highlights

- Full Scan retries interrupted tests when a charger briefly cuts power during USB PD negotiation.
- Quick Charge no longer mistakes a delayed 9 V response for 12 V support.
- SCP and FCP diagnostics now distinguish a silent charger from an incomplete exchange.
- Two chargers that previously offered only 3 A now offer 5 A during the cable test.
- Installed firmware uses **19,032 fewer bytes of flash** without reducing charging log capacity.

## What's changed

### Charger detection and scan recovery

Some chargers repeatedly cut power while trying to negotiate USB PD before accepting other charging protocols. Previously, each restart could use up a test, making the charger appear to support fewer protocols than it did.

- Quick Charge, SCP, FCP and AFC now wait up to 3 seconds for the charger to become ready, up from 1.5 seconds.
- `CHARGER NOT READY` shows the current attempt. Wait for the next try or press **OK** during Full Scan to skip these tests and continue with USB PD.
- Retry limits prevent repeated power interruptions from keeping a scan running indefinitely.
- If a charger resumes PD communication without dropping power after a reset, Full Scan can continue without reconnecting.
- When a PD reset fails, the Charger page shows which voltage check failed and how to resume the scan.

@venustrg compared scans with the stock firmware and shared logs showing repeated restarts on the SW3518. Their follow-up test confirmed that Quick Charge 2.0 and 3.0 were detected after the retry fix.

Related: [#31](https://github.com/kralonur/kws-x1-standalone-rs/issues/31) · [#78](https://github.com/kralonur/kws-x1-standalone-rs/pull/78)

### Quick Charge

- Fixed a timing issue where the meter could attribute a delayed voltage reading to the next request.
- The meter now checks that the measured voltage rises into the requested range before confirming a fixed voltage.
- Later voltage results remain visible even when the meter cannot verify 9 V.

Related: [#78](https://github.com/kralonur/kws-x1-standalone-rs/pull/78)

### SCP and FCP

- Discovery now allows up to 15 pings instead of three for chargers that respond late.
- The meter rechecks the supply voltage and both data lines before transmitting.
- The Charger page and saved snapshots retain the reason for an inconclusive result across scan restarts.

| Message | Meaning |
| --- | --- |
| `NO PING RESPONSE` | The meter detected no response activity. |
| `FIRST EXCHANGE TIMEOUT` | The meter saw activity, but the first register exchange did not complete. |
| `D+ LOW` / `D+ HIGH` | D+ was outside the permitted voltage range. |
| `D- HIGH` | D− was unexpectedly high. |
| `ADC FAILED` | The meter could not read the data line voltages. |

A timeout alone does not rule out protocol support.

Related: [#78](https://github.com/kralonur/kws-x1-standalone-rs/pull/78)

### USB Power Delivery and 5 A cable testing

The firmware now uses [pd-stack-rs](https://github.com/kralonur/pd-stack-rs) for USB Power Delivery, replacing the previous `usbpd` implementation.

- The meter now identifies the simulated cable’s reply as coming from a cable plug rather than a port. This let two tested chargers offer 5 A instead of 3 A.
- A communication error no longer stops PD for the rest of the cable test.
- **Back** now exits the test even when the charger never establishes a PD contract.
- The meter resets the PD controller at startup and checks plug orientation between messages to avoid missing a connection.
- If PD stops before the first offer, the Charger page now shows an error code instead of `NO OFFER YET`.

@ifwg44 reported that a UGREEN power bank advertised only 3 A in the cable test and compared it with the stock firmware. @tomoca2 shared a [USB PD packet capture](https://github.com/kralonur/kws-x1-standalone-rs/issues/25#issuecomment-6713867954) from an Anker Zolo 140 W that helped identify the missing cable plug bit.

Related: [#25](https://github.com/kralonur/kws-x1-standalone-rs/issues/25) · [#31](https://github.com/kralonur/kws-x1-standalone-rs/issues/31) · [#78](https://github.com/kralonur/kws-x1-standalone-rs/pull/78) · [#80](https://github.com/kralonur/kws-x1-standalone-rs/pull/80)

### Energy memory

The original firmware’s energy counter could occupy the space needed to save totals. Affected meters showed `flash taken` on the Energy page.

- Energy memory now recognizes the original counter and can reclaim that space.
- Storage initialization can resume after a power interruption.
- The Energy page shows complete storage error messages. Unrecognized data remains untouched.

> **Important:** Enabling Energy memory erases the original firmware’s counter if it occupies the reserved space. Leave Energy memory off to preserve that counter.

@p26407853 shared the flash storage readings that helped locate the original counter and confirmed that the [test build restored energy memory](https://github.com/kralonur/kws-x1-standalone-rs/issues/77#issuecomment-8033421646).

Related: [#77](https://github.com/kralonur/kws-x1-standalone-rs/issues/77) · [#81](https://github.com/kralonur/kws-x1-standalone-rs/pull/81)

## Performance and memory usage

| Resource | [v0.15.0](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/50192082945) | [v0.16.0](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/52036020342) | Saved |
| --- | ---: | ---: | ---: |
| Main flash | 206,904 B | 199,016 B | 7,888 B |
| Upper flash | 128,564 B | 117,420 B | 11,144 B |
| **Total installed firmware** | **335,468 B** | **316,436 B** | **19,032 B** |

Available flash increased from **5,520 bytes to 24,552 bytes**.

### Logging and display

- Sequential log reads resume from the previous record instead of rescanning the entire journal.
- The log viewer decodes USB PD packets only when requested.
- The display skips unchanged frames and draws consecutive pixels together.
- Compressed font storage reduces firmware size.
- ADC capture and FFT processing share a buffer, saving 2,048 bytes of RAM while retaining all 1,024 samples.

Related: [#83](https://github.com/kralonur/kws-x1-standalone-rs/pull/83)

<details>
<summary><strong>Validation and testing</strong></summary>

- 186 automated tests passed.
- Formatting and strict Clippy checks passed.
- Firmware compilation, packaging, image audit and flasher dry run passed.
- Installation and normal startup were confirmed on a physical meter.
- The firmware and both license files matched the published SHA-256 checksums.

[View release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/52036020342)

</details>

<details>
<summary><strong>Merged pull requests (6)</strong></summary>

| PR | Description |
| --- | --- |
| [#76](https://github.com/kralonur/kws-x1-standalone-rs/pull/76) | Automatic release categorization |
| [#78](https://github.com/kralonur/kws-x1-standalone-rs/pull/78) | Charger compatibility and scan recovery |
| [#80](https://github.com/kralonur/kws-x1-standalone-rs/pull/80) | Migration to pd-stack-rs |
| [#81](https://github.com/kralonur/kws-x1-standalone-rs/pull/81) | Energy memory storage recovery |
| [#83](https://github.com/kralonur/kws-x1-standalone-rs/pull/83) | Firmware memory and performance optimizations |
| [#84](https://github.com/kralonur/kws-x1-standalone-rs/pull/84) | Release preparation and documentation |

</details>

**Full changelog:** [v0.15.0 → v0.16.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.15.0...firmware-v0.16.0)
