This patch prevents an old Quick Charge request from starting unexpectedly later and keeps the charger’s reported SCP ratings available after Full Scan.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.13.1/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.13.1/SHA256SUMS) · [Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.13.1/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.13.1/docs/meter-guide.md)

> **Before updating**
>
> Use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. Back up your CHARGE LOG drive before updating.

## What's changed

- **Restart recovery:** booting in passthrough clears pending Quick Charge and Full Scan requests. Switching back to sink mode later no longer starts an old voltage test. @tomoca2 shared videos showing how to reproduce this sequence in [#36](https://github.com/kralonur/kws-x1-standalone-rs/issues/36).
- **Charger results:** Full Scan retains the SCP ratings returned by the adapter. A new scan clears old ratings so a failed probe cannot display a previous result.
- **Firmware updates:** the unpacker can finish writing the last sector once it has read the final compressed byte. It still protects data it has not yet read.
- **Documentation:** the screen guide, protocol notes and flashing instructions now have separate pages, with updated pictures for the recording controls and Charger screen.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 21 tests, the image audit and the flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
a03543a39ae6e89c6670855a5f8b0b9c69d905154bbf71be0d93ed49585bec0c
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/47581478558)

</details>

**Full changelog:** [v0.13.0 → v0.13.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.13.0...firmware-v0.13.1)
