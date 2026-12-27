This preview adds a USB PD port check for phones and other dual-role devices. It shows the input profiles a device advertises when it can also supply power to the meter.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.1-test.1/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.1-test.1/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.9.1-test.1/README.md)

> **Test build**
>
> This is a prerelease. The port check is available in [firmware v0.10.0](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/firmware-v0.10.0) with additional fixes.

## What to try

- Hold **OK** on **Info → PD Session** with a compatible PD 3.0 partner powering the meter. The check returns to fixed 5 V before querying the device.
- Look for `PORT CHECK`, `SINK PDOS (ACCEPTS)` and `DISCOVER IDENTITY`. The meter asks dual-role devices for their input profiles. Source-only partners are asked for identity only.
- The meter continues listening while the response window is open so a reply that takes longer to arrive can still be read.

These are advertised capabilities, not a measurement of what the device draws.

@tomoca2 proposed the port check and shared USB PD packet captures in [#14](https://github.com/kralonur/kws-x1-standalone-rs/issues/14).

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
e43ce08b295029aec3c811f63e315365e5e26c74d8cc2046f124233384389b4c
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/39176052974)

</details>

**Full changelog:** [v0.9.0 → v0.9.1-test.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.9.0...firmware-v0.9.1-test.1)
