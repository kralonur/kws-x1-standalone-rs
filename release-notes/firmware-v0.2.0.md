A new Lines page shows the four USB data and configuration voltages. USB PD replies also take priority over screen updates.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.2.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.2.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.2.0/README.md)

## What's changed

- **Lines** displays D+, D−, CC1 and CC2 in volts. The meter reads these independently of the main voltage and current sensor. The readings show electrical levels, not confirmation of a charging protocol.
- **USB PD timing:** a full screen redraw could take longer than the charger allowed for a response. PD communication can now interrupt display work instead of waiting for the frame to finish.
- **Downloads:** firmware releases no longer bundle the internal packaging and audit reports. The firmware image, checksums and licenses remain available.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
9612bbc882a592c9f6091de68afb124513a153930db522efab87adb88b73ca2c
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38171366064)

</details>

**Full changelog:** [v0.1.0 → v0.2.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.1.0...firmware-v0.2.0)
