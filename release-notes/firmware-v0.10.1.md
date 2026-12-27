You can now find the meter’s serial number without switching back to the original firmware.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.10.1/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.10.1/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.10.1/README.md)

## What's changed

- Open **Settings** and look for `SERIAL` next to the firmware information. The meter reads the existing serial number without changing it.
- The field is read-only and shows `-` if the original serial data has been erased.

@tomoca2 requested a way to distinguish multiple meters. @Igenmama2K explained why having the number available for warranty support matters in #19.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
8db95b26f1e4913aeaabdd07b1bbfe991da4c11cff4645ada0dd9f4f0248a011
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/40894578375)

</details>

**Full changelog:** [v0.10.0 → v0.10.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.10.0...firmware-v0.10.1)
