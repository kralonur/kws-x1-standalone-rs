The meter can now enter USB PD Extended Power Range (EPR) with a compatible charger and a real EPR cable. The profile list also scrolls, and the arrow buttons follow the screen orientation.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.5.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.5.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.5.0/README.md)

> **EPR compatibility**
>
> EPR requests were not verified on hardware at the time of this release. Disconnect the load before testing. The simulated 5 A cable does not qualify for EPR.

## Extended Power Range

| Charger offer | Available on the meter |
| --- | --- |
| Fixed 28 V | Selectable with an EPR contract |
| EPR AVS | Adjustable within the advertised range, limited to 15 to 30 V and 5 A |
| Fixed 36 V or 48 V | Shown for information only |

The Charger page can show the full advertised range even when the meter cannot request its upper end.

## Display and controls

- The PD Profiles page shows a scrollbar when more than five profiles are available and follows the selected row.
- When the display flips, the arrow buttons swap so **Left** and **Right** still match what you see. @gammeflamme reported the reversed controls in [#5](https://github.com/kralonur/kws-x1-standalone-rs/issues/5).
- Quick Charge scan labels now match the results on the Charger page.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
4d53e2243c9bc073789bbc45b4126fb7a0b5c4fd2e37305eb9a605820bdf81bf
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38420403698)

</details>

**Full changelog:** [v0.4.0 → v0.5.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.4.0...firmware-v0.5.0)
