A new port check shows what a phone or other dual-role USB PD device can accept as input, not just what it can supply. The Overview also reports Type-C current more accurately in sink mode.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.10.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.10.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.10.0/README.md)

## What's changed

### Inspect a device’s charging input

With a compatible device powering the meter, hold **OK** on **Info → PD Session**. The meter first requests fixed 5 V, then asks a dual-role partner for its input profiles and identity. The check does not swap power or data roles.

| Result | What it tells you |
| --- | --- |
| `SINK PDOS (ACCEPTS)` | The input profiles advertised by the device, not its measured charging rate. |
| `DISCOVER IDENTITY` | Identification data returned by the partner. |
| `SCAN:PD2 N/A` | The current PD 2.0 session does not support this check. |

A device that only receives power cannot run this test because it cannot power the meter.

@tomoca2 proposed the port check and compared PD captures from the KWS-X1 and UCC3. @Igenmama2K checked the results on a Lenovo laptop and verified the battery readings against an iPhone’s charge level in [#14](https://github.com/kralonur/kws-x1-standalone-rs/issues/14).

### Readings and display

- The Overview accounts for the meter’s own effect on the CC voltage when identifying Type-C current. Passthrough readings are unchanged.
- Each tab has a distinct color, while voltage, current and power keep consistent colors across screens. @kemp1k proposed these changes with mockups in #17.
- The Charger guide explains how to read battery information from a phone or power bank that reports it.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
d6d796d298505ef40ecbfbc575dc9135c80cf2a31c81bac9e23cd09dd328f84f
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/40100178532)

</details>

**Full changelog:** [v0.9.0 → v0.10.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.9.0...firmware-v0.10.0)
