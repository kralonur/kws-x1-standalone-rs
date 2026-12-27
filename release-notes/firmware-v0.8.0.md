Calibrate voltage and current against a reference meter and read a cable’s advertised capabilities without decoding the raw identification fields.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.8.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.8.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.8.0/README.md)

## What's changed

### Guided calibration

**Settings → Calibration** walks through zero current, current under load and voltage. Skip a step to keep its previous value, or press **Back** to cancel without saving.

- The zero-current step rejects readings above 20 mA. The loaded current step needs a steady load of at least 0.5 A.
- Corrections over 5% are rejected. Use a trusted reference and let both readings settle.
- Settings shows `FACTORY` or `CUSTOM`. Hold **OK** on the calibration row to restore the factory values.

@giedriuslt proposed zeroing the current reading and calibrating against a known load in [#9](https://github.com/kralonur/kws-x1-standalone-rs/issues/9).

### Cable summary

- The Cable page summarizes cable type, advertised speed, power rating and other reported capabilities before the detailed e-marker fields.
- If the port has no PD contract or only PD 2.0, the meter explains why it could not query the cable. This is different from a cable failing to respond on a suitable PD 3.0 port.

@kemp1k requested a readable summary alongside the raw cable data in [#12](https://github.com/kralonur/kws-x1-standalone-rs/issues/12).

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
1b3480400f7f2e4f75f2485f743a919f4acaa8aeb080b9086f34b80b5fa65302
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38921613818)

</details>

**Full changelog:** [v0.7.1 → v0.8.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.7.1...firmware-v0.8.0)
