# Meter guide

[Project home](../README.md) · [Flashing](flashing.md#flashing) · [Charging protocol details](protocols.md)

- [Using the meter](#using-the-meter): controls, modes, pages and saved settings
- [Charging Logs](#charging-logs): recording, [USB export](#export-to-a-computer), and clearing
- [Page snapshots](#page-snapshots) and the [Web Viewer](web-viewer.md)
- [Screens](#screens): screenshots and field reference
- [Features](#features) and [limitations](#limitations)

## Using the meter

### Buttons

| Button | Short press | Hold |
| ------ | ----------- | ---- |
| Left / Right | previous / next group, or tab once in a group's tabs; on a framed value, change it; while scrolling, scroll | held, repeats wherever it changes a value or scrolls; moving between groups and tabs stays one step per press |
| OK | go into the group's tabs; on a tab, select, confirm, scroll or start (see each page) | 0.5 s: page action (cable query, full charger scan); on Overview, Energy and Graph, a fill sweeps left to right and resets the page once full (about 1 s); let go earlier to cancel |
| Back | up one level: cancel the edit or scroll, leave the tabs; from a group, back to the overview; on the overview, open the settings | – |
| Left + Right | – | 0.5 s: start or stop Charging Logs recording; held while plugging into a PC in **OFF/PASS**: mount the read-only **CHARGE LOG** USB drive |
| OK + Right | – | 0.5 s: save a [page snapshot](#page-snapshots) |

The pages sit in three groups: **Monitor** (Overview, Lines, Energy, Graph, Ripple), **Trigger**
(PD Profiles, PPS, AVS, QC 2.0, QC 3.0, SCP, FCP, AFC) and **Info** (PD Session, Charger, Cable,
System). The header shows the group's tabs as a strip, each in a colour no
other tab in its group has; a protocol family (PD, PPS and AVS; QC 2.0 and
QC 3.0; SCP and FCP) shares a hue in different tones, and AFC has a blue of
its own. The protocol cards and Overview badge use the corresponding colour.
The shown tab is named; the others fold to thin bars. A dot per group sits on
the right. The shown tab marks what
Left/Right move: a bar beside its name and lit dots for groups (the hint row
reads `< > groups  OK tabs`), an underline for tabs, and a filled tab once the
page itself has them (choosing, editing or scrolling). A group comes back on
the tab it last showed.

Wherever a voltage, current or power has its own card or trace, it is
yellow, cyan or green on every page; charge (Ah) is cyan and energy (Wh)
green. Two exceptions: Lines gives each line its own colour, and the voltage
lists (PD Profiles, QC 2.0, FCP, AFC) colour each voltage from cool to warm.

Holding **Back** and **OK** while plugging into a computer starts the
bootloader instead (see [Flashing](flashing.md#flashing)).

### Modes: sink or passthrough

The slider is read once at power-up. To change mode, move it and plug the
meter in again.

- **Sink** (`PC13:0 SINK MODE` on the PD session page). The meter is the PD
  sink: it negotiates with the charger itself, starting at 5 V, and you pick a
  fixed, PPS or AVS voltage. **Whatever is plugged into the other side gets that
  voltage**, so only raise it for a device or load that accepts it.
- **Passthrough** (`PC13:1 PASSTHROUGH`). The meter turns its own CC
  pull-downs off and sits between a charger and a device, which negotiate with
  each other as through a plain cable. The meter measures and logs their PD
  messages; it never sends, never acknowledges and never resets. Available
  tabs are Overview, Lines, Energy, Graph and Ripple in Monitor, and PD Sniff
  and System in Info. Settings remain available; the Trigger group is hidden.

### Ways to connect

- **Plug straight into a charger** (sink). The charger shows Rp on both CC
  pins, so the meter knows nothing is in between. The charger caps the offer
  at 3 A because no cable vouches for more; the charger page's full scan ends
  in the [5 A cable test](protocols.md#full-charger-offer-and-5-a-without-a-cable) to see
  the full offer.
- **Through a cable** (sink). The charger on either side, through a cable. A
  5 A cable answers the charger itself, so the offer is already the full one.
  The cable page can read the cable's e-marker.
- **Between a charger and a device** (passthrough). The overview shows the
  power flowing, and the PD Sniff page lists their messages.
- **A port without PD** (computer USB-A, or Type-C without PD). The meter
  measures at 5 V; the PD session page reports no capabilities, and the
  PD Profiles page shows `NO PD CHARGER`.

Current is shown as a magnitude; chevrons in the overview's protocol strip
point the way it flows (they follow the screen rotation).

### Pages

| Page | Shows | Buttons |
| ---- | ----- | ------- |
| **Overview** | voltage, current, power; the highest of each since boot while a live page shows (`MAX`); protocol (`USB`, `TYPE-C`, `PD 2.0`, `PD 3.x`, `PPS`, `AVS`, `QC 2.0`, `QC 3.0`, `FCP`, `FCP/SCP`, `SCP`, `AFC`, `DIVIDER`, `1.2V DCP`, `BC1.2`) with the CC pin and contract; flow chevrons; heartbeat dot; `REC`/`REC V/I`/`LOG FULL` badge when logging | hold OK: reset `MAX`; Back: settings; hold Left + Right: toggle recording |
| **Lines** | D+, D-, CC1 and CC2 voltages | |
| **Energy** | charge (Ah), energy (Wh) and the time since the last reset; how the totals are kept | hold OK: reset the totals |
| **Graph** | power, voltage or current over the last 1, 2, 5 or 10 minutes; the latest second's and the window's highest voltage, current and power | OK, Left/Right choose power, voltage or current, OK, Left/Right change the window, OK done; Back closes; hold OK: clear the graph |
| **Ripple** | bus ripple waveform, smoothed peak-to-peak voltage, mean-removed RMS and nominal time per division | OK focuses the time per division; OK moves to the vertical scale, then run/hold; Left/Right change the one in `< >`; hold OK: restore the defaults; Back exits |
| **PD Profiles** | the charger's fixed profiles, `ACTIVE` on the one in force; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right to choose, OK requests it, Back cancels; in `LEGACY MODE` OK switches back to PD |
| **PPS** | the charger's PPS ranges, the set voltage and current limit, the live output; `ACTIVE` or `NOT APPLIED`; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right voltage (20 mV, 100 mV held), OK, current limit (50 mA, 250 mA held), OK requests; in `LEGACY MODE` OK switches back to PD |
| **AVS** | the charger's eligible SPR and EPR AVS ranges, the set voltage and the current the meter asks for at it, the live output; `ACTIVE` or `NOT APPLIED`; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right voltage (100 mV, 500 mV held), OK requests; in `LEGACY MODE` OK switches back to PD |
| **QC 2.0** | 5, 9, 12 and 20 V and `OFF`, unverified voltages greyed out, the status on its row; under a PD contract only `PD MODE` | OK tests the charger, then opens at 5 V with the choice open (under a PD contract it first switches the charger out of PD); Left/Right choose, OK requests and closes the choice, Back closes it; the request stays in force on other screens until `OFF` |
| **QC 3.0** | the step range, the set voltage, VBUS, D+ and D−; under a PD contract only `PD MODE` | OK tests the charger, then starts continuous mode at 5 V (under a PD contract it first switches the charger out of PD); Left/Right move it by 0.2 V (repeats held); OK or Back closes it; the steps stay in force on other screens until `OFF` on QC 2.0 |
| **SCP** | identification, then the set voltage and current limit, the live output; `ACTIVE`, `SETTING`, `STOPPING` or `FAILED` | OK starts the first test; with complete ratings, OK, Left/Right voltage (20 mV, 100 mV held), OK, current limit (50 mA, 250 mA held), OK applies; Back cancels an edit, then leaves the page with the output still in force; hold OK: stop the output, or rescan when none runs; PD must stop first |
| **FCP** | identification, then the voltages the charger lists and `OFF`, the status on the requested row (`WAIT`, `SETTING`, `ACTIVE`, `STOPPING`); under a PD contract only `PD MODE` | OK tests the charger, then opens the choice at the voltage in force, else the first; Left/Right choose, OK requests and closes the choice, Back closes it; the request stays in force on other screens until `OFF`; hold OK: stop the output, or rescan when none runs; PD must stop first |
| **AFC** | identification, then 5 V, 9 V, 12 V and `OFF`, the status on the requested row; under a PD contract only `PD MODE` | as FCP |
| **PD Session** | sink: session state, CC levels, the source's offer and the port check (a dual-role device's sink PDOs and identity). Passthrough: CC pin, Rp level and the latest PD messages | OK to scroll; hold OK: port check (drops to fixed 5 V first, PD 3.x only) |
| **Charger** | the offer (`*` = needs a 5 A cable), the charger's identity, maker and peak ratings, power status and source info, the battery of a power bank or a phone powering the meter, QC, SCP, FCP and AFC results | OK to scroll; hold OK: full scan (Quick Charge, SCP/FCP identification, AFC voltage tests, PD, EPR, and the 5 A cable test with the plug in the charger) |
| **Cable** | the cable's e-marker: a readable summary (type, speed, rating, length, alt modes, maker), identity, ratings, status and modes | OK to scroll; hold OK to read the e-marker (drops to fixed 5 V first) |
| **System** | serial number, firmware version, estimated meter temperature, I2C bus state and counters, frame and button timing, stack use, `LAST RESET:` cause | OK to scroll |
| **Settings** | `BRIGHTNESS` (5 levels, 60% at first), `SCREEN TIMEOUT`, `ROTATION` (`AUTO` follows the tilt sensor, `NORMAL`, `FLIPPED`), `ENERGY MEMORY`, `TIMER`, `CALIBRATION` and `CHARGING LOGS` when available | Left/Right row, OK change it, Left/Right value, OK or Back done |

The selector pages only show the offer until a sink session has one. A
profile is requested only after the final OK; Left/Right alone just preview.

The heartbeat dot blinks while the meter runs. **Red means the sensor bus is
closed**: readings stop (`--.--`), and the System page says why. That happens
after a bus error, or after a failed PD session left the PD controller in an
unknown state. A port without PD does not close it.

### What is saved

Brightness, screen timeout, rotation, the energy-memory interval, timer mode, calibration and
the Charging Logs recording switch are saved to flash once you finish changing
them, and come back at the next
power-up, as does the mode the meter restarts the
charger into (full scan, cable test, Quick Charge). The chosen profile is not:
every boot starts at 5 V. `MAX` values live until reset or power-off.

Settings reuse two 8 KiB sectors automatically. Most changes append one
8-byte record. When there isn't room, the meter copies the current settings
and calibration to the other sector and verifies the copy before switching.
The previous copy stays intact until the next rollover. No manual clearing is
needed. Standalone detection results stay in RAM; only scans that continue
across a restart save their results.

The meter reads older settings. For the second sector it prefers blank space,
then redundant settings, then an old **firmware diagnostic log** in a normal
build. This does not clear Charging Logs, page snapshots or energy totals.
If no safe second sector is available, a full store keeps changes only until
power-off. A PD-silent restart requires space to clear it later. If older
firmware left a request without that space, the meter starts normally and
tries to save the clear. Older firmware does not understand which copy is
newest after rollover, so downgrading can restore stale settings.

**Energy memory** defaults to **Off**: Ah/Wh and the time reset at every restart and no totals
are written. Choose **5s, 10s, 30s or 60s** to restore the latest checkpoint and
continue counting across restarts. Checkpoints are attempted at every interval.
Changing an enabled interval or enabling memory also checkpoints current totals;
resetting on the Energy screen clears
the counters and the time and checkpoints the reset when memory is enabled.
Checkpoints from earlier builds, which kept no time, are carried over once at
boot with the time at zero.
Turning memory off leaves current totals on screen, but the next boot starts at
zero. Re-enabling it uses the current run, not an old checkpoint.

Energy uses a separate rotating two-sector journal, spreading erase wear and
keeping the previous complete checkpoint during rollover. Power loss can lose
usage since the last successful save; interrupted writes are ignored on boot.
On boot, before protocol tasks start, the firmware automatically migrates old
project diagnostic logs found in the reserved energy pair (`0x78000`, `0x7a000`).
It discards only those logs, commits migration intent before erasing, and resumes
an interrupted migration on a later boot. Settings, logs outside that pair,
firmware and the bootloader are not cleared. This one-time migration may also
run with Energy memory Off; it is not a recurring boot erase. Blank or already
initialized pairs need no cleanup. Unknown data is never treated as unused.

The stock firmware may have left its own Ah/Wh counter in that pair. Turning
Energy memory on erases that old counter to make room. It stays while Energy
memory is off, and this firmware never shows it.

On the Energy screen, `flash taken` means the reserved sectors contain unrecognized data or
settings this journal cannot claim, and `save failed` means a write or erase failed.
In either case totals are RAM-only and remain usable until power-off. Writes
stop after a flash error for that boot. Settings also show `SETTINGS AREA FULL`
or `SETTINGS WRITE FAILED` instead of silently promising that a failed change
was saved. On System, the read-only **FLASH STORAGE** section shows sector
headers and erased-word counts (`FREE 0800` means an entirely blank sector).
`ERR` reports the last failing operation this boot: `01` write-mode error, `02`
window protection, `04` size/alignment, `08` read-back mismatch, `20` bus collision,
`40` rejected software check, or `80` verification failure; flags may combine.
`AT` is that operation's start address. No error flag alone authorizes an erase.
Neither the bootloader nor its boot-swap sector is touched.

**Shorter intervals wear flash faster.** Each energy sector holds 136 checkpoints.
At the datasheet's minimum 10,000 erase cycles, two-sector rotation gives roughly
2.72 million checkpoints: about **157 days at 5s** or **5 years at 60s** of continuous
running. These are endurance estimates, not guarantees. Runtime sector
erase pauses execution for up to roughly 20 ms; live PD timing needs hardware
validation before treating an energy-memory build as qualified.

## Charging Logs

Published firmware starting with v0.13.0 includes Charging Logs. Firmware
v0.14.0 added compressed PD logs and page snapshots. Recording is off on a
fresh install.

From Overview, press **Back**, then open **Settings → Charging Logs** to start
or stop recording. Holding **Left + Right** for 0.5 s is a shortcut. Overview
shows `REC` while recording, and **Info → System → Charging Logs** shows saved
sessions and storage status. See the [Charging Logs screens](#charging-log-screens).

Recording stays enabled until you press Stop. After a mode restart or power
loss, a normal boot starts a new session. The CSV times are relative to the
start of each session, not the wall clock. In OFF/PASS, the logger can buffer
passive PD packets while the display starts. A planned mode restart saves
pending readings first; a sudden power cut keeps only data that reached flash.
The last unwritten PD block can hold about a minute of steady traffic, or a
longer stretch of sparse traffic. If the menu shows `SETTINGS NOT SAVED` after
Start or Stop, the switch may revert on reboot. Export mode is read-only and
does not start a session.

### Export to a computer

1. If recording, stop it and wait for the `REC` badge to disappear. This saves
   pending measurements and PD data rather than losing them at power-off.
2. Unplug the meter, disconnect anything from its output, and set the slider
   to **OFF/PASS**. Hold **Left + Right**, then plug the meter into a 5 V USB
   port on your computer with a data-capable cable. This is not **Back + OK**,
   which starts the bootloader.
3. The meter shows `USB LOG EXPORT` and mounts a read-only drive named
   **CHARGE LOG**. Copy `STORAGE.BIN` to your computer. Before clearing logs or
   updating firmware, keep a copy of all the files on the drive. Eject the drive
   when you're done and unplug the meter to leave export mode.
4. Open your copy of `STORAGE.BIN` in the [Web Viewer](web-viewer.md). One file
   gives you all saved sessions and snapshots; you can also open an individual
   CSV. No files are uploaded.

If you see `USB EXPORT BLOCKED!` in red, no drive has started. Unplug the meter, set
the slider to **OFF/PASS**, and reconnect to a 5 V computer USB port while
holding **Left + Right**. Moving the slider alone does not retry export.

### Exported files

- `VIssss02.CSV`: `session,elapsed_ms,avg_voltage_mV,avg_current_mA,min_voltage_mV,peak_current_mA`.
  The first nonempty one-second window is kept. Later windows are kept when a
  voltage field changes by at least 100 mV or a current field by at least
  100 mA from the last saved window, or after 60 seconds. INA226 readings
  already average about 141 ms; the minimum voltage and signed largest-magnitude
  current describe observed readings and may come from different moments.
- `PDssss01.CSV`: `session,elapsed_ms,event_tag,raw_u32`. Only sessions with
  retained passive PD traffic/events get a PD file. Known routine SOP packets
  are omitted.
- `STATUS.TXT` shows storage use. `No clean-stop marker` describes the log
  format; it does not mean that recording stopped with an error.
- `STORAGE.BIN` is a copy of the log journal (40 KiB). It contains
  the saved sessions and snapshots. `firmware.X1C` is a different file used
  for flashing.

### When storage fills up

If the PD log runs out of room, Overview shows `REC V/I`: the PD file ends
early but voltage/current recording continues. A new session can also
record voltage/current alone if only that stream has space. `LOG FULL` means
recording is enabled but cannot continue: voltage/current storage is full or
the 32-session limit was reached. Copy the files off first. To clear the logs,
disconnect the output and boot normally in **OFF/PASS** at 5 V.
With recording stopped, choose **Settings → Charging Logs → Clear Logs**,
then hold **OK** alone for two seconds. Back cancels. Only recognized charging
log sectors are erased; unknown data is kept and can still limit capacity.
You can start a new recording without unplugging.

### Upgrading from older firmware

Firmware v0.16.1 uses the same charging log format and storage area as
v0.14.0 through v0.16.0. Use the current [Web Viewer](web-viewer.md) to
see the new charger diagnostics in saved snapshots.
If you're upgrading from v0.13.x or earlier, the update can overwrite log
data because the first of the six original log sectors now holds code.
Firmware v0.14.0 and newer cannot export PD logs recorded before that change.
Older versions cannot export compressed PD logs.

Copy the whole drive **before updating**. If legacy PD sectors remain,
**Info → System → Charging Logs** shows `OLD LOG FORMAT - CLEAR` and
`STATUS.TXT` lists them as `PD OLD`. Clear logs only after verifying your backup;
this also erases saved snapshots.

### Page snapshots

On any page, hold **OK + Right** for 0.5 s to save what the screen shows. On
Overview, Lines, Energy, PD Profiles, PPS, AVS, QC 2.0, QC 3.0, SCP, FCP, AFC,
Settings and Calibration it saves the values the page shows (readings, peaks,
protocol, offer, charger findings, settings). On an Info page (PD Session,
Charger, Cable or System) it saves every row of the list, including the rows
scrolled out of view. Graph and Ripple save the text on screen: every string
with its position, font and colour. Wait for `SNAPSHOT SAVED` before
unplugging. The snapshot saves what the page knows at that moment: for charger
or cable results, hold OK first to run the scan and wait for it to finish.
Snapshots work whether or not recording is on and are not counted as sessions.
A snapshot only takes a new log sector when another
sector stays free for recording; otherwise the meter shows `LOGGER FULL - EXPORT`.
Clear Logs erases snapshots too.

Snapshots are stored compressed in `STORAGE.BIN`. `STATUS.TXT` lists the
sectors they occupy as `SNAPSHT`. Open `STORAGE.BIN` in the
[Web Viewer](web-viewer.md) to browse and download snapshots, or run this
command from the repository root:

```sh
cargo run -p log-viewer --example screens --locked -- snapshots /path/to/STORAGE.BIN snapshots
```

Each snapshot becomes `snapshot_NNN.webp` and `snapshot_NNN.txt`. For pages
saved as values and for Info pages, the picture is the screen as the meter
showed it, drawn from the saved values by the same page code. For an Info page,
`snapshot_NNN_full.webp` is also the whole list as one tall picture, and the
text has all its rows. For Graph and Ripple, the picture has the screen's text in
place, without frames, graph lines or bars. Apart from Info pages, the text
file lays the page's strings out by line. The tool creates the output directory
if needed and skips damaged or unsupported snapshots.

Each snapshot records its firmware version and, when available, its build
commit. The command uses only the renderer from your current checkout; it
warns if a recorded commit differs. To use a matching renderer, verify the
recorded commit is one you trust, check it out yourself, and run the command
there. Add `--commit <hash>` after the output directory to select only that
commit's snapshots; the flag does not change checkouts. Snapshots without a
clean commit can still be redrawn where supported, but a matching layout is
not guaranteed.

## Screens

[Charging Logs](#charging-log-screens) · [Sink mode](#sink-mode) · [Passthrough mode](#passthrough-mode)

Screens are grouped by mode and tab order. Each one gives a
screenshot, what the screen is for, each field it can show, then its hint
row (the bottom line). `-` or `--.--` in a field means "not known yet".
Hexadecimal values are raw register or message contents, shown for
diagnosis.

While Left/Right move between groups, every hint row reads
`< > groups  OK tabs`. The scrolling screens (PD Session, Charger, Cable,
System, PD Sniff) share one hint row: `< > tabs  OK scroll`, then
`< > scroll  OK done` while scrolling, or `< > tabs  BACK groups` when
everything fits on one screen. PD Session, Charger and Cable add their hold
action, `hold OK scan` or `hold OK read`, which replaces `BACK groups` when
everything fits. PD Session shows it only when a port check can run: after
a PD 3.x charger's offer, and not during the 5 A cable test.

Every hint row lists its buttons in the same order: Left/Right first, then
OK, then a hold or Back, then any note, so on a tab it always starts with
`< > tabs`.

The firmware's own renderer draws these screenshots. Values come from meter photos where available;
some values and states are illustrative. These are layout examples, not
hardware validation. To regenerate the gallery from the repository root:

```sh
cargo run -p log-viewer --example screens --locked -- pictures
```

### Charging Log screens

#### Charging Logs menu

<img src="../pictures/charging_logs_screen.webp" width="480" alt="Charging Logs menu with Stop Recording selected">

Opened from **Settings → Charging Logs** (Back on Overview).

- **`START RECORDING` / `STOP RECORDING`**: toggles recording and saves the
  switch to flash so recording resumes in a new session after a reboot until
  stopped.
- **`CLEAR LOGS`**: selecting the row shows `STOP RECORDING FIRST` or
  `RESTART IN OFF/PASS AT 5V` if clearing is blocked. Erasing flash pauses
  the processor, so the meter must boot without an active PD sink. Moving
  the switch after boot is not enough. Once ready, press **OK** to open
  `ERASE ALL CHARGING LOGS?`, then hold **OK** alone for 2 s to erase
  recognized log sectors, or press **Back** to cancel.
- **Status line** (cyan): current logger state, such as `READY`, `RECORDING`,
  `RECORDING STOPPED`, `PD FULL - VI RECORDING`, `VI STOPPED - PD FULL`,
  `LOGGER FULL - EXPORT`, or a storage error.
- **Footer line**: `Hold LEFT + RIGHT to start/stop`, or `SETTINGS NOT SAVED`
  if saving the recording switch to flash failed.
- **Hint row**: `< > choose  OK select  BACK exit`, or
  `Hold OK 2s to erase  BACK cancel` on the erase confirmation screen.

#### Overview while recording

<img src="../pictures/recording_overview_screen.webp" width="480" alt="Passthrough Overview with the REC badge">

When Charging Logs is active or full, Overview shows an orange badge at the top
right:

- **`REC`**: voltage/current (and passive PD in passthrough) are recording.
- **`REC V/I`**: PD log storage is full, while voltage/current recording
  continues.
- **`LOG FULL`**: recording is enabled, but voltage/current storage is full or
  the 32-session limit has been reached.

### Sink mode

#### 1. Overview

<img src="../pictures/overview_screen.webp" width="480" alt="Overview screen">

This is the **Overview** screen (tab `OVERVIEW` in Monitor): the live bus
readings in outlined cards, each named on its top edge, and the protocol in
use in the `PROTOCOL` strip along the bottom. The meter starts on it.

- **`VOLTAGE`**: bus voltage, in volts. `--.--` until the first reading, or
  while the sensor bus is closed.
- **`CURRENT`**: current in amperes, as a magnitude, whichever way it flows.
- **`POWER`**: voltage × current, in watts.
- **`MAX`**: the highest voltage, current and power seen since power-up or
  the last reset, counted while the overview, the graph or a Trigger page
  shows (the pages with live readings). Hold OK: the card fills from left
  to right and the values reset once it is full; let go earlier to keep
  them.
- **Protocol** (left in the `PROTOCOL` strip, which takes its colour): the
  first of these that applies.
  - `QC 2.0`: this meter's fixed request after VBUS moved halfway to the
    target. A steady 5 V alone does not establish QC 2.0.
  - `QC 3.0`: this meter's requested step voltage (`7.40V`), not a
    measurement. Check VBUS on the QC 3.0 page.
  - `PD`: the charger sent an offer, or the meter heard PD traffic but
    could not decode the contract (`contract ?`).
  - `PD 2.0` / `PD 3.x`: fixed PD contract and the revision family in the
    message header. For the exact revision, see `REV` on the Charger page
    when the partner answers Get_Revision.
  - `PPS`: a PPS contract.
  - `AVS`: an SPR AVS contract.
  - `QC 2.0` / `QC 3.0` again: Quick Charge another device drives, read from
    D+/D-. A raised request counts once the output moved past halfway to
    it; continuous mode shows `continuous`.
  - `FCP` / `SCP` / `FCP/SCP`: single-wire data another device sends on
    D-. The meter decodes each transaction from D-'s edges, checking its
    framing, parity and CRC. A register only one protocol uses names it
    (`FCP` or `SCP`), and an accepted voltage write shows the output it
    asked for (`9V`) while VBUS is near it; otherwise the status is
    `D- data`. `FCP/SCP` means
    only the identification registers both share were seen, or the traffic
    was only suspected from line-voltage samples. Decoding stops while this
    meter drives D+/D- itself and during each line scan, which waits for a
    gap between transactions. What was decoded stays until D+ goes idle.
    SCP identification was seen from a real tablet and charger; the
    requested voltage is not yet checked on hardware.
  - `SCP`: this meter's read-only SCP check verified the charger's type
    registers and VBUS is at the default 5 V (`detected, 5V`). It is
    evidence of support, not an SCP output contract. Once this meter's SCP
    output is applied and followed, `SCP` shows its setpoint and current
    limit instead (e.g. `9.00V 2.00A`), and once this meter's FCP or AFC
    request is followed, `FCP` or `AFC` shows its voltage (e.g. `9V`).
  - `TYPE-C`: Type-C current advertisement without PD (1.5 A or 3 A).
  - `DIVIDER`: a port telling its current by fixed D+/D- voltages (TI
    TPS2514 datasheet, section 8.3.3): D+ 2 V and D- 2.7 V for a 5 W adapter
    (`5V 1.00A`), 2.7 V and 2 V for 10 W (`5V 2.00A`), 2.7 V on both for
    12 W (`5V 2.40A`).
  - `1.2V DCP`: 1.2 V on both lines, which some tablet chargers use
    (section 8.3.4); no rating is published. Both this and `DIVIDER`
    require a measured 4.5–5.5 V on the bus.
  - `BC1.2`: a dedicated charging port with D+ shorted to D- (`5V
    shorted`). Only the Quick Charge test can see the short, so this shows
    after it ran.
  - `USB`: plain USB power (Type-C default current, or no Type-C at all).
  - `NONE`: no source identified yet.
- **Status text** after the protocol, in white: the CC pin in use (`CC1` or `CC2`),
  then one of `no source`, `5V default`, `5V 1.50A`, `5V 3.00A`,
  `offer, 5V`, `contract ?`, the contract (for example `9V 3.00A`), or the
  Quick Charge and port values above.
- **Chevrons** `< < <` or `> > >` (in the strip): the direction current
  flows, drawn above a small threshold. One is lit at a time, stepping the
  way the current flows every half second. They follow the screen rotation.
- **Heartbeat dot** (right end of the strip): blinks while the meter
  runs; red when the sensor bus is closed (see the System screen).
- **Hint row**: `< > tabs  hold OK reset`.

#### 2. Lines

<img src="../pictures/lines_screen.webp" width="480" alt="Lines screen">

This is the **Lines** screen (tab `LINES` in Monitor): the voltages on the
USB data and configuration lines, read by the MCU's own ADC against its
internal reference, independently of the bus sensor and the PD controller.
The lines are sampled while Lines, Overview, Ripple, System or a Quick Charge,
SCP, FCP or AFC page shows, or while a legacy-protocol request runs. Only
System scans include the meter-temperature input.

- **`D+`** / **`D-`**: the USB 2.0 data lines, in volts. Chargers that
  identify themselves on these lines (BC 1.2, Apple and similar dividers) show
  their levels here.
- **`CC1`** / **`CC2`**: the Type-C configuration channels, in volts. The pin
  in use carries the Type-C pull-up/pull-down level; a cable's VCONN shows on
  the other one. In sink mode that level is a bit over half of what another
  tester shows (see [Limitations](#limitations)).
- `-.--`: no reading yet, or the last ADC scan failed.
- **Hint row**: `< > tabs  approximate`. The internal reference was
  measured on one unit, and another unit's may differ by a few percent (see
  [Limitations](#limitations)).

#### 3. Energy

<img src="../pictures/energy_screen.webp" width="480" alt="Energy screen">

The **Energy** screen (tab `ENERGY` in Monitor, after Lines) shows, in three
outlined cards, **CHARGE** in Ah and **ENERGY** in Wh, with three decimals, and
**TIME** since the last reset (`h:mm:ss`). It counts current magnitude in either direction, sampling
voltage/current every nominal 100 ms regardless of the shown page. Failed
samples and gaps over one second are not extrapolated. By default, time counts
while the meter runs, including through missing readings. The Settings `TIMER`
option can instead count only active time: intervals with readings at both ends
above 0.2 W in either direction, matching the stock firmware's power threshold.
Missing readings and gaps over one second do not count in active mode. Counters
and time continue from saved totals only when energy memory is enabled; changing
timer mode does not reset the accumulated time.

The hint row ends with how the totals are kept: `RAM only`, `save 5s` (the
checkpoint interval), `flash taken` or `save failed`, for example
`< > tabs  hold OK reset  save 5s`. To start fresh, hold OK: the cards fill
from left to right and reset once full.

#### 4. Graph

<img src="../pictures/graph_screen.webp" width="480" alt="Graph screen">

The **Graph** screen (tab `GRAPH` in Monitor, after Energy) plots power
(at first, green), voltage (yellow) or current (cyan) over the last
`1 MIN`, `2 MIN` (at first), `5 MIN` or `10 MIN`, newest on the right. Each second is the average of its readings; where a window has
more seconds than the plot has pixels, a column shows the highest second it
covers, so a short peak stays visible.

- **`NOW/MAX`** (a card above the plot): for voltage, current and power,
  the last full second's value, then the highest within the window, each on
  its own, e.g. `9.01/9.10V  2.98/3.02A  26.85/27.40W`.
- **Scale**: from zero to a round number at least 10% above the plotted
  quantity's `MAX` (1, 1.2, 1.5, 2, 2.5, 3, 4, 5, 6 or 8 times a power of
  ten: 22 W shows on a `25W` scale, 9 V on `10V`), named in grey at the top
  left of the plot.
- **Trace and window** (top right of the plot): `POWER  2 MIN`, the trace in its
  colour. OK opens the trace (`< POWER >`): Left/Right choose power,
  voltage or current. OK moves to the window (`< 2 MIN >` in cyan):
  Left/Right change it. OK again, or Back at either step, closes. Both last
  until a restart.
- A second without a reading leaves a gap.
- **Reset**: hold OK and the `NOW/MAX` card fills from left to right; once full,
  the history clears and the plot starts over. Let go earlier to keep it.
- **Hint row**: `< > tabs  OK choose  hold OK reset`, then `< > trace  OK time` and
  `< > time  OK done`.

The history is kept in RAM only (ten minutes, about 7 KB): it costs no
flash writes, and a restart clears it and comes back on the overview.

#### 5. Ripple

<img src="../pictures/ripple_screen.webp" width="480" alt="Ripple screen">

The **Ripple** screen (tab `RIPPLE` in Monitor, after Graph) captures fast
bus-voltage variations. Statistics cover 1024 samples; the plot shows at
most 640, so peaks can lie outside the visible trace.

- **`mV p-p`**: highest minus lowest sample, smoothed over the last 30
  captures (about 3 s): 65% their average, 35% their maximum, a blend
  recovered from the stock firmware. It restarts when the timebase changes
  or the capture resumes.
- **`RMS`**: ripple RMS with the capture's mean removed, not total bus RMS.
  An oscilloscope's RMS can include a nonzero mean and is not always directly
  comparable.
- **`V` / `A`**: live bus voltage and signed current, including during hold.
- **`AUTO` / `LOCK …mV/div`**: automatic (default) or fixed vertical scale,
  2–500 mV/div.
- **`~50us/div`**: nominal microseconds per division in scope steps of 20,
  50, 100, 200 and 500, clock-derived rather than measured or calibrated
  (the sampling lands within 1% of each step). 20 and 50 us/div show fewer
  samples at the top rate (about 0.9 MS/s at a 30 MHz ADC clock, 1.1 MS/s at
  37.5 MHz); the slower steps sample more slowly, down to about 160 kS/s at
  500 us/div. Ripple above half the sample rate aliases: the fastest steps
  can represent up to about 450 kHz, which covers typical charger switching
  frequencies (often around 65–130 kHz) but not the fastest chargers. The
  analog input's bandwidth is not characterized.
- **Spectrum** (purple, behind the trace): the whole capture's frequency
  content, from 0 at the left to half the sample rate at the right, heights
  relative to the strongest frequency (not a voltage scale). `1 2 3`, at the
  foot of their bars, mark the three strongest peaks; the top of the plot
  lists each one's frequency in kHz, strongest first. Frequencies come from
  the nominal sample rate, interpolated between FFT bins; at slow timebases
  higher ripple folds back (aliases) to a lower frequency, so use 20 or
  50 us/div to read switching frequencies.
- **Status**: `T` means a rising trigger was found, with hysteresis against
  noise. `CLIPPED` means an ADC rail was reached: amplitude is a lower bound.
  `OFF SCALE` means the scale cuts off peaks: a fixed one too small, or
  more than 1 V from the mean even at 500 mV/div. `NO REF` means ADC
  counts replace voltage scaling.

**OK** first focuses the time per division without freezing. Each further
**OK** moves to the next setting: time per division, vertical scale, then
`RUN`/`HOLD`. The setting **Left/Right** change is yellow, between `< >`.
Holding **OK** restores 50 us/div, auto scale and run; **Back** returns to
tab navigation.
`HOLD` freezes the trace, spectrum, statistics and voltage reference, but not
bus V/A. A different vertical scale redraws the held capture; a different
time per division starts a live capture, since the held one was taken at the
old rate. A hold lasts until another tab is shown; coming back starts live.

Ripple readings are not calibrated: accuracy under load, at other ripple
frequencies and the actual sampling cadence are not characterized.

#### 6. PD Profiles

<img src="../pictures/pd_profiles_screen.webp" width="480" alt="PD Profiles screen">

This is the **PD Profiles** screen (tab `PD PROFILES` in Trigger): the
charger's fixed profiles, to request one.

- **Each row**: voltage, the charger's maximum current at it, and that power
  in watts. The voltage is coloured from cool (low) to warm (high).
- **`ACTIVE`**: the profile in force now.
- **Frame**: the profile being previewed while choosing.
- **`NO PD CHARGER` / `plug in a PD source`**: the charger offered no
  fixed profiles.
- **`LEGACY MODE` / `PD is off for QC / SCP`**: this boot keeps PD
  silent for legacy protocols, so there is no offer. Press OK to return to PD.
  `PD RESTART` shows while the meter waits for the charger. If it says
  `Failed - reconnect charger`, unplug the meter from the charger and plug
  it back in. For diagnostics, save a PD Session snapshot before unplugging.
- **Scrollbar**: on the right edge when there are more than five profiles
  (an EPR charger's 28 V adds one); choosing scrolls the list.
- **Hint row**: `< > tabs  OK select a profile` (`< > tabs  OK select/scroll`
  with the scrollbar), then while choosing
  `< > choose  OK request  BACK cancel`. Before the charger's offer arrives it
  reads `< > tabs  waiting for the charger`; in `LEGACY MODE`,
  `< > tabs  OK switch back to PD`. While EPR is being entered or left, or after it
  failed, the PD screens show its state here instead: `EPR: entering mode`,
  `EPR: returning to SPR`, `EPR: cable not capable`, `EPR: VCONN failed`,
  `EPR: RDO bit missing`, `EPR: source unavailable`, `EPR: source PDO bit`,
  `EPR: unknown failure`, `EPR: not supported`, `EPR: timeout / bad reply` or
  `EPR: line busy, retry OK`.

#### 7. PPS

<img src="../pictures/pps_screen.webp" width="480" alt="PPS screen">

This is the **PPS** screen (tab `PPS` in Trigger): the charger's
programmable ranges, to request a voltage and current limit. If the charger
offers PPS up to 21 V, requests above 20 V within that range stay in SPR.
They do not require EPR mode.

- **`PPS RANGE`**: each PPS range the charger offers, a line each (the card
  takes one or two), for example `3.30-21.00V  5.00A`: the voltage range and
  the most current at any voltage in it. A PPS range states no power, so none
  is shown; multiplying the maxima would overstate a power-limited charger.
- **`SET VOLTAGE`**: the voltage to request, in 20 mV steps (100 mV while
  held), from the bottom of the charger's range (often 3.3 V) to its top.
  The arrows show it is the value Left/Right change.
- **`CURRENT LIMIT`**: the current limit to request, in 50 mA steps (250 mA
  while held).
- **`OUTPUT`**: the live voltage and current, then on the right the state:
  `ACTIVE` (this setting is the contract in force), `NOT APPLIED` (set but
  not requested yet), or empty.
- **`NO PPS` / `this charger offers no PPS range`**: nothing to set.
- **`LEGACY MODE`**: as on the PD Profiles screen.
- **Hint row**: `< > tabs  OK adjust PPS`, `< > volts  OK next: current`,
  `< > amps  OK request`, or `< > tabs  waiting for the charger`; in
  `LEGACY MODE`, `< > tabs  OK switch back to PD`.

#### 8. AVS

<img src="../pictures/avs_screen.webp" width="480" alt="AVS screen">

This is the **AVS** screen (tab `AVS` in Trigger): the charger's
adjustable voltage ranges (USB PD Tables 4.3 and 4.4), to request a voltage. Unlike PPS, the
charger does not limit the current: the meter asks for the most the range
allows at the set voltage. SPR AVS runs from 9 V, at most 100 W; EPR AVS from
15 V up to 30 V, at most 150 W and 5 A, and needs a real EPR cable.

- **`AVS RANGE`**: each AVS range, a line each, for example
  `9.00-20.00V  3.00A / 2.25A`: the SPR current up to 15 V, then above 15 V
  (only on a range that reaches 20 V); `15.00-30.00V  140W  EPR`: an EPR range
  capped at 30 V and its power, which the current at each voltage follows.
- **`SET VOLTAGE`**: the voltage to request, in 100 mV steps (500 mV while
  held), framed with arrows while Left/Right change it.
- **`CURRENT`**: the current the request asks for at that voltage.
- **`OUTPUT`**: as on the PPS screen.
- **`NO AVS` / `this charger offers no AVS range`**: nothing to set.
- **`LEGACY MODE`**: as on the PD Profiles screen.
- **Hint row**: `< > tabs  OK adjust AVS`, `< > volts  OK request`, or
  `< > tabs  waiting for the charger`; in `LEGACY MODE`,
  `< > tabs  OK switch back to PD`.

#### 9. QC 2.0

<img src="../pictures/qc2_screen.webp" width="480" alt="QC 2.0 screen">

This is the **QC 2.0** screen (tab `QC 2.0` in Trigger): Quick Charge 2.0
fixed voltages, to request one. It is laid out as the PD Profiles screen;
[Quick Charge](protocols.md#quick-charge) explains the switch out of PD, the test and
the requests.

- **Rows**: 5, 9, 12 and 20 V, then `OFF` (`plain USB`). Before the test
  20 V reads `Class B only`; after it an unverified voltage is greyed
  out with `not verified` (`needs Class B` on 20 V) and cannot be
  chosen. The choice is framed. The charger page lists the test's full
  result.
- **Status pill** on the row it concerns: `WAIT` (handshake), `SETTING`
  (waiting for VBUS), `ACTIVE` (output moved toward the request), `IGNORED`,
  `NO DCP` or `NO QC`. `IN RANGE` means the measured voltage matches without
  evidence of a transition, as when requesting 5 V at 5.09 V. `SENT` means
  the measurement is inconclusive. Select the same row again to recheck.
- **`PD MODE` / `the charger ignores QC under PD`**: a PD contract holds the
  charger.
- **`TESTING THE CHARGER`**: the test runs, with the step it is on
  (`Quick Charge handshake`, `asking for 9V`, `QC 3.0 continuous mode`,
  `QC 3.0 steps +0.40V`, `back to 5V`). It ends in `NO CHARGING PORT` /
  `D+ and D- are not shorted` or `NO QUICK CHARGE` / `D- stayed high` if the
  meter cannot verify entry. `CHARGER NOT READY` / `Try 2 of max 6, may restart`
  means the charger may still be trying PD: the meter tests again by itself,
  also after the charger restarts it. The SCP, FCP and AFC tests can show this
  too. In a full scan, `OK skip` leaves out the QC, SCP, FCP and AFC tests and
  goes on with PD: use it if the charger has none of them. Keep the load
  disconnected. Back cancels.
- **Hint row**: `< > tabs  OK choose a voltage`, then while choosing
  `< > choose  OK request  BACK cancel`, and `< > tabs  OK change` once a
  request runs. Until the charger follows it: `< > tabs  handshake`,
  `< > tabs  waiting for VBUS`, `< > tabs  OK change  output unchanged`,
  `< > tabs  OK change  no D+ D- short` or `< > tabs  OK change  D- stayed
  high`. Before the test `< > tabs  OK test charger, up to 20V`, during it
  `BACK stop  up to 20V on the output` (`BACK` once it failed); in
  `PD MODE`, `< > tabs  OK switch to QC, up to 20V`.

#### 10. QC 3.0

<img src="../pictures/qc3_screen.webp" width="480" alt="QC 3.0 screen">

This is the **QC 3.0** screen (tab `QC 3.0` in Trigger): Quick Charge 3.0
continuous mode, to set the output in 0.2 V steps. It is laid out as the PPS
screen; see [Quick Charge](protocols.md#quick-charge).

- **`STEPS`**: the step range the test found, else
  `3.6-12V by 0.2V  Class A` and `3.6-20V by 0.2V  Class B`.
- **`SET VOLTAGE`**: the output the steps aim for, framed with arrows while
  Left/Right move it.
- **`VBUS`**: the live bus voltage.
- **`LINES`**: D+ and D- as measured, to check the driven levels, then on
  the right the state: `WAIT`, `STEPPING`, `NO DCP` or `NO QC`. When all
  requested steps have been sent, `ACTIVE` means VBUS is less than half a
  step (0.1 V) from the target. `SENT` means no reading is available;
  `CHECK VBUS` means the measured output differs by at least half a step.
- **`PD MODE`** and **`TESTING THE CHARGER`**: as on the QC 2.0 screen.
- **`NO QC 3.0` / `the charger ignored the steps`**: the test found no
  steps.
- **Hint row**: `< > tabs  OK start at 5V`, then `< > 0.2V  OK done`
  while adjusting, and `< > tabs  OK adjust` once the steps run; the
  handshake, test and `PD MODE` hints as on the QC 2.0 screen, and `< > tabs`
  after `NO QC 3.0`.

#### 11. SCP

<img src="../pictures/scp_screen.webp" width="480" alt="SCP screen">

This is the **SCP** screen (tab `SCP` in Trigger): SuperCharge, to identify
the charger and set its output voltage and current limit. It is laid out as
the PPS screen; [SCP](protocols.md#scp) explains the test and the output control.

- **`SCP RANGE`**: the voltage range and highest current the charger
  reports, and its rated power when it reports one, for example
  `5.50-11.00V  3.00A  33W`.
- **`SET VOLTAGE`** and **`CURRENT LIMIT`**: the output to request, in the
  charger's own steps, framed with arrows while Left/Right change them.
- **`OUTPUT`**: the live output, with its state on the right: `ENTERING`,
  `SETTING` (waiting for VBUS), `ACTIVE`, `STOPPING` or `FAILED`. On a
  failure the reason replaces the reading.
- **`READ ONLY`**: the meter identified the adapter but cannot offer an
  output setting. `MAX VOLTAGE` and `MAX CURRENT` are ratings, not requests.
  The bottom card shows the mode (`LVC`, `HVC` or `LVC + HVC`) and why:
  `STEPS MISSING`, `POWER MISSING`, `RATINGS MISSING` or `NO SAFE SETPOINT`.
- **`STEP`**: when a step is missing, check `V` (voltage) and `I` (current).
  `NACK` means the charger rejected the read; `0x00` and `0x80` are two
  ways to report zero. Neither permits adjustment. A short OK here does
  nothing; **hold OK** to test again.
- **`TESTING SCP` / `adapter identification`**: the test runs.
- **`SCP DETECTED`, `NO SCP`, `SCP NOT VERIFIED` or `SCP NOT TESTED`**: the
  result, with the reason below it (for example `TYPE NOT PROGRAMMABLE`), or
  `no output requested`.
- **`PD MODE` / `PD must stop before SCP detection`**: a PD contract holds
  the charger.
- **Hint row**: `< > tabs  OK test SCP`, and `BACK stop` while it runs.
  With usable ratings, `< > tabs  OK adjust  HOLD OK rescan`, then
  `< > volts  OK next: current` and `< > amps  OK request` while editing,
  and `< > tabs  OK adjust  HOLD OK stop` while an output runs. After a
  read-only or unsuccessful test, `< > tabs  HOLD OK rescan SCP`. In `PD MODE`,
  `< > tabs  OK switch to SCP detection`.

#### 12. FCP

<img src="../pictures/fcp_screen.webp" width="480" alt="FCP screen">

This is the **FCP** screen (tab `FCP` in Trigger): the fixed voltages a Fast
Charge Protocol charger lists, to request one. It is laid out as the QC 2.0
screen; [FCP](protocols.md#fcp) explains the test and the requests.

- **Rows**: each voltage the charger lists, for example `5.20V`, `9V` and
  `12V`, the highest with the charger's rated power (`18W rated`), then `OFF`
  (`plain USB`). The choice is framed.
- **Status pill** on the requested row: `WAIT`, `SETTING` (waiting for
  VBUS), `ACTIVE`, `STOPPING` or `FAILED`.
- **`TESTING FCP` / `adapter identification`**: the test runs.
- **`NO FCP`, `FCP NOT VERIFIED` or `FCP NOT TESTED`**: no voltages to show
  yet, with the reason below it (for example `NO FCP VOLTAGES`), or
  `no output requested`.
- **`PD MODE` / `PD must stop before FCP detection`**: a PD contract holds
  the charger.
- **Hint row**: `< > tabs  OK test FCP`, and `BACK stop` while it runs.
  Once the voltages are read, `< > tabs  OK choose  HOLD OK rescan`, then
  `< > choose  OK request  BACK cancel` while choosing, and
  `< > tabs  OK change  HOLD OK stop` while a request runs. A failed request
  shows its reason here instead. In `PD MODE`,
  `< > tabs  OK switch to FCP detection`.

#### 13. AFC

<img src="../pictures/afc_screen.webp" width="480" alt="AFC screen">

This is the **AFC** screen (tab `AFC` in Trigger): Samsung Adaptive Fast
Charging's 5 V, 9 V and 12 V, laid out as the FCP screen. [AFC](protocols.md#afc)
explains the test and the requests. The picture is a layout fixture, not a photo.

- **Rows**: `5V`, `9V`, `12V`, then `OFF` (`plain USB`). These are request choices,
  not voltage ratings discovered by the test.
- **Status pill**, test, `PD MODE` and hint rows: as on FCP, with `AFC` in
  place of `FCP` (`TESTING AFC`, `NO AFC`, `AFC NOT VERIFIED`,
  `AFC NOT TESTED`, `< > tabs  OK test AFC`).

#### 14. PD Session

<img src="../pictures/pd_session_screen.webp" width="480" alt="PD Session screen">

This is the **PD Session** screen (tab `PD SESSION` in Info): the meter's
own PD negotiation. It scrolls (OK) through the session, startup and port
check sections.

**Session section**

- **`PD SPR 05V C1 TX ON`**: the session kind (`SPR` fixed, `PPS`, `AVS`), the target
  voltage, the CC pin, and the transmitter state: `TX ON` (contract live),
  `TX OFF` (finished and verified off) or `TX UNKNOWN`.
- **`REQ:05.00V 3.0A N6 R3 I5`**: the last request: voltage, current,
  `N` how many objects the charger offered, `R` the charger's PD revision
  (2 or 3), `I` the message ID of the request (0–7).
- **`TRY ACK ACC RDY`**: request written, acknowledged with GoodCRC, `Accept`
  received, `PS_RDY` received. `Y` yes, `-` not yet.
- **`MS: AK AC RD`**: milliseconds for each step: the request sent to its
  GoodCRC, GoodCRC to `Accept`, and `Accept` to `PS_RDY`. On error `0013`,
  this row shows `NO DROP MIN` (lowest voltage seen, never below 0.8 V)
  or `NO 5V LAST` (voltage dropped but did not recover to 4.5–5.5 V;
  last reading shown). `HR:Y` means the controller reported sending the
  Hard Reset, not that the charger received it.
- **`VBUS:05.13V MEASURED`**: the live bus voltage. Before a live reading the
  row is `V:G--.-- RD--.-- RT--.--`: VBUS before the request, at `PS_RDY`, and
  after the session ended.
- **Row 6**, one of:
  - `ERR:---- A:---- R:----`: the error code (table below), the I2C address
    and the register involved.
  - `CHARGER BUSY: OVERRIDDEN`: the charger kept its "wait" signal on a quiet
    line, and the meter sent anyway (see the safety notes).
  - `CHARGER BLOCKS CHANGES`: the charger's signal did not allow sending.
  - `TX LOST TO CHARGER MSG`: a charger message arrived first, so the meter's
    message was dropped unsent.
  - `CABLE QUERY - 5V ONLY`, or a cable result such as
    `CABLE:P 20V 5A SPD:2` (`P` passive / `A` active, maximum voltage,
    current, `*` = current assumed, `EPR` when the cable is EPR capable,
    `SPD`/`S` speed code).
- **Row 7**, one of:
  - `SEL:P07.02 05.00A OK`: the selection being prepared (`P` for PPS,
    `A` for AVS).
  - `SEL:09V`: the fixed profile being prepared.
  - `HOLD BACK TO STOP`, `POST S1:---- C3:----` (controller registers after
    the session), `RESTORE NOT VERIFIED`, `VCONN STATE UNVERIFIED`,
    `VALUE:----` (an unexpected register value), `WAIT - NO RETRY` (a cable
    query is running) or a cable `VID`/`PID`.
- **Last row**, the session state:
  - `05V CONTRACT LIVE` / `PPS07.02V 05.00A LIVE` (`AVS…` likewise): a
    contract is in force.
  - `SPR NEGOTIATING` / `PPS NEGOTIATING` / `AVS NEGOTIATING`: asking for it.
  - `05V SEEN ROK TX OFF`: the session finished cleanly.
  - `NO CAPS / HALTED` / `NO CAPS RESTORED`: the charger sent no offer
    (a port without PD).
  - `WAIT CC TEST`, `MEAS RX POWER`, `RX LISTEN TX OFF`,
    `CAPS RESTORED TX OFF`: startup steps.
  - `SKIP BUS LATCHED`: the session never started; the bus was closed.
  - `QUICK CHARGE PD OFF`: PD stays off for a Quick Charge boot.
  - `RESTARTING PD`: switching back from legacy charging.
  - The `EPR: …` states listed under the [PD Profiles](#6-pd-profiles) hint
    row, while EPR mode is entered or left, or after it failed.
  - `FAIL REG:----`, `SKIP REG:----`, `DIFF REG:----`: stopped on a
    register error, an unexpected start state, or a value that did not read
    back.

**Startup section**

- **`CC1:-- CC2:--`**: both CC pins' status at startup (the PD chip's
  STATUS0; its low two bits are the CC level). Because of the meter's
  stronger pull-down (see [Limitations](#limitations)) the level reads one
  step low: `01` is a default or 1.5 A port, `02` a 3 A port.
- `ONE CC WITH RP`: a normal attach through a cable.
- `BOTH RP: VCONN ON CC1/CC2`, `BOTH RP: TRAFFIC ON CC1/CC2`,
  `BOTH RP: LEVEL ON CC1/CC2` or `BOTH RP: NO SINGLE LINE`: the meter's plug
  sits in the charger, and how it picked the line to talk on. `LEVEL`: the
  charger's packets arrived on both pins, so either works and the meter took
  the one with the higher Rp level (tested with a power bank, in both
  orientations); `NO SINGLE LINE`: it could not pick one and did not start.
- `CC1 SOP:--- CABLE:---` and `CC2 …`: messages heard on each pin for the
  charger and for a cable.

**Port check (PD3 only)**

<img src="../pictures/pd_input_screen.webp" width="480" alt="Port check on the PD Session screen">

The port check reads what a phone or other dual-role device **accepts** as
input. Plug the device in where the charger normally goes: it sees the meter's
sink pull-down, switches to supplying power (as when it charges earbuds),
powers the meter and offers it PD. Hold OK on PD Session: from another
contract the meter first requests fixed 5 V. A source that advertises
dual-role power is then asked for its **sink PDOs**, followed by SOP
**Discover Identity**; one without that flag is asked only for identity. No
power or data role swap, VCONN change or cable test is performed, and a
device that only charges cannot be checked: it never powers the meter.

Scroll to `PORT CHECK` for the outcomes, then `SINK PDOS (ACCEPTS)`,
`PDO 1 FLAGS`, `DISCOVER IDENTITY` and `UFP VDO`:

- `PORT CHECK`: `PARTNER:DRP` or `PARTNER:SOURCE ONLY` (from the dual-role
  power flag), then the `SINK PDOS:` and `IDENTITY:` outcomes, or
  `HOLD OK: SCAN AT 5V` before a scan. A PD 2.0 partner shows `SCAN:PD2 N/A`
  instead: it cannot be scanned, so holding OK does nothing.
- `PDO 1 FLAGS` lists the capability bits set in the first source PDO (shown
  before a scan too) and, after a scan, the first sink PDO: `DRP` dual-role
  power, `USB SUSPEND`, `UNCONSTRAINED` power, `USB DATA` communication
  capable, `DRD` dual-role data, `UNCHUNKED` extended messages, `EPR` capable
  and `HIGHER CAP` (the device works better above 5 V), then `FRS` with the
  current a fast role swap needs (`NONE` when unsupported). `NONE` means no
  bit is set.
- `DISCOVER IDENTITY`: VID, PID, bcdDevice, XID, the UFP and DFP product
  types, USB device and host, `MODAL` (the device offers alternate modes as a
  UFP) and `CONN` (receptacle or plug). A DFP v1.3 VDO can also report
  `DFP SPEED`. `USB3 X1` / `USB3 X2` is the USB 3.2 lane count, not USB4.
- `UFP VDO`, when a known layout was received: the highest
  USB speed, USB 2.0, Billboard, USB 3.2 and USB4 device support, and
  `ALT MODES`: `TBT3`, `RECONFIG` (modes that reconfigure the connector's
  signals, such as DisplayPort) and `NO RECONFIG` (modes that do not), with
  the VBUS and VCONN needs of those modes. Legacy UFP v1.0 reports mode
  support but not the VBUS and VCONN requirements shown here.

<img src="../pictures/pd_input_identity_screen.webp" width="480" alt="Port check scrolled to the phone's identity">

<img src="../pictures/pd_input_ufp_screen.webp" width="480" alt="Port check scrolled to the phone's UFP VDO">

The device's own offer to the meter is on the [Charger](#15-charger) page.
Watts in parentheses are calculated from each PDO (the top voltage for
variable and PPS ranges), not a measured charging rate. QC, AFC and SCP input
support cannot be inferred from PD results. The XID is not proof of
certification.

`NOT DRP` (sink PDOs not asked), `NAK`, `BUSY`, `NO REPLY`, `NOT SUPPORTED`,
`BLOCKED` and `RESET` are distinct outcomes. `NO REPLY` for identity means the
request was acknowledged but no answer arrived within 50 ms, the longest the
specification lets the meter wait.
`BLOCKED` means the request was never sent, for example with VBUS outside
4.75–5.5 V. There is no automatic retry; a later hold starts a new scan. Power
changes and cable inspection wait while the scan runs. The scan is disabled in
passthrough and the 5 A cable-test boot.

**ERR codes** (hexadecimal):

| Code | Meaning |
| ---- | ------- |
| `0001` | stopped on an I2C error |
| `0002` | wrong CC orientation or input voltage; not started |
| `0003` | receive buffer not empty at a boundary |
| `0005` | PD controller fault, more often than it can be repaired |
| `0006` | unexpected transmission |
| `000F` | the charger claims the meter's own data role |
| `0011` | a Hard Reset could not be sent |
| `0013` | VBUS drop or return not verified after a Hard Reset |
| `0025` | Hard Reset received |
| `0028` | no offer from the charger (port without PD) |
| `002A` | PD engine error |
| `002C` | Hard Reset sent |

#### 15. Charger

<img src="../pictures/charger_screen.webp" width="480" alt="Charger screen">

This is the **Charger** screen (tab `CHARGER` in Info): what the charger says
about itself, plus QC tests and SCP, FCP and AFC identification. The PD
parts are the charger's claims; legacy results come from active probes. It
scrolls (OK) through the parts; a long offer takes two screens.

**Full Scan without PD:** Disconnect the load first. Hold OK until
`RELEASE OK TO START`, then release it. A second key cancels the prompt.
The scan can request up to 20 V. Leave the keys released if the meter restarts.

**If power drops during testing without PD**, keep the load disconnected.
The meter returns to the test's tab. No voltage request is restored.
A standalone **SCP** or **FCP** identification can retry once on a quiet
5 V sink connection. Back cancels. On **QC 2.0**, **QC 3.0** or **AFC**,
release OK and press it again to repeat the test.

If a full scan stopped at **QC DIVIDER** or **QC HANDSHAKE**, leave the
keys released. On a quiet 5 V port the meter may check SCP and then FCP
once and return to **Charger**. Press any key to cancel these checks.
**SCAN INTERRUPTED** shows whether automatic identification was skipped,
cancelled or completed. A key held at startup (`KEY AT BOOT`) prevents it.
Wait for the result before saving a snapshot: the shortcut also counts as
a key press. Scroll down for the results and any failure details. QC and
AFC voltages are **not** tested automatically. A new full scan requires
another hold and release on the same port.

**`SCAN INTERRUPTED`** shows the last saved stage of a local full scan and
the reset flags (see **System**). The flags can include earlier resets.
The QC checkpoints mean:

- `QC`: scan started (also the only QC checkpoint on older builds).
- `QC DIVIDER`: the port started near 2.7 V on both lines. This covers
  pulling D+ low and switching to 0.6 V until two readings agree.
- `QC HANDSHAKE`: on a divider port, D− has followed D+ to 0.6 V on
  two consecutive samples. On other ports this checkpoint precedes the
  first drive. The meter still has to verify sustained D− release at 5 V.
  Earlier builds saved this checkpoint before driving 0.6 V on all ports.
- `QC REQUESTS`: entry succeeded; the voltage tests come next. This covers
  all test voltages, not just the first request.

`STAGE START VBUS` is the latest reading when that stage was saved, rounded
to 0.1 V, **not** the voltage when the meter stopped. Missing readings, readings
over 200 ms old or outside 4.3–5.7 V show as `-.-V`. If you see `RELEASE KEYS`,
let go of all keys. Save a Charger snapshot **before** holding OK to retry.

**`PD RESET FAILED`** means the meter did not see VBUS drop below 0.8 V
or did not see 5 V return. Some chargers never drop VBUS. The scan goes on by
itself if such a charger offers PD again, but with the meter's plug in the
charger the last part, the 5 A cable test, still needs a reconnect.

Before Quick Charge, the full scan is saved but has not started. If the reset
fails **after** the legacy tests, their results are still listed below the
warning and only the PD part is pending. While the restart is pending,
the legacy trigger tabs say `SCAN PENDING`. Holding OK again cannot
start a new scan or replace the saved one.

Disconnect any load. Save the Charger and PD Session snapshots before
unplugging the meter. Wait for it to power off and reconnect it to the
**same charger port**. The saved scan resumes automatically.

**`CAPABILITIES`**

- **One row per offered object**, numbered by its position:
  - `FIX 9.00V 3.00A`: a fixed voltage.
  - `PPS 3.3-21.0V 5.00A`: a PPS range.
  - `AVS 9-20V 3.00A/2.25A`: an SPR AVS range. Its object has no voltage
    field, only a current for 9-15 V and one for 15-20 V, which is zero on a
    15 V charger: `AVS 9-15V 3.00A`. One current means both ranges share it
    (`AVS 9-20V 3.00A`).
  - `EAVS 15.0-48.0V 140W`: an EPR AVS range. Selectable EPR AVS ranges are
    capped at 30 V; the partner page can still show the full advertised range.
  - `RAW xxxxxxxx`: an object type the meter does not decode.
- **`*`** after a row: offered at that current only with a 5 A cable. Then
  the note `* ONLY WITH 5A CABLE`.
- **Notes**:
  - `HOLD OK: FULL SCAN` / `QC/SCP/FCP/AFC; RESTARTS` (`ALL + 5A TEST; RESTARTS`
    with the plug in the charger): hold OK for the
    [full scan](protocols.md#full-charger-offer-and-5-a-without-a-cable).
  - The EPR (28 V and up) request: `ASKING CHARGER`,
    `NO ANSWER, HOLD OK AGAIN`, `LINE BUSY, HOLD OK AGAIN`, or in the 5 A
    cable test `HOLD OK FOR ALL`.
  - `BACK ENDS 5A CABLE TEST`: the test is running. The heading then also
    names the reset cause (`POWER` is expected).
  - `5A TEST DID NOT START` / `HOLD OK TO TRY AGAIN`.
  - The `EPR: …` states listed under the
    [PD Profiles](#6-pd-profiles) hint row.
  - `NO PD SESSION`: no PD session started. This is normal on a USB-A
    port with no PD traffic. The PD Session page still records `ERR:0002`
    if the meter could not select a CC line.
  - `NO OFFER YET`: the meter has not received a PD offer.
  - `PD STOPPED, ERROR xxxx`: PD ended with an error before the first offer.
    Save a snapshot and reconnect the meter. In the 5 A cable test, Back
    restarts it.
- **`KEEP:---- GAP:----MS`** (last row, in EPR mode): how many keep-alives
  the meter sent, and the longest gap between two PD messages it saw, in ms.

**`QUICK CHARGE 2.0`** and **`QUICK CHARGE 3.0`**

Quick Charge reports nothing itself, so these show the result of the full
scan or the last Quick Charge test, measured on VBUS:

- **2.0**: the class (`CLASS A, UP TO 12V` or `CLASS B, UP TO 20V`), then
  `YES` or `NO` for each fixed voltage, `5V` to `20V`. A higher voltage
  needs a measured rise into its ±5% band. If only 9 V passed, the heading
  reads `VERIFIED UP TO 9V`. If the handshake succeeded but 9 V did not
  pass, it reads `ENTRY OK, 9V UNVERIFIED`. The 12 V and 20 V results still show.
- **3.0**: `SUPPORTED` with `RANGE 3.6-12V` (up to 20 V for Class B) and
  `STEP 0.2V`, or `0.2V STEPS NOT VERIFIED` if the scan did not see the
  expected rise. This does not rule out QC 3.0 on another attempt.

A failed handshake shows one `QUICK CHARGE` section. `ENTRY NOT VERIFIED`
means the line or VBUS checks did not confirm entry, not that the port
cannot charge. `NO QUICK CHARGE` means D− did not stay low after the short.
Before any result it shows `NOT SCANNED YET`
(the offer's notes say how to scan), or without a PD
contract `NOT TESTED YET` with `HOLD OK: FULL SCAN` and `(QC/SCP/FCP/AFC)`,
which runs QC, read-only SCP and FCP identification, then AFC voltage tests
and returns to Charger info without opening the trigger controls.

**`SUPERCHARGE (SCP)`**

<img src="../pictures/charger_scp_screen.webp" width="480" alt="Illustrative SCP and FCP results on the Charger screen">

*(Illustrative Charger view scrolled to the SCP and FCP sections.)*

Always present. `SCP DETECTED` requires
programmable-adapter type registers with checked framing, parity and CRC,
and a measured 5 V output. Reported low/high-voltage modes are capabilities,
not a negotiated output or current allowance. If a step is missing, the
`STEP` row and snapshot show both [step replies](#11-scp). `?` means an
older saved rating did not distinguish zero from rejection. `NO SCP` means
the type check did not identify a programmable adapter. `NOT TESTED YET` means
no result. `SCP NOT VERIFIED` means the probe was inconclusive. The reason
stays on **Charger** across the scan restart and appears in its snapshot:

- `D- DID NOT FOLLOW D+`: the meter did not see the initial BC1.2 short.
- `D- STAYED HIGH`: the meter saw the short but did not see D− stay low.
- `NO PING RESPONSE`: entry succeeded, but the meter never sampled D− high
  while waiting for the charger's discovery pings.
- After discovery, the hexadecimal prefix identifies the register, for
  example `0x7E REPLY PING TIMEOUT`. A silent retry does not erase the
  original error:
  - `OPEN PING TIMEOUT`: no answer to a new opening ping.
  - `REPLY PING TIMEOUT`: no ping after the register command.
  - `DATA TIMEOUT`: the response data did not arrive in full.
  - `FINAL PING TIMEOUT`: no closing ping after the data.
- Older scans may show `REGISTER PING TIMEOUT` or `REGISTER DATA TIMEOUT`
  without an address, or `FIRST EXCHANGE TIMEOUT` or `TRANSACTION TIMEOUT`
  without a stage.
- `D+ LOW`, `D+ HIGH` or `D- HIGH` means a line was outside its allowed
  range. `ADC FAILED` means the meter could not read the lines.
  `BEFORE REPLY` and `AFTER REPLY` tell you whether the charger had
  already answered a register read. After a reply, D+ must stay at least
  0.5 V at the lower level or 2.5 V at the raised level. Older scans show
  `LINE LEVEL CHECK FAILED`.
- `RX SAMPLE TOO SLOW` means the input read took over 8 µs. `RX SAMPLE LATE`
  means the meter missed the sampling deadline by over 8 µs.
- `TX SYNC TOO LONG` means the meter exceeded its timing budget for a
  40 µs sync pulse. `TX HOLD TOO LONG` means another driven interval ran
  long. Older versions show `EDGE TIMING FAILED` for any of these local
  faults. None establishes whether the charger supports the protocol.
- Other reasons identify a VBUS or reply check that failed.

The result and any reported voltage, current, step and power ratings survive
scan restarts alongside QC. `RATINGS NOT AVAILABLE`
means the summary has type confirmation but no usable ratings. A new normal
attachment does not inherit a previous charger's SCP proof.

**`FAST CHARGE (FCP)`**

Always present, after SCP. `FCP DETECTED` lists the charger's voltages
(`VOUT: 5.2 / 9.0 / 12.0V`) and `MAX POWER` when it reports one. After the
full scan's restart, the highest voltage (`VOUT: UP TO 12.0V`) and reported
power are retained, not the full voltage list. `NO FCP` means the register
check found no valid FCP voltage list. `FCP NOT VERIFIED` keeps the reason
for an inconclusive probe, as for SCP. `NOT TESTED YET` means no result.

**`SAMSUNG AFC`**

Always present, after FCP. `AFC DETECTED` and `5V EXCHANGE CHECKED` mean
that the complete ping sequence for the test's 5 V request succeeded.
Full Scan reports separate 9 V and 12 V results: `VERIFIED` means VBUS
reached the requested voltage; `NOT VERIFIED` means the test didn't confirm
it, not necessarily that the charger lacks it. `NOT TESTED` means no voltage
request ran. Manual detection alone shows `9V/12V NOT TESTED`.
Back cancels the AFC scan and checks the return to 5 V before restarting PD.
If the meter cannot confirm 5 V, the Charger page opens with `5V RETURN NOT VERIFIED`
and asks you to unplug and reconnect instead. No reply byte or current rating is
inferred. `NO AFC` means entry failed or the first ping exchange timed out.
`AFC NOT VERIFIED` means another check failed. `NOT TESTED YET` means no
result. The results survive the scan's PD restart.

**`IDENTITY`**

`IDENTITY`, `PEAKS AND MAKER` and `POWER STATUS` are the charger's answers
to PD queries, so a charger that made no PD offer shows `CHARGER MUST
SUPPORT PD` in each. A charger can send an Alert when its capabilities or
status change. The meter asks for the affected information again without
selecting a different voltage or entering EPR.

- `REV:3.1 V1.8`: the charger's PD revision and version.
- `EXT CAPS:` the outcome of asking for its extended capabilities.
- `VID:---- PID:----`: USB vendor and product ID.
- `XID:-------- FW:-- HW:--`: certification ID, firmware and hardware version.
- `PDP SPR:---W EPR:---W`: rated power, standard and extended range.
- `HOLD:---MS LOAD:---`: hold-up time in ms and load step rate.
- `COMPL:` the safety standards it claims: `LPS`, `PS1`, `PS2` or `NONE`.

**`PEAKS AND MAKER`**

- `P1`–`P3 OVL:--- MS:---- D:--`: peak current capability: overload %,
  period in ms, duty cycle %; `*` = VBUS may droop.
- `TOUCH:` `LOW`, `GND`, `PE`, and the touch temperature class `T:TS1`,
  `T:TS2` or `T:60950`.
- `IN:` power sources: `EXT`, `UNC`, `BAT` or `NONE`; `BATT:-/-` fixed
  batteries and hot-swap slots.
- `MFR VID:---- PID:----` and the maker's name string.

**`POWER STATUS`**

- `SRC INFO:` then `GUARANTEED` or `MANAGED` with `MAX:---W`.
- `NOW:---W REPORTED:---W`: present and reported power.
- `GUAR:---W MAX2:---W DPS-`: second port's guaranteed and maximum power,
  and whether it is a dual-power source.
- `STATUS:` then `T:` internal temperature (`N/A`, `<2C`, or `°C`) and `N:`
  how many status answers so far.
- `IN:` `DC`, `AC` or `INT`, then any active protections: `OCP`, `OTP`,
  `OVP`, `CL`. `VC` means the partner reports being powered by VCONN.
- `TEMP:` `NORMAL`, `WARNING`, `OVERTEMP` or `N/A`; `LIM:CPXET` power
  limited by Cable, other Ports, eXternal power, Events, Temperature.

**`BATTERY`**, only when the charger reports a battery (a power bank, or a
phone powering the meter): its first battery, as the charger describes it.

<img src="../pictures/charger_battery_screen.webp" width="480" alt="Charger screen scrolled to a phone's battery">

- `CAPS:` the outcome of asking for its capabilities, then `VID:---- PID:----`,
  `DESIGN:` the design capacity and `FULL:` the last full-charge capacity,
  in Wh (`UNKNOWN`, or `NONE` with no battery in place).
- `STATUS:` the outcome of asking for its status, then `CHARGE:` the energy
  it holds now, in Wh, and `CHARGING`, `DISCHARGING`, `IDLE`, `PRESENT` or
  `NOT PRESENT`, as the charger reports it.
- `NO SUCH BATTERY`: the charger did not know the battery the meter asked
  about.

**Answer words** used in these sections: `OK`, `WAITING`, `NOT SUPPORTED`,
`NO REPLY`, `BLOCKED`, `RESET`, `PD2 N/A` (not available under PD 2.0).

#### 16. Cable

<img src="../pictures/cable_screen.webp" width="480" alt="Cable screen">

This is the **Cable** screen (tab `CABLE` in Info): the cable's e-marker.
Hold OK to read it; from any other contract the meter requests fixed 5 V
first, then asks the cable. It scrolls (OK) through several sections.

**Before or instead of a reading**

- `HOLD OK TO ASK AT 5V`, `DISCOVERY IN PROGRESS`, `NO DISCOVERY YET`,
  `PD HALTED SEE PD PAGE`, `NO VALID IDENTITY`.
- After OK is held without a PD 3.x contract: `NO PD ON THIS PORT` or
  `PD 2.0 ON THIS PORT`, then `E-MARKER NOT READ` and `NEEDS A PD 3.x PORT`.
  The cable can only be asked under a PD 3.x contract; a USB-A port never
  has PD, even on a PD charger.
- `METER PLUG IN CHARGER:` then `ACTS AS 5A CABLE` (in the test) or
  `NOT ACTING AS 5A CABLE` / `5A TEST: CHARGER PAGE`.
- Failures: `CABLE ID NAK`, `CABLE ID BUSY NO RETRY`, `CABLE: CHARGER BUSY`,
  `CABLE ON CC2: NOT ASKED` / `TURN CABLE OVER`, `CABLE NO GOODCRC` /
  `NO E-MARKER OR NO VCONN`, `CABLE RESET NO ACCEPT`, `CABLE NO ID RESPONSE`.

**`CABLE SUMMARY`**, the cable's claims in words, one per row (a row is
left out when the cable's layout does not have it):

- `TYPE`: `PASSIVE` or `ACTIVE`, then `CAPTIVE` when one end is fixed to a
  device instead of a plug.
- `USB`: the highest speed generation the cable publishes: `USB 2.0`,
  `USB3 GEN1`, `USB3 GEN2` (PD 2 cables), `USB3/4 GEN2`, `USB4 GEN3` or
  `USB4 GEN4`. A rate follows only where the generation alone fixes it:
  `USB 2.0 / 480Mbps`, `USB4 GEN3 / 40Gbps`, `USB4 GEN4 / 80Gbps` (USB4
  over both lanes; an active cable must say it carries two). Gen1 and Gen2
  get none, because their code does not say whether one lane or two are
  used (5 or 10 Gbps, 10 or 20 Gbps).
- `RATING`: maximum voltage and current, such as `50V 5A`, then `EPR` when
  the cable sets its EPR bit (a charger checks that bit, not the voltage).
  `ASSUMED` means the cable left the current out, so 3 A applies; PD 2
  cables state no voltage; `NO VBUS` is an active cable that does not carry
  it.
- `LENGTH`: from the cable's signal delay, `0-1m` to `6-7m`, `>7m`, or
  `~100m` to `~300m` for long active cables.
- `VID/PID`, and `CERT ID` (the USB-IF certification ID) when set.
- Active cables also: `SBU` (`NO`, `YES, PASSIVE`, `YES, ACTIVE`), `BUILD`
  (`COPPER`/`OPTICAL`, `REDRIVER`/`RETIMER`), `LANES` and `MAX TEMP`.
- `MODES`: the alt modes the cable advertises, once its SVID list is
  complete: `TBT` (Thunderbolt alt mode, SVID `8087`; the ID alone does not
  tell Thunderbolt 3 from 4), `DP` (DisplayPort, SVID `FF01`), any other
  SVID in hexadecimal, `+n` for more than fit, or `NONE`. A cable does not
  have to advertise `DP` to carry DisplayPort.
- `MAKER`: the maker's name, when the cable answers the manufacturer info
  request with one.

`?` marks a reserved code. An undecodable layout shows only `TYPE`,
`VID/PID` and `CERT ID`.

<img src="../pictures/cable_details_screen.webp" width="480" alt="Cable screen scrolled to the e-marker details">

**`E-MARKER DETAILS`**, one field per row, value in hexadecimal:

- Raw words: `VDM RAW`, `ID RAW`, `XID RAW`, `PRODUCT RAW`, `CABLE1 RAW`,
  `CABLE2 RAW`, `EXTRA RAW`.
- Decoded: `PD REV CODE`, `CURRENT ASSUMED`, `LAYOUT CODE`, `SVDM MAJOR`,
  `SVDM MINOR`, `USB HOST`, `USB DEVICE`, `PRODUCT TYPE`, `MODAL`,
  `ID CONNECTOR RAW`, `VID`, `XID`, `PID`, `BCD DEVICE`, `HW VERSION`,
  `FW VERSION`.
- PD 3 cables: `VDO VERSION`, `PLUG CODE`, `EPR BIT`, `LATENCY CODE`,
  `TERMINATION`, `VOLTAGE CODE`, `CURRENT CODE`, `SPEED CODE`.
- Active cables also: `SBU UNSUPPORTED`, `SBU ACTIVE`, `VBUS THROUGH`,
  `SOP2 PRESENT`, `MAX TEMP C`, `SHUTDOWN TEMP C`, `U3 CLD POWER CODE`,
  `U3 VIA U3S`, `OPTICAL`, `RETIMER`, `USB4 UNSUPPORTED`, `USB2 HUB HOPS`,
  `USB2 UNSUPPORTED`, `USB3 UNSUPPORTED`, `TWO LANES`, `OPTICALLY ISOLATED`,
  `ASYMMETRIC USB4`, `GEN2 OR HIGHER`.
- PD 2 cables: `PLUG CODE`, `PLUG RECEPTACLE` / `B17 RAW`, `LATENCY CODE`,
  `TERMINATION`, `SSTX1 RAW`, `SSTX2 RAW`, `SSRX1 RAW`, `SSRX2 RAW`,
  `CURRENT CODE`, `VBUS THROUGH`, `B3 RAW` / `SOP2 PRESENT`, `SPEED CODE`.

**`LAST SVID REPLY`**: the cable's list of supported SVIDs (`VDO:nn` words).
**`SVID:xxxx MODES SORTED`**: the modes of each SVID, or `SVID SET
REFRESHING`, `LIST NOT COMPLETE`, `READ IN PROGRESS`, `READ NEEDS SAFE
FIXED5V`. The meter can show a cached reply when you return to an SVID page
instead of querying the same modes again.
**`MANUFACTURER INFO`** (`VID`/`PID`), **`ACTIVE CABLE STATUS`** and
**`SOP2 CABLE STATUS`** (`T:` temperature or `N/A`/`LOW`, `SHUTDOWN:0/1`,
`SYNC:`, `NO SOP2 ADVERTISED`, `LAYOUT/PRESENCE UNKNOWN`, `PD2 NO
GET_STATUS`, `SECOND PLUG NO DATA`).
**Status words**: `NOT QUERIED`, `ACK`, `NAK`, `BUSY NO RETRY`,
`TIMEOUT NO RETRY`, `LIST INCOMPLETE`, `NOT SUPPORTED`.

#### 17. System

<img src="../pictures/system_screen.webp" width="480" alt="System screen">

This is the **System** screen (tab `SYSTEM` in Info): meter information and
health. Press OK to scroll through its sections.

**`SYSTEM INFO`**

- **`SERIAL`**: the meter's serial number, as the original firmware's About
  page shows it, read from flash data that updates leave in place; `-` if erased.
- **`VERSION`**: the firmware version.
- **`METER TEMP`**: an experimental estimate of the meter's own temperature
  from PA5, using the stock firmware's thermistor equation (beta 3380 K,
  T0 25 C, ratio `(4095-x)/x`). Its ADC channel is sampled only while the
  System page is shown. The sensor's presence and values are not
  verified on this hardware, and a floating input can look plausible; it is
  not calibrated, is not the cable, charger or ambient temperature, and must
  not be used for safety decisions. `---` means no fresh valid scan; rail and
  out-of-range counts are rejected.

**Sensor bus**

- **`I2C FAULT  OK`**: the bus is open. `I2C FAULT  BUS!`: closed after a
  failed transfer. `BUS LATCHED  NO I2C ERR`: closed for safety with no
  transfer error (a PD session left the controller unverified, or the bus
  never started).
- **`STEP`**: which step of a transfer timed out: 0 none, 1 bus free,
  2 start, 3 transmit buffer, 4 byte sent, 5 stop, 6 repeated start,
  7 buffer before the read address, 8 receive mode, 9 first byte, 10 second
  byte.
- **`SR`**, **`CR1`**, **`CR4`**: the I2C status and control registers at the
  last failure.
- **`REG FAILS`**: interrupt routing failures at startup; should be 0.
- **`ERRORS`**: failed transfers.
- **`READS`**: completed meter readings.

**`TIMING AND MEMORY`**

- **`FRAME`**: the longest screen refresh in the last 2 seconds, in ms (a few
  ms when little changes; a full redraw, such as flipping the meter, shows
  its own time).
- **`BUTTON GAP`**: the longest gap between two button checks in the last 2
  seconds, in ms (normally 10).
- **`STACK`**: the most stack used since boot / the stack size, in bytes.
- **`LAST RESET`**: the reset cause flags in hexadecimal, then their names:
  `POWER`, `PIN`, `BROWNOUT`, `PVD1`, `PVD2`, `WDT`, `SWDT`, `PDOWN`, `SOFT`,
  `MPU`, `RAMPAR`, `RAMECC`, `CLOCK`, `XTAL`, `MULTI`. After a plain plug-in
  only `POWER` is set.

**`FLASH STORAGE`** (read-only)

- **`ERR 00 AT 00000`**: the last failing flash operation this boot, its
  error flags and start address (see [What is saved](#what-is-saved)).
- **One row per storage sector**: its address, first word, and `FREE` with
  how many words are erased (`FREE 0800` means an entirely blank sector).

**`CHARGING LOGS`**

- **`RECORDING`** / **`NOT RECORDING`**: whether a session is currently active.
- **`SESSIONS: nn/32`**: latest recorded session number out of the 32-session
  limit.
- **`FREE SECTORS: n/5`**: unused log sectors out of the 5 reserved sectors.
- **`VOLT/CURRENT FULL`** / **`PD STORAGE FULL`**: shown when the
  corresponding stream has no room left.

#### Settings

<img src="../pictures/settings_screen.webp" width="480" alt="Settings screen">

This is the **Settings** screen (Back on the overview): display preferences,
energy persistence, timer mode, calibration and
[Charging Logs](#charging-logs).

- **`BRIGHTNESS`**: five bars, 20%, 40%, 60%, 80% and 95%. Saved; the backlight
  starts at the restored level, not always the default 60%.
- **`SCREEN TIMEOUT`**: `NEVER` (default), `30s`, `1 min`, `5 min` or `10 min`
  without a key press, after which the backlight turns off. Any key turns it
  back on and does nothing else. Measurements, energy totals, recording and
  the charger output continue. Saved.
- **`ROTATION`**: `AUTO` (follows the tilt sensor once the meter has stayed
  turned for 0.3 s, so a jolt from a button press does not flip it),
  `NORMAL` or `FLIPPED`. Saved. Left and Right follow the screen: turned
  over, the two arrow buttons swap.
- **`ENERGY MEMORY`**: `OFF` (default), `5s`, `10s`, `30s` or `60s`. Saved.
  Shorter intervals lose less usage on power loss but cause more flash wear.
- **`TIMER`**: `ELAPSED` (default) counts powered-on time; `ACTIVE` counts
  intervals with power above 0.2 W in either direction. Saved. Switching modes
  preserves the accumulated time, including any previously saved time.
- **`CALIBRATION`**: `FACTORY` or `CUSTOM`. OK starts the calibration steps
  below; holding OK sweeps the row and, once full, restores the factory
  values. Saved.
- **`CHARGING LOGS`**: OK opens recording controls and log clearing.
- A failed settings save shows a storage-full or write-failure warning in
  place of the key hints.
- **Hint row**: `< > choose  OK change  BACK exit`, then
  `< > dimmer/brighter  OK done`, `< > auto/normal/flipped  OK done`,
  `< > interval  OK done (shorter wears)` or `< > elapsed/active  OK done`;
  on `CALIBRATION`, `OK calibrate  hold OK factory reset`; on
  `CHARGING LOGS`, `OK open  BACK exit`.

##### Calibration

<img src="../pictures/calibration_screen.webp" width="480" alt="Calibration screen">

Calibration corrects this meter's readings against a meter you trust. It
is only as good as that reference: a cheap multimeter can make readings
worse. There are three steps, and each can be skipped, keeping its previous
value:

1. **`ZERO CURRENT`**: unplug the load but keep the power on, then hold OK.
   The meter takes the current it averages as its zero. More than 20 mA is
   refused as a load rather than an offset. A short OK skips the step.
2. **`CURRENT`**: run a steady load of at least 0.5 A. The `YOUR METER` box
   starts at this meter's averaged reading; Left/Right change it by 1 mA
   (held, 10 mA) to what your meter shows, and OK goes on. OK without a
   change skips the step.
3. **`VOLTAGE`**: the same for the bus voltage, which needs at least 4 V but
   no load. OK saves the calibration.

The meter averages its last 1.6 s of readings when OK is pressed, so wait for
the reading under the box to settle. A correction over 5% is refused: that
points to the reference, not the meter. Back cancels the steps at any point
and changes nothing.

The calibration applies to every voltage, current and power the meter shows,
the graph, the peaks and the energy totals, and the live VBUS on the PD page.
It does not change the Quick Charge trigger's own voltage checks or the
ripple measurement, which uses a different input.

### Passthrough mode

Passthrough shows seven screens: Overview, Lines, Energy, Graph and Ripple in
Monitor, PD Sniff and System in Info; the Trigger group is left out. The
Overview, Lines, Energy, Graph, Ripple and System screens read as in sink mode.

#### 1. Overview in passthrough

<img src="../pictures/passthrough_overview_screen.webp" width="480" alt="Overview screen in passthrough">

This is the **Overview** screen (tab `OVERVIEW` in Monitor) with a charger
and a device on either side of the meter. The protocol and status come from
the messages the meter overheard: in the screenshot the charger has sent
its offer and no contract has followed yet (`PD`, `CC1 offer, 5V`); once
the device requests one it reads like `PD 3.x`, `CC2 9V 3.00A`. The
chevrons show which way power flows.

If the meter misses the offer, it shows `PD` and `contract ?`. It can
infer `PPS` from two compatible requests for the same profile with different
message IDs. A retransmission doesn't count, and a request that also fits
a fixed profile stays unconfirmed.

#### 2. Ripple in passthrough

The **Ripple** screen (`RIPPLE` in Monitor, after Graph) also works with a charger
and device connected through the meter. It only measures: it does not request a
voltage or change the device's PD contract.

The fields, run/hold and timebase controls and warnings are the same as on the
[Ripple screen above](#5-ripple): OK steps through time per division, vertical
scale and run/hold, Left/Right change the focused one, and holding OK
restores the defaults. Bus voltage/current stay live while held.

#### 3. PD Sniff

<img src="../pictures/pd_sniff_screen.webp" width="480" alt="PD Sniff screen">

This is the **PD Sniff** screen (tab `PD SNIFF` in Info): the PD messages
between the charger and the device, oldest first. The meter only listens. It
scrolls (OK) through two sections.

- **`SNIFF CC1 RP3.0A M:9`**: the CC pin carrying PD, the charger's Type-C
  current advertisement (`RPDEF`, `RP1.5A`, `RP3.0A`), and `M` the number of
  messages seen (GoodCRC acknowledgements are not counted).
- **`SCANNING CC1 / CC2`**: both pins look active. The meter listens on
  one at a time until it receives a valid PD packet. It does not request
  another negotiation. If the endpoints have already finished and stay
  silent, the meter cannot identify their contract.
- **`SNIFF STOP …`**: listening stopped: `CC ?`, `GUARD`, `VERIFY`, `DRIFT`
  (register checks), `FIFO ST`, `BUS`, `HARD RESET`, `RX OVERFLOW`,
  `BAD FRAME`, `TX FLAG`, `PHY FAULT` or `HALTED`.
- **Each message row**:
  - `SRC` / `SNK`: who sent it (as the message claims).
  - The message name: `ACCEPT`, `REJECT`, `PS_RDY`, `WAIT`, `SOFT_RESET`,
    `NOT_SUPP`, `GET_SRC_CAP`, `GET_SRC_CEX`, `GET_STATUS`, `GET_REV`,
    `SRC_CAP`, `REQUEST`, `ALERT`, `VDM`, `STATUS`, `EPR_SRC_CAP`, and the
    rest of the PD message set. Unknown types show as `CTRL`, `DATA` or
    `EXT` with their type number.
  - `#n`: message ID for control messages; `Nn`: object count for
    capabilities; `xxxx:xx` SVID and command for VDMs; `nB` and `Cn`/`RQCn`
    size and chunk for extended messages.
  - `RQ2 FIX 9.00V 3.00A`: a request for object 2 (`EQ` for EPR requests),
    fixed or PPS, voltage and current.
  - `R2` / `R3`: the PD revision in the message.
- **`CHARGER OFFER  GCRC:n`** (next section): the charger's last offer, one
  object per row as on the Charger screen, and the GoodCRC count.
- Before any message: `PASSTHROUGH RX ONLY`, `NO TX NO GOODCRC`, and
  `STARTING`, `SCANNING CC1 / CC2` or `WAITING FOR PD TRAFFIC`.

#### Known limitation: a laptop that draws no power

One laptop charges directly from a charger, and through a plain inline
power meter, but not through this meter in passthrough. The PD
session completes normally (20 V request, `ACCEPT`, `PS_RDY`, then a data
role swap and Discover Identity, with no resets), yet the laptop draws no
current (`0.00A`). While it is connected, D+ and D− rest near 0 V with a
brief rise to about 0.85 V every second. The stock firmware behaves the
same, and this firmware only listens in passthrough, so the cause lies
outside the firmware. It is not yet known.

## Features

- Voltage, current and power in either direction, with peaks and a flow
  direction indicator.
- D+, D-, CC1 and CC2 line voltages.
- USB PD sink: fixed profiles up to 20 V (28 V over EPR), PPS, SPR AVS
  (9-20 V) and EPR AVS (15-30 V), chosen on the meter.
- Quick Charge trigger: 5, 9, 12 or 20 V over D+/D−, or
  Quick Charge 3.0 0.2 V steps from 3.6 V, checked against VBUS, and a probe
  that reports Quick Charge 2.0 or 3.0 and Class A or B. On USB-C the meter
  switches the charger out of PD for it by itself.
- SCP: checked adapter-type and rating register reads, retained
  Charger-info results, and an explicit SCP page that can set the output
  voltage and current limit within the charger's reported ratings.
- FCP: the voltages the charger lists (such as 5.2, 9 and 12 V) and its rated
  power, retained Charger-info results, and an explicit FCP page that
  requests one of them.
- Samsung AFC: identification by a 5 V request, measured 9 V and 12 V
  results in Full Scan, and a manual trigger for 5, 9 or 12 V.
- A full charger scan (hold OK on the charger page): Quick Charge, SCP, FCP, AFC, the PD
  offer, the EPR offer and, with the plug in the charger, the 5 A offer, on
  one page.
- Everything the charger says about itself: its full offer (EPR included),
  identity, ratings and status, and for a battery-powered source (a power
  bank, or a phone powering the meter) its battery's capacity and charge.
- Cable e-marker reading, and a 5 A cable test for the meter's plug.
- Passthrough mode: listens to the PD messages between a charger and a device
  without taking part.
- Brightness and auto-rotation, saved to flash.
- Charge (Ah), energy (Wh) and the time since the last reset, counted
  whichever page shows, and optionally kept across restarts (energy memory:
  Off, 5s, 10s, 30s or 60s).
- A power, voltage or current graph over the last 1, 2, 5 or 10 minutes.
- [Charging Logs](#charging-logs): flash-backed voltage/current and passive PD
  recordings and page snapshots, with read-only USB export and a
  [browser viewer](web-viewer.md).

## Limitations

What this firmware does **not** do, for now:

- **No SCP authentication.** SCP, FCP and AFC output control is only an
  explicit request on their pages, never automatic.
  Other protocols are not triggered. Beyond PD, QC and verified
  SCP detection, the overview names the Type-C current
  advertisement, the fixed D+/D- voltages some ports use to tell their
  current (`DIVIDER`, `1.2V DCP`) and the BC1.2 short once the Quick Charge
  test found it; a BC1.2 port looks like a plain USB port until then.
- **EPR is limited to 30 V, and EPR AVS is untested.** Fixed 28 V works
  with a real EPR cable and was tested on hardware. EPR AVS up to 30 V can be
  selected the same way but has not been tried on a charger. Fixed 36/48 V
  remain informational only. The fake marker remains 20 V/non-EPR.
- **Sink only.** The meter never acts as a source: no power role swap, no
  data role swap, no VCONN swap, no Cable_Reset.
- **Passthrough only listens.** It cannot change or inject anything between
  the charger and the device, and stops listening for good after a Hard Reset,
  a receive overflow or a malformed frame (until the next power-up).
- **Cable reading runs at fixed 5 V, needs a PD 3.x charger and the right
  orientation.** Above 5 V, hold OK drops to 5 V first. VCONN reaches only one
  CC pin, so a cable on the other side reads `TURN CABLE OVER`.
- **The 5 A cable test is non-standard**, and works only with the meter's plug
  straight in the charger. See
  [Full charger offer and 5 A without a cable](protocols.md#full-charger-offer-and-5-a-without-a-cable).
- **No live USB streaming.** The graph keeps up to ten minutes in RAM and is
  lost on restart. [Charging Logs](#charging-logs) records separately to flash
  and exports saved sessions from a dedicated read-only USB mode.
- **Line voltages and ripple are not user-calibrated.** Settings calibration
  corrects bus voltage and current, not these separate ADC inputs.
  The line voltages use an internal reference of 1083 mV, the stock
  firmware's value, rather than the reference manual's "about 1.1 V"
  (1100 mV, RM 16.3.2). A multimeter check on one unit matched it (D+ and D−
  within 5 mV from 0.55 to 3.23 V), but the manual gives no tolerance, so
  another unit may read a few percent off. CC1 and CC2 were not checked.
- **The meter's own CC pull-down acts stronger than standard.** In sink
  mode the CC pin in use sits at a bit over half the usual voltage: 0.92 V
  instead of 1.68 V on a 3 A charger, as if the pull-down were about 2.9 kΩ
  instead of 5.1 kΩ. Why is not known yet: a multimeter on the unused CC pin
  reads 4.2 kΩ, and still 6.4 kΩ with the pull-down switched off, which does
  not explain the voltage. The chargers tried so far work with it. The
  overview's `TYPE-C` current corrects for it; the PD chip's own level
  reading does not, so the startup `CC1`/`CC2` status reads one level low
  (see [PD Session](#14-pd-session)). Passthrough is not affected. How the
  value was found:
  - A USB-A port with an A-to-C cable pulls CC up to VBUS through a fixed
    56 kΩ resistor, so a pull-down R gives CC = VBUS × R / (56 kΩ + R). On
    the same port and cable, a phone's standard 5.1 kΩ read 0.46 V
    (passthrough) and the meter's own pull-down 0.27 V (sink mode). VBUS
    cancels out in the ratio: 0.27 / 0.46 = [R / (56 kΩ + R)] / [5.1 kΩ /
    61.1 kΩ], so R ≈ 2.9 kΩ.
  - Cross-check: six 3 A sources read 0.90–0.93 V on two meters and
    1.66–1.70 V on a tester with a 5.1 kΩ pull-down. With a current-source
    pull-up (330 µA for 3 A), CC = 330 µA × R, so R ≈ 5.1 kΩ × 0.92 / 1.68 ≈
    2.8 kΩ.
- **The chosen profile is not remembered:** every boot starts at 5 V.
- **Flash wear:** [Settings and energy memory](#what-is-saved) recycle space
  automatically, but flash has a finite erase life.
- **Not certified.** Compiling and hand-testing are not USB-IF or safety
  qualification.
