Samsung Adaptive Fast Charging (AFC) joins Full Scan. A new AFC page lets you request 5 V or 9 V and check the actual output.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.11.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.11.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.11.0/README.md)

## What's changed

### Detection and voltage control

- **Full Scan** checks AFC after FCP using a 5 V exchange. The Charger page keeps the result. A successful exchange identifies AFC; it does not establish that 9 V works.
- **Trigger → AFC** offers 5 V, 9 V and `OFF`. A 9 V request requires explicit confirmation. Disconnect the load before testing.
- The meter reports `ACTIVE` only when the measured voltage is within 5% of the target. If the exchange fails or the voltage does not follow, the meter stops the request and shows the reason.
- Select `OFF` or hold **OK** to request a reset. The meter checks for a return to 5 V before allowing Quick Charge to take over.

### Protocol library

SCP, FCP and AFC now use the shared single-wire modules in [embedded-charging-protocols-rs](https://github.com/kralonur/embedded-charging-protocols-rs).

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run. AFC detection and switching between 5 V and 9 V were also tested on one charger.

**SHA-256 of `firmware.X1C`**

```text
a7eb26be645a764a8d2f5883824773ba459cd8aa572d89faa79afa05dd376428
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/41332428628)

</details>

**Full changelog:** [v0.10.1 → v0.11.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.10.1...firmware-v0.11.0)
