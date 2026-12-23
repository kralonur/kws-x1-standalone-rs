# kws-x1-standalone-rs

**PD-only test branch.** Build with `cargo fw-pd --locked` for Fixed, PPS
and AVS controls plus passive D+/D− measurements. The original `cargo fw --locked`
still builds the full set of protocols. See [the build and test notes](LEEME-LARGE.md#pd-only).

Open Rust firmware for the **KOWSI KWS-X1** USB-C power meter. Replaces the
meter’s application while keeping the factory USB bootloader intact. Not
affiliated with or endorsed by KOWSI.

**This fork defaults to Lite.** Live monitoring, PD Sniff, the three-hour graph,
Energy Memory and USB firmware installation remain available. [CSV Lite](docs/meter-guide.md#csv-lite)
records one session at three-second intervals and exports MEDIDAS.CSV over USB.
The optional `charging-logs` feature selects the multi-session logger with PD events and snapshots.
See [build options](docs/development.md#build-and-validation).

[Open Web Viewer](https://kralonur.github.io/kws-x1-standalone-rs/) · [Flashing](docs/flashing.md) · [Meter guide](docs/meter-guide.md) · [Screen gallery (29)](docs/meter-guide.md#screens) · [Charging Logs](#charging-logs) · [Protocols](docs/protocols.md) · [Development](docs/development.md)

| [Overview](docs/meter-guide.md#1-overview) | [PD Profiles](docs/meter-guide.md#6-pd-profiles) |
| :---: | :---: |
| <a href="docs/meter-guide.md#1-overview"><img src="pictures/overview_screen.webp" width="384" alt="Overview screen showing voltage, current and power"></a> | <a href="docs/meter-guide.md#6-pd-profiles"><img src="pictures/pd_profiles_screen.webp" width="384" alt="PD Profiles screen showing fixed profiles"></a> |
| **[Graph](docs/meter-guide.md#4-graph)** | **[Charging Logs](docs/meter-guide.md#charging-log-screens)** |
| <a href="docs/meter-guide.md#4-graph"><img src="pictures/graph_screen.webp" width="384" alt="Graph screen plotting power over time"></a> | <a href="docs/meter-guide.md#charging-log-screens"><img src="pictures/charging_logs_screen.webp" width="384" alt="Charging Logs menu while recording"></a> |

Browse all 29 rendered screens in the [screen gallery](docs/meter-guide.md#screens),
including [Charging Logs](docs/meter-guide.md#charging-log-screens),
[Ripple](docs/meter-guide.md#5-ripple), [Charger](docs/meter-guide.md#15-charger),
[Cable](docs/meter-guide.md#16-cable), and [PD Sniff](docs/meter-guide.md#3-pd-sniff).

> **Safety:** Flash at your own risk. In sink mode, the selected charger voltage
> reaches the meter’s output. See [Safety](#safety).

## Features

- **Live monitoring:** voltage, current, power, direction, peaks, energy/charge
  counters (optional flash memory), 1–10 minute graph, and bus ripple with FFT.
- **Trigger controls:** USB PD (fixed up to 28 V EPR, [PPS up to 21 V](docs/meter-guide.md#7-pps),
  SPR/EPR AVS), Quick Charge 2.0/3.0, SCP, FCP, and [Samsung AFC at 5, 9 or 12 V](docs/protocols.md#afc).
  Some chargers need to be reconnected when [returning to PD after SCP](docs/protocols.md#returning-to-pd-after-scp).
- **Passive passthrough:** listens to PD traffic between charger and device
  without transmitting or acknowledging.
- **[Charger scans](docs/meter-guide.md#15-charger):** check Quick Charge and
  AFC voltages on VBUS and inspect USB PD capabilities. The meter refreshes
  affected readings when a charger sends a USB PD 3.3 Alert.
- **Inspection:** battery status, cable e-marker decoding, a 5 A cable test,
  and line voltages (D+/D−/CC1/CC2).
- **[Charging Logs](#charging-logs):** flash-backed voltage/current and passive
  PD recordings, page snapshots, and a browser viewer for read-only USB exports.

## Download and flashing

On [GitHub Releases](https://github.com/kralonur/kws-x1-standalone-rs/releases),
download `firmware.X1C` and `SHA256SUMS` from a **`firmware-v*`** release, then
download the flasher archive and `.sha256` checksum for your OS from a
**`flasher-v*`** release. No Rust or Python installation is required.

Use **flasher v0.3.1 or newer** for **two-stage firmware releases**, introduced
in v0.13.0. No manufacturer flag is needed. If you're updating from an older
build, [back up your logs and snapshots](docs/meter-guide.md#export-to-a-computer)
first. The web viewer is not a flasher.

1. Verify the checksums and run the flasher’s `--dry-run` with the exact
   lowercase firmware SHA-256 from `SHA256SUMS`.
2. Disconnect anything from the meter’s output. Hold **Back + OK** while
   plugging the meter into your computer to enter bootloader mode.
3. Run the same flasher command without `--dry-run`. Keep USB connected until
   **Overview** appears. `Transfer complete` does not mean the meter has
   finished writing.

See the [flashing guide](docs/flashing.md) for Linux, Windows and macOS
commands, USB permissions, [recovery](docs/flashing.md#recover-from-an-interrupted-update),
and [returning to stock](docs/flashing.md#going-back-to-stock). To build from
source, see [Build and validation](docs/development.md#build-and-validation). If
you are reading the README bundled with the flasher archive, open the
[online flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/main/docs/flashing.md).

## Charging Logs

This section describes the optional `charging-logs` build.

1. **Record:** Hold **Left + Right** for half a second to start (`REC` appears)
   or stop recording. Hold **OK + Right** to save the current page as a snapshot,
   even when recording is off (firmware v0.14.0 and newer).
2. **Copy:** If recording, stop it and wait for `REC` to disappear. Unplug the
   meter, disconnect the output, and set the slider to **OFF/PASS**. Hold
   **Left + Right** while plugging it into your computer. Copy `STORAGE.BIN`
   from the **CHARGE LOG** drive.
3. **View:** Drop the copy into the **[Web Viewer](https://kralonur.github.io/kws-x1-standalone-rs/)**.
   You can also open one exported `VI*.CSV` or `PD*.CSV` on its own. Files stay
   in your browser and are never uploaded.

No meter or export yet? Choose **Try example** in the viewer.
See the [viewer guide](docs/web-viewer.md) for ZIP export, troubleshooting, and
[how to run it locally](docs/web-viewer.md#run-locally). See the
[meter guide](docs/meter-guide.md#charging-logs) for storage limits, log format
compatibility, and clearing.

## Documentation

| Guide | Covers |
| --- | --- |
| [Meter guide](docs/meter-guide.md) | Controls, modes, settings, Charging Logs, and limitations |
| [Screen gallery](docs/meter-guide.md#screens) | All 29 rendered screens with field-by-field descriptions |
| [Web viewer](docs/web-viewer.md) | Open logs and snapshots, download a ZIP, or run the app locally |
| [Flashing](docs/flashing.md) | Downloads, OS commands, USB permissions, recovery, and stock firmware |
| [Charging protocols](docs/protocols.md) | Quick Charge, SCP, FCP, AFC, charger scans, and the 5 A cable test |
| [Development](docs/development.md) | Source builds, packaging, CI releases, hand tests, and repository layout |
| [Safety contract](docs/SAFETY.md) | Firmware boundaries and hardware validation limits |

## Safety

This is unofficial firmware, provided as is and without warranty. Flash and
use it at your own risk. In sink mode, the charger’s selected voltage reaches
the meter’s output. Use a load rated for that voltage. An offline audit and
hand testing are not USB-IF or safety qualification.

The **UT01C** has also been reported working
([community report](https://github.com/kralonur/kws-x1-standalone-rs/issues/20),
[teardown comparison in Japanese](https://tomoca2.hatenablog.com/entry/2026/04/04/172251)).
That is not a guarantee for every hardware revision.

## Hardware reference documents

<details>
<summary>Show hardware references and citation aliases</summary>

Document names, revisions and links are defined here only. Source comments use
the alias followed by a table or section, for example `DS Table 38`. Do not
repeat document URLs, revision numbers or alias definitions in source files.
Table numbers belong to the cited revision; check them before moving to another.

Only two parts are confirmed: the HC32F460, and the FUSB302B, whose device ID
is checked at every boot. The power monitor, tilt sensor and display
controller are inferred from their bus addresses, their register behaviour
and the original firmware's startup commands. No chip marking or ID register
has confirmed them, so the **INA**, **LIS** and **ST** documents describe the
parts they behave as.

- **Armv7-M ARM:** **ARMv7-M Architecture Reference Manual**,
  [ARM DDI 0403E.d](https://documentation-service.arm.com/static/5f8ff0a1f86e16515cdbf82c):
  BL and BLX (register) encodings (A7.7.18, A7.7.19) and exception entry
  stacking (B1.5.6).
- **DS:** **FUSB302B Programmable USB Type-C Controller w/PD data sheet**,
  [onsemi Rev. 5, August 2021](https://www.onsemi.com/download/data-sheet/pdf/fusb302b-d.pdf)
  (publication order number `FUSB302B/D`): I2C address (Table 15), register
  map (Table 16), per-register fields (Tables 17–39), FIFO access (Table 40),
  TX/RX FIFO tokens (Tables 41–42) and I2C timing (Table 14).
- **INA:** **INA226 36V, 16-Bit, Ultra-Precise I2C Output Current, Voltage,
  and Power Monitor With Alert** data sheet,
  [TI SBOS547C, revised August 2026](https://www.ti.com/lit/ds/symlink/ina226.pdf):
  target addresses (Table 6-2), register map (Table 7-1), configuration fields
  (Tables 7-2 to 7-6), Bus Voltage LSB (Table 7-8), Mask/Enable (Table 7-12)
  and calibration (Equation 1).
- **LIS:** **LIS3DH MEMS digital output motion sensor** data sheet,
  [ST DocID17530 Rev 2, December 2016](https://www.st.com/resource/en/datasheet/lis3dh.pdf):
  I2C address (Table 16), register map (Table 21), CTRL_REG1/3/4 (Tables 29–31,
  35–38), INT1_CFG and interrupt modes (Tables 53–55), INT1_THS (Tables 58–59)
  and I2C timing (Table 8).
- **RM**, **Errata** and **HC32 Datasheet:** the HC32F460 reference manual,
  errata sheet and data sheet, as defined in the
  [HAL hardware references](https://github.com/kralonur/hc32f460-rs/tree/main/hc32f460-hal#hardware-reference-documents).
  The data sheet's pin function tables are Table 2-1 (Func0–15 and each pin's
  Func32–63 group) and Table 2-2 (Func32–63 by group).
- **ST:** **Sitronix ST7789V 240RGB x 320 dot 262K Color with Frame Memory
  Single-Chip TFT Controller/Driver** data sheet, Version 1.3 (2014/03):
  source outputs (section 2), system commands (section 9.1: SLPOUT 9.1.12,
  CASET 9.1.20, RASET 9.1.21, MADCTL 9.1.28) and panel commands (section 9.2).
- **TPS2514:** Texas Instruments **TPS2513, TPS2513A, TPS2514, TPS2514A USB
  Dedicated Charging Port Controller** data sheet, SLVSBY8D (June 2020), from
  [ti.com](https://www.ti.com/lit/ds/symlink/tps2514.pdf): divider and 1.2 V
  modes (sections 8.3.3 and 8.3.4) and their output voltages (section 7.5).
- **USB PD:** **Universal Serial Bus Power Delivery Specification**, Release 3.3,
  Version 1.0 (October 16, 2026), from the
  [USB-IF document library](https://www.usb.org/document-library/usb-power-delivery).
  Bare section, table and figure numbers in PD code refer to this release.
  The message header still encodes PD 3.x as `10b` (Table 6.2). PD2 denotes
  legacy wire behavior for interoperability (section 6.1.3).

</details>

## Community reviews

Thanks to [@tomoca2](https://github.com/tomoca2) for these hands-on articles
in Japanese. They cover earlier firmware releases; screenshots and controls
may differ from the current version.

- [Firmware introduction and feature walkthrough](https://tomoca2.hatenablog.com/entry/2026/10/16/215318) (Japanese).
- [Sink-port inspection and v0.11.0 hands-on review](https://tomoca2.hatenablog.com/entry/2026/11/01/173945) (Japanese).

## License

This project's original code is dual-licensed under either
[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option
(`MIT OR Apache-2.0`). Third-party material is subject to its own terms.
