Some USB-A chargers briefly cut power during detection. With v0.16.1, the meter can identify SCP and FCP after it restarts without automatically requesting a higher voltage.

[Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.1/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.16.1/docs/meter-guide.md)

> **Before updating:** Back up the **CHARGE LOG** drive and use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. Charging log storage is unchanged from v0.14.0 through v0.16.0. Updating from v0.13.x or earlier can overwrite older logs.

## Running a USB-A Full Scan

1. **Disconnect anything plugged into the output.** A Full Scan can request up to 20 V.
2. On **Charger**, hold **OK** until `RELEASE OK TO START` appears, then release it.
3. If the meter restarts, leave the buttons alone. After an interruption during Quick Charge entry, the meter can make one read-only SCP/FCP check on a stable 5 V port. Any button press, including the snapshot shortcut, cancels the check.
4. Look under `SCAN INTERRUPTED` for the results or the reason the check stopped. To test Quick Charge and AFC voltages, hold and release **OK** again on the same port.

@venustrg [captured the power interruption](https://github.com/kralonur/kws-x1-standalone-rs/issues/85#issuecomment-8175389207) and [confirmed recovery on a test build](https://github.com/kralonur/kws-x1-standalone-rs/issues/85#issuecomment-8190237573). The meter identified SCP and FCP after restarting. A second scan verified Quick Charge and AFC.

## Other fixes

- **SCP and FCP:** The meter now retries discovery and register reads separately. If a retry gets no reply, you can still see the original error and register address. If SCP is `READ ONLY`, the meter explains why adjustment is unavailable. Hold **OK** to rescan. [#86](https://github.com/kralonur/kws-x1-standalone-rs/pull/86) · [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)
- **Quick Charge:** If the meter cannot confirm the handshake or the 0.2 V steps, it now says what it could not verify instead of ruling out support. [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)
- **USB Power Delivery:** Holding **OK** again no longer replaces a pending scan. On quiet ports, **Charger** now shows `NO PD SESSION` instead of error `0002` when no PD session started. [#88](https://github.com/kralonur/kws-x1-standalone-rs/pull/88) · [#90](https://github.com/kralonur/kws-x1-standalone-rs/pull/90)

**Full changelog:** [v0.16.0 → v0.16.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.16.0...firmware-v0.16.1)
