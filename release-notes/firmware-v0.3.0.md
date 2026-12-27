The meter can now test and trigger Quick Charge 2.0 and 3.0. Full Scan brings Quick Charge and USB PD results together on the Charger page.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.3.0/README.md)

> **Before testing**
>
> Disconnect the load before running Full Scan or requesting a voltage. Switching tabs does not turn off Quick Charge. Choose **OFF** on the QC 2.0 page to release the request.

## What's changed

### Quick Charge

| Page | Controls |
| --- | --- |
| **QC 2.0** | Request a supported fixed voltage from 5, 9, 12 or 20 V, or choose **OFF**. |
| **QC 3.0** | Start at 5 V and adjust in 0.2 V steps. The page shows the target and measured output. |

A charger with an active PD contract may ignore Quick Charge. Hold **OK** on **Info → Charger** to start Full Scan. The meter can restart with PD disabled, check Quick Charge, save the result, then return to PD to read the charger’s offer.

### Navigation and readings

- Screens now sit in three groups: **Monitor**, **Trigger** and **Info**. Each group remembers the last tab you visited.
- The Overview identifies Quick Charge and adds the `DIVIDER`, `1.2V DCP` and `BC1.2` charging-port labels.
- The Lines page uses a measured reference voltage for its data line readings.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run. The release documentation records tests on one QC 3.0 Class A charger at 9 V and 12 V and in 0.2 V steps. The 20 V setting and Class B chargers had not been tested.

**SHA-256 of `firmware.X1C`**

```text
0bde6c75fdbca8e4c5f46072331773dac1929ef1d649525c6bc1e3c6abf7ff53
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38187163266)

</details>

**Full changelog:** [v0.2.0 → v0.3.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.2.0...firmware-v0.3.0)
