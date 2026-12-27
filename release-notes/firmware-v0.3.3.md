Cable identification now returns to fixed 5 V before querying the e-marker. The display also recovers from interrupted transfers and waits for the meter to settle before rotating.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.3/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.3/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.3.3/README.md)

## What's changed

### Charging and navigation

- Hold **OK** on Cable while at a higher voltage to request fixed 5 V before reading the cable. The query still needs a compatible PD 3.0 charger and the correct cable orientation.
- A failed Quick Charge probe now exits Quick Charge mode.
- A firmware-requested restart can reopen the screen you were using. It does not save the selected voltage as a new startup setting.

### Display and performance

- The display transfers pixels using DMA. After a failed transfer, the firmware resets the panel and redraws it instead of leaving a partial frame.
- Only the meter page redraws for the heartbeat indicator. Automatic rotation waits for a stable tilt.
- **System → Frame** reports the longest refresh in the last two seconds. Settings now shows the firmware version.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
feb2af875a9a4bfa25349995825d1adb37098e423c6ed85820361e601a9e7251
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38264376989)

</details>

**Full changelog:** [v0.3.2 → v0.3.3](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.3.2...firmware-v0.3.3)
