The second port-check preview distinguishes an unsupported PD 2.0 connection from a failed scan. It also corrects the Type-C current shown in sink mode.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.1-test.2/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.1-test.2/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.9.1-test.2/README.md)

> **Test build**
>
> This is a prerelease. The port check and current-reading changes are included in [firmware v0.10.0](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/firmware-v0.10.0).

## Changes since test.1

- **PD Session:** a PD 2.0 partner now shows `SCAN:PD2 N/A` instead of inviting you to start an unsupported scan.
- **Overview:** Type-C current detection accounts for the lower CC voltage measured when the meter’s own pull-down is active. This does not change measurements in passthrough mode.

The port check still requires a compatible device that can supply power to the meter.

@tomoca2 shared side-by-side captures that helped explain the low Type-C current readings. @Igenmama2K compared the first preview’s port check with a UCC3 on a Lenovo laptop. See [#14](https://github.com/kralonur/kws-x1-standalone-rs/issues/14).

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
08623bce5dcd1d6dd1a20711dd7a9001fadb49b5ee6ac7e41cbefc8e5a9c2cec
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/39689717138)

</details>

**Full changelog:** [v0.9.1-test.1 → v0.9.1-test.2](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.9.1-test.1...firmware-v0.9.1-test.2)
