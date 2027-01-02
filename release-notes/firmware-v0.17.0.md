This update adds a screen timeout, improves USB PD detection between a charger and a device, and prevents a memory fault that could make the meter show the wrong PD contract.

[Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.17.0/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.17.0/docs/meter-guide.md)

> **Before updating**
>
> Back up the CHARGE LOG drive and use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. The charging log format and storage area are unchanged from v0.14.0 through v0.16.1. Updating from v0.13.x or earlier can overwrite older logs.

## Highlights

- **Screen timeout:** turn the backlight off after 30 seconds, 1, 5 or 10 minutes without a key press.
- **PD passthrough:** the meter can now follow PD traffic when both CC pins look active.
- **Memory fix:** internal data no longer crosses a memory boundary where the chip can corrupt it.
- **Clearer hints:** scan hints appear once, and only where holding **OK** works.

## What's changed

### Screen timeout

Choose **Settings → SCREEN TIMEOUT**. The default is `NEVER`, and the setting is saved.

- Any key turns the screen back on and does nothing else.
- Measurements, energy totals, recording and the charger output continue while the screen is off.

Suggested by @Gleb1982 in [#96](https://github.com/kralonur/kws-x1-standalone-rs/issues/96).

Related: [#97](https://github.com/kralonur/kws-x1-standalone-rs/pull/97)

### USB PD passthrough

With some charger and device combinations, both CC pins look active and the meter stopped before receiving any PD traffic. It now shows `SCANNING CC1 / CC2` and listens on one pin at a time until it receives a valid packet.

- If the meter missed the charger's offer, it shows `PD` and `contract ?` instead of implying a 5 V offer.
- Without the offer, it identifies PPS only from two separate matching requests. A repeated message no longer counts.
- `DIVIDER` and `1.2V DCP` appear only when the bus measures 4.5–5.5 V.

The meter only listens and never asks for a new negotiation. If both sides have already finished and stay silent, it cannot identify their contract.

@BlackDex [reported the problem](https://github.com/kralonur/kws-x1-standalone-rs/issues/94), supplied snapshots and [confirmed the fix](https://github.com/kralonur/kws-x1-standalone-rs/issues/94#issuecomment-8257180791) on their charger and device.

Related: [#95](https://github.com/kralonur/kws-x1-standalone-rs/pull/95)

### Memory boundary fix

The chip can corrupt data when one access spans two of its memory banks. In development builds after v0.16.1, this made PD Profiles show 6.40, 12.80 or 19.20 V for a 9, 15 or 20 V contract, without the `ACTIVE` badge. The charger still supplied the selected voltage.

v0.16.1 also keeps data across this boundary, although the fault did not appear when we tested it. This version moves that data, and the build now fails if anything crosses the boundary again.

Related: [#101](https://github.com/kralonur/kws-x1-standalone-rs/pull/101)

### Scan hints

- **PD Session** shows `hold OK scan` only when the port check can run.
- **Charger** shows `HOLD OK: FULL SCAN` once, since one hold scans every protocol.

Reported by @BlackDex in [#94](https://github.com/kralonur/kws-x1-standalone-rs/issues/94#issuecomment-8285070724).

Related: [#98](https://github.com/kralonur/kws-x1-standalone-rs/pull/98)

## Firmware memory usage

Charging log capacity is unchanged.

| Resource | v0.16.1 | v0.17.0 | Difference |
| --- | ---: | ---: | ---: |
| Main flash | 209,456 B | 197,848 B | −11,608 B |
| Upper flash | 118,148 B | 126,332 B | +8,184 B |
| **Total installed firmware** | **327,604 B** | **324,180 B** | **−3,424 B** |

<details>
<summary><strong>Validation and testing</strong></summary>

- On one meter, 9, 15 and 20 V contracts displayed correctly with this code before the version number changed. The Charger, Ripple, Cable and PD pages also displayed correctly.
- Peak stack use in that session was 11,800 of 48,688 bytes.
- The PD passthrough fix was confirmed on experimental builds in [#94](https://github.com/kralonur/kws-x1-standalone-rs/issues/94).
- Automated tests, formatting, strict Clippy checks, packaging, image audit and flasher dry run passed.

</details>

<details>
<summary><strong>Merged pull requests (7)</strong></summary>

| PR | Description |
| --- | --- |
| [#93](https://github.com/kralonur/kws-x1-standalone-rs/pull/93) | Share formatting code to reduce flash use |
| [#95](https://github.com/kralonur/kws-x1-standalone-rs/pull/95) | Follow passive PD traffic when both CC pins look active |
| [#97](https://github.com/kralonur/kws-x1-standalone-rs/pull/97) | Add a configurable screen timeout |
| [#98](https://github.com/kralonur/kws-x1-standalone-rs/pull/98) | Show scan hints once and only where they work |
| [#99](https://github.com/kralonur/kws-x1-standalone-rs/pull/99) | Move Charger and Ripple drawing to upper flash |
| [#100](https://github.com/kralonur/kws-x1-standalone-rs/pull/100) | Share duplicated code to reduce flash use |
| [#101](https://github.com/kralonur/kws-x1-standalone-rs/pull/101) | Keep data from crossing the memory bank boundary |

</details>

**Full changelog:** [v0.16.1 → v0.17.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.16.1...firmware-v0.17.0)
