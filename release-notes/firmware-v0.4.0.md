This release adds adjustable USB PD voltage requests in the standard power range and battery information for compatible power banks. The firmware now unpacks itself on first boot.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.4.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.4.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.4.0/README.md)

> **First boot**
>
> A blank, backlit screen for a few seconds is normal while the firmware unpacks. Keep the meter powered until it restarts. A blinking backlight indicates an error.

## What's changed

### Adjustable voltage and battery information

- **Trigger → AVS** lists the charger’s Standard Power Range AVS offers. Select a voltage within the supported 9 to 20 V range, in 100 mV steps or 500 mV while holding an arrow.
- The Charger page can show a power bank’s reported battery capacity and charge level. The values come from the power bank, not from the meter’s power readings.
- When traffic appears on both configuration pins, the meter prefers the stronger signal to select the active connection.

### Firmware packaging

The USB PD stack now runs from the upper flash region. The release still ships as a single `firmware.X1C` file, with the unpacker and application packaged together.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run. SPR AVS and battery reporting had not yet been tested with compatible hardware when this version was published.

**SHA-256 of `firmware.X1C`**

```text
685ff0b3da2777cd3957c97f86e271509630a73690b2afc3fd596ed8190b5719
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38320109746)

</details>

**Full changelog:** [v0.3.3 → v0.4.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.3.3...firmware-v0.4.0)
