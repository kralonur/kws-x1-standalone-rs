The Energy timer can now count only the time a load is drawing power. The System page also brings the meter’s serial number, firmware version and estimated temperature together.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.12.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.12.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.12.0/README.md)

## What's changed

### Energy timer

Choose **Settings → Timer** to switch modes. The meter keeps the time already counted when you change modes.

| Mode | What counts |
| --- | --- |
| `ELAPSED` | All powered-on time, including gaps in the readings. This is the default. |
| `ACTIVE` | Intervals with power above 0.2 W at both ends, in either direction. Missing readings and gaps longer than one second do not count. |

The meter remembers your choice. To carry accumulated time across restarts, enable **Energy memory**.

### System information

- **Info → System** now shows the serial number and firmware version previously displayed in Settings.
- `METER TEMP` is an experimental estimate of the meter’s own temperature. It is refreshed while the page is open. It is not calibrated and does not measure the charger, cable or ambient air. Do not use it for safety decisions.

@dim888pol-web suggested both the active timer and the temperature readout in [#23](https://github.com/kralonur/kws-x1-standalone-rs/issues/23).

### Compatibility

@paulcarroty tested the firmware on a UT01C and shared the result in #20. The [compatibility notes](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.12.0/README.md) also cite @tomoca2 for comparing the circuit boards in the two meters.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
f308f714686d50324e1b2e1697decd57d164ecde2023276240b41fed3916b140
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/42112610412)

</details>

**Full changelog:** [v0.11.0 → v0.12.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.11.0...firmware-v0.12.0)
