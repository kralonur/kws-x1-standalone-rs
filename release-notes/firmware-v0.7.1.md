The Ripple page now shows the three strongest frequency peaks alongside the waveform. You can change the time scale to inspect a short burst or see several cycles at once.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.7.1/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.7.1/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.7.1/README.md)

## What's changed

### Ripple spectrum and controls

- The purple spectrum behind the trace labels the strongest three peaks in kHz. Bar heights are relative to the strongest peak, not voltage measurements.
- Peak-to-peak readings are smoothed over the last 30 captures, about three seconds. Changing the time scale or resuming capture starts a fresh average.
- Press **OK** to move between time, vertical scale and run/hold. Use **Left** and **Right** to change the selected value.

| Control | Options |
| --- | --- |
| Time per division | 20, 50, 100, 200 or 500 µs |
| Vertical scale | Automatic or 2 to 500 mV per division |
| Capture | Run or hold |

Changing the vertical scale redraws the frozen trace. Changing the time scale resumes capture at the new rate. The frequency labels are estimates based on the nominal sample rate.

### Cable diagnostics

When a cable rejects an identification request, the Cable page now shows the response header and PD revision. This helps distinguish an explicit rejection from a missing response.

@kemp1k compared the Ripple display with an oscilloscope, suggested adjustable timing and tested a fix for a Xiaomi cable that the meter could not identify.

Related: [#10](https://github.com/kralonur/kws-x1-standalone-rs/issues/10) · [#12](https://github.com/kralonur/kws-x1-standalone-rs/issues/12)

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
1f7c4fc50266af9ebe0e69a37d8917ba9e7afd3011343e1fed4be904082469fd
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38899435567)

</details>

**Full changelog:** [v0.7.0 → v0.7.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.7.0...firmware-v0.7.1)
