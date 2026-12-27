Full Scan now identifies SCP and FCP chargers. Two new Trigger pages let you inspect the charger’s limits and request an output separately from detection.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.9.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.9.0/README.md)

> **Before testing**
>
> Disconnect the load before a scan or voltage change. Identifying SCP or FCP does not activate an output. A manual request can change the voltage at the output port.

## What's changed

### SCP and FCP

| Page | What you can inspect | What you can request |
| --- | --- | --- |
| **SCP** | Adapter type, voltage and current ranges, steps and rated power when reported | Voltage and current limit within the verified ratings |
| **FCP** | Advertised fixed voltages and rated power | One of the voltages reported by the charger |

- The Charger page retains both results. A failed exchange is distinguished from a confirmed lack of support.
- On a port without USB PD, the scan runs the legacy checks directly and returns to Charger information.
- The Overview can also identify SCP and FCP traffic between another device and its charger. Seeing a protocol on the wire does not mean the meter requested an output.

@kemp1k asked about expanding support for proprietary charging protocols in #7. This release covers Huawei SCP and FCP only.

### Controls and packaging

- Hold an arrow to repeat adjustments in the editors.
- Screen previews in the documentation now come from the firmware’s rendering code.
- LZMA2 compression reduces the size of the packaged firmware image.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 9 packaging tests, audited the firmware image and completed a flasher dry run. The release documentation records that FCP voltage switching had not yet been tested on hardware.

**SHA-256 of `firmware.X1C`**

```text
fccd259ae0ecf1bf8ba24e516b76829b50e2665c176dab8ddafb5c14862068d3
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/39129718324)

</details>

**Full changelog:** [v0.8.0 → v0.9.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.8.0...firmware-v0.9.0)
