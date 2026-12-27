Track how much charge and energy a device has used, see how power changes over time and optionally carry totals across restarts.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.6.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.6.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.6.0/README.md)

## Highlights

- **Energy** shows amp-hours, watt-hours and elapsed time since the last reset.
- **Graph** plots power, voltage or current over the last 1, 2, 5 or 10 minutes.
- **PPS** now lets you select voltages below 5 V when the charger advertises a lower minimum.

## What's changed

### Energy memory

Counting continues while you browse other pages. **Settings → Energy memory** controls what survives a restart.

| Setting | Behavior |
| --- | --- |
| Off (default) | A restart clears totals and elapsed time. No checkpoints are written. |
| 5, 10, 30 or 60 seconds | The meter saves checkpoints and resumes from the last completed one. |

Shorter intervals reduce the amount you can lose when power is disconnected, but wear the flash faster.

@Denis11212 requested charge and energy totals with optional saving. @giedriuslt suggested limiting flash writes to reduce wear. Both suggestions came from #1.

### Display and controls

- Hold **OK** on Overview to reset peaks, on Energy to reset totals and time, or on Graph to clear the plot. Release before the fill completes to cancel.
- Monitor now groups Overview, Lines, Energy and Graph in that order. Outlined cards and animated arrows make readings and current direction easier to follow.
- The meter restores saved brightness at startup. Queued cable mode reads now show that the query is in progress.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
bc5a88d2bd437c4e74d746ebb83aaf0cc949e7fab6abf98c16fecdde38191158
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38568314226)

</details>

**Full changelog:** [v0.5.0 → v0.6.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.5.0...firmware-v0.6.0)
