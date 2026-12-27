This patch fixes a display slowdown in passthrough mode while the meter listens to USB PD traffic.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.1/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.1/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.3.1/README.md)

## What's changed

- A lightweight check watches for incoming messages. The meter reads the full controller status when a message arrives or the periodic check is due, leaving more time for screen updates.
- The screen guide and photos now match the tabbed interface introduced in v0.3.0.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
2134e7757dd65676c5ac71557c06caa53c71767175b9c99bb6aee6df075216c3
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38192230714)

</details>

**Full changelog:** [v0.3.0 → v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.3.0...firmware-v0.3.1)
