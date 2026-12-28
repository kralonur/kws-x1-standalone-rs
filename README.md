# KWS-X1 firmware

See what your charger offers, what your device requests and how much power
it draws. This open-source Rust firmware replaces the application on
the **KOWSI KWS-X1** USB-C power meter and keeps the factory USB bootloader.

**[Open the web viewer][viewer]** · [Install firmware](#download-and-flashing) · [Export logs](#export-to-a-computer) · [All 29 rendered screens](docs/meter-guide.md#screens)

| [Overview](docs/meter-guide.md#overview-while-recording) | [PD Profiles](docs/meter-guide.md#6-pd-profiles) |
| :---: | :---: |
| <a href="docs/meter-guide.md#overview-while-recording"><img src="pictures/recording_overview_screen.webp" width="384" alt="Rendered Overview with REC lit, showing 5.05 V, 0.50 A and 2.57 W"></a> | <a href="docs/meter-guide.md#6-pd-profiles"><img src="pictures/pd_profiles_screen.webp" width="384" alt="Rendered PD Profiles with five voltages offered and 20 V active"></a> |
| **[Power graph](docs/meter-guide.md#4-graph)** | **[Voltage ripple](docs/meter-guide.md#5-ripple)** |
| <a href="docs/meter-guide.md#4-graph"><img src="pictures/graph_screen.webp" width="384" alt="Rendered two-minute graph showing power falling from a peak of 3.58 W to 2.45 W"></a> | <a href="docs/meter-guide.md#5-ripple"><img src="pictures/ripple_screen.webp" width="384" alt="Rendered voltage waveform showing 64 mV of peak-to-peak ripple"></a> |

<a name="features"></a>

## Main features

- **[Live measurements](docs/meter-guide.md#1-overview):** Track voltage,
  current, power, charge and energy. [Graph](docs/meter-guide.md#4-graph)
  up to ten minutes of readings or inspect [bus ripple](docs/meter-guide.md#5-ripple).
- **[Passive capture](docs/meter-guide.md#3-pd-sniff):** In passthrough
  (**OFF/PASS**), watch USB Power Delivery (PD) negotiations without
  sending or acknowledging messages.
- **[Charger and cable checks](docs/meter-guide.md#15-charger):** Compare
  charging profiles or read a [cable's e-marker](docs/meter-guide.md#16-cable)
  at 5 V on a PD 3.x port.
- **[Voltage triggers](docs/meter-guide.md#6-pd-profiles):** In [sink mode](#safety),
  choose fixed PD, [PPS](docs/meter-guide.md#7-pps), AVS, Quick Charge 2.0/3.0,
  SCP, FCP or [Samsung AFC](docs/protocols.md#afc). **The selected voltage reaches the output.**
- **[Charging logs](#charging-logs):** Save readings and page snapshots
  for later review in your browser. Only passthrough records PD traffic.

## Try the viewer without a meter

Open the **[web viewer][viewer]** and choose **Try example**. Under
**Charging Logs**, the simulated five-minute session starts near 5 V and
rises to 9 V. Scroll to **USB PD Traffic** to see why: the device requests
the second profile (`PDO #2`), which the charger offered at 9 V.

```mermaid
sequenceDiagram
    participant C as Charger
    participant D as Device
    C->>D: SourceCapabilities
    D->>C: Request (9 V)
    C->>D: Accept
    C->>D: PsRdy
```

`Accept` means the charger agreed. `PsRdy` means the new voltage is ready.
To see the simulated charger scan, open **Snapshots**, choose **Inspect**
on **Charger Info**, then select **Full list**.

The viewer processes files in your browser without uploading them. It
doesn't stream live readings, control the meter or install firmware.

## Safety

> [!WARNING]
> **Disconnect the load before a Full Scan.** The scan can put up to 20 V
> on the output. In sink mode, only select a voltage the connected load
> can accept. The meter reads the [mode switch](docs/meter-guide.md#modes-sink-or-passthrough)
> at power-up, so unplug it before switching modes.

- **Voltage limits:** PPS supports up to 21 V. Fixed 28 V was tested with
  an EPR cable. [EPR AVS](docs/meter-guide.md#8-avs) is selectable up to
  30 V but [untested on hardware](docs/meter-guide.md#limitations).
- **[5 A cable test](docs/protocols.md#full-charger-offer-and-5-a-without-a-cable):**
  The meter simulates a cable to check the charger's offer. It doesn't
  verify that a physical cable can carry 5 A.

This unofficial project is not affiliated with or endorsed by KOWSI.
Flash and use it at your own risk, without warranty. Hand tests and offline
checks are not USB-IF certification or [safety qualification](docs/SAFETY.md).

## Download and flashing

**Check the model first.** The firmware targets the **KWS-X1**.
[@paulcarroty reported success on one UT01C](https://github.com/kralonur/kws-x1-standalone-rs/issues/20)
([board comparison in Japanese](https://tomoca2.hatenablog.com/entry/2026/04/04/172251)).
That doesn't verify other revisions. If you can't confirm a match, don't flash.

> [!IMPORTANT]
> **Already using Charging Logs?** Before updating,
> [back up every file on the CHARGE LOG drive](#export-to-a-computer),
> including the CSVs. Updating from v0.13.x or earlier can overwrite recordings.
> New firmware [can't export those older PD logs](docs/meter-guide.md#upgrading-from-older-firmware).

Download **both** the firmware and the desktop flasher. Open **Assets**
on the newest release in each list. You don't need Rust or Python.

| Stable 0.x releases | Files to download |
| --- | --- |
| [Firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases?q=tag%3Afirmware-v0+prerelease%3Afalse) | `firmware.X1C` and `SHA256SUMS` |
| [Flasher](https://github.com/kralonur/kws-x1-standalone-rs/releases?q=tag%3Aflasher-v0+prerelease%3Afalse) | The archive for Linux x64, Windows x64 or macOS (Intel or Apple silicon) and its `.sha256` file |

Two-stage firmware (v0.13.0 onward) requires **flasher v0.3.1 or newer**.
One command handles both stages. No manufacturer flag or manual reconnect is needed.

1. **Check offline.** Follow the [flashing guide](docs/flashing.md)
   ([online copy](https://github.com/kralonur/kws-x1-standalone-rs/blob/main/docs/flashing.md)
   for flasher archives). Verify both checksums and run the flasher with
   `--dry-run` and the exact lowercase `firmware.X1C` hash from `SHA256SUMS`.
   Look for `Image verified` and `Dry run: no device was opened and nothing was written.`
   This checks the file, not your hardware.
2. **Enter the bootloader.** Disconnect everything from the meter's output.
   Hold **Back + OK** while connecting one meter to your computer over USB.
3. **Install.** Run the same command without `--dry-run`. **Keep USB connected
   until Overview appears.** A blank backlit screen is normal. The meter
   can still be writing after `Transfer complete`.
4. **Verify the update.** Check that `VERSION` under
   [Info → System](docs/meter-guide.md#17-system) matches the firmware
   you installed before connecting a load.

[All releases](https://github.com/kralonur/kws-x1-standalone-rs/releases) · [USB permissions](docs/flashing.md#download-and-prerequisites) · [Recover an interrupted update](docs/flashing.md#recover-from-an-interrupted-update) · [Return to stock](docs/flashing.md#going-back-to-stock)

## Charging logs

From Overview, press **Back** and open **Settings → Charging Logs** to
start or stop recording.

| [Settings](docs/meter-guide.md#settings) | [Charging Logs](docs/meter-guide.md#charging-logs-menu) |
| :---: | :---: |
| <a href="docs/meter-guide.md#settings"><img src="pictures/settings_screen.webp" width="384" alt="Rendered Settings menu with Charging Logs below Calibration"></a> | <a href="docs/meter-guide.md#charging-logs-menu"><img src="pictures/charging_logs_screen.webp" width="384" alt="Rendered Charging Logs menu showing Recording with Stop Recording selected"></a> |

- **[Record a session](docs/meter-guide.md#charging-logs):** Hold **Left + Right**
  for half a second. Look for `REC` on Overview. Repeat to stop.
- **[Save a snapshot](docs/meter-guide.md#page-snapshots):** Hold **OK + Right**
  for half a second. Wait for `SNAPSHOT SAVED`. This also works when recording
  is off (firmware v0.14.0 or newer).

### Export to a computer

1. If recording, stop and wait for `REC` to disappear. Unplug the meter,
   disconnect its output and set the slider to **OFF/PASS**.
2. Hold **Left + Right** while connecting to a 5 V computer USB port with
   a data cable. Look for `USB LOG EXPORT` and the read-only **CHARGE LOG**
   drive. **Back + OK** starts the bootloader instead.
3. Copy `STORAGE.BIN` for all saved sessions and snapshots, or a single
   `VI*.CSV` or `PD*.CSV` for one log. **For a backup, copy the entire drive.**
4. Eject the drive, then drop your copy of the file into the **[web viewer][viewer]**.

[USB export help](docs/web-viewer.md#if-something-is-missing) · [Storage limits and clearing](docs/meter-guide.md#when-storage-fills-up) · [Export a ZIP](docs/web-viewer.md#what-you-can-view-and-save) · [Run the viewer locally](docs/web-viewer.md#run-locally)

## Documentation

- [Meter guide](docs/meter-guide.md): buttons, modes, [saved settings](docs/meter-guide.md#what-is-saved) and [Charging Logs screens](docs/meter-guide.md#charging-log-screens).
- [Charging protocols](docs/protocols.md): charger tests and [returning to PD after SCP](docs/protocols.md#returning-to-pd-after-scp).
- [Development](docs/development.md): [build and validate](docs/development.md#build-and-validation), package releases and test on hardware.
- [Report an issue](https://github.com/kralonur/kws-x1-standalone-rs/issues): include the firmware version, setup and steps to reproduce.

[viewer]: https://kralonur.github.io/kws-x1-standalone-rs/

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
