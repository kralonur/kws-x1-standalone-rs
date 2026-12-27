A new **Monitor → Ripple** page shows rapid variations in the USB supply voltage. It works with the meter connected directly to a charger or in passthrough between a charger and a device.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.7.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.7.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.7.0/README.md)

## Reading the waveform

- **Peak-to-peak** shows the difference between the highest and lowest sample. **RMS** measures the ripple after subtracting the average bus voltage.
- Statistics use all 1,024 samples. The trace shows 512 of them, so a peak can contribute to the numbers without appearing on screen.
- Choose an automatic or fixed vertical scale. **Hold** freezes the waveform and statistics while the live voltage and current keep updating. Leaving the page clears the hold.

The trigger ignores small fluctuations around the crossing point to keep the trace steadier. `CLIPPED` means the signal reached the measurement limit and the actual variation may be larger.

@Denis11212 and @kemp1k requested a way to measure supply ripple in #1 and #4, respectively.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run. The [scope comparison](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.7.0/README.md#5-ripple) shows one no-load measurement. It is not a calibration across loads or frequencies.

**SHA-256 of `firmware.X1C`**

```text
5a9c2292e775541deff689a3cc447a2538c643522c19d1d9514103e3541b749d
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38667974881)

</details>

**Full changelog:** [v0.6.0 → v0.7.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.6.0...firmware-v0.7.0)
