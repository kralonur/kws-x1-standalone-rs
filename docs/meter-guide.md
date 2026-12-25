# Meter guide

**Lite is the default in this fork.** See [CSV Lite](#csv-lite) for its single-session recorder.
The Charging Logs menu, multi-session journal, snapshots and CHARGE LOG drive
apply only to the optional `charging-logs` build. Lite ignores the saved recording preference.
Stop recording and export any files you need before switching. Reinstalling
the full build restores access and can resume recording if it was left on.
Live PD Sniff, the graph history in RAM, Energy Memory and USB firmware
updates work in both versions.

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
| OK + Left | – | Hold 0.5 s on the live Graph tab in Lite to view the saved CSV curve |
| OK + Right | – | Hold 0.5 s to browse HIST on live Graph in Lite or save a [page snapshot](#page-snapshots) in the full build |

The pages sit in three groups: **Monitor** (Overview, Lines, Energy, Graph, Stats, Ripple, FFT), **Trigger**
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
  each other as through a plain cable. The PD chip powers up with its
  pull-downs on, so the meter turns them off as early as it can: while both
  the meter's and the device's are on, a strict charger may take them for no
  device and cut the power, which restarts the meter. The meter measures and logs their PD
  messages; it never sends, never acknowledges and never resets. Available
  tabs are Overview, Lines, Energy, Graph, Stats, Ripple and FFT in Monitor, and PD Sniff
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
| **Graph** | Power, voltage or current over 10 seconds to three hours | Tap OK for trace, then window. In Lite, hold OK **inside** either selector for cursors. Holding OK on the live tab clears history. |
| **Stats** | Current and maximum values for the selected window | In Lite, tap OK for voltage dips. |
| **FFT** | Spectrum, p-p, RMS and peak frequencies | In Lite, while running, tap OK for averaging and again for peak hold. |
| **Ripple** | bus ripple waveform, smoothed peak-to-peak voltage, mean-removed RMS and nominal time per division | OK focuses the time per division; OK moves to the vertical scale, then run/hold; Left/Right change the one in `< >`; hold OK: restore the defaults; Back exits |
| **PD Profiles** | the charger's fixed profiles, `ACTIVE` on the one in force; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right to choose, OK requests it, Back cancels; in `LEGACY MODE` OK switches back to PD |
| **PPS** | the charger's PPS ranges, the set voltage and current limit, the live output; `ACTIVE` or `NOT APPLIED`; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right voltage (20 mV, 100 mV held), OK, current limit (50 mA, 250 mA held), OK requests; in `LEGACY MODE` OK switches back to PD |
| **AVS** | the charger's eligible SPR and EPR AVS ranges, the set voltage and the current the meter asks for at it, the live output; `ACTIVE` or `NOT APPLIED`; with PD off for QC/SCP only `LEGACY MODE` | OK, Left/Right voltage (100 mV, 500 mV held), OK requests; in `LEGACY MODE` OK switches back to PD |
| **QC 2.0** | 5, 9, 12 and 20 V and `OFF`, the voltages the charger ignored greyed out, the status on its row; under a PD contract only `PD MODE` | OK tests the charger, then opens at 5 V with the choice open (under a PD contract it first switches the charger out of PD); Left/Right choose, OK requests and closes the choice, Back closes it; the request stays in force on other screens until `OFF` |
| **QC 3.0** | the step range, the set voltage, VBUS, D+ and D−; under a PD contract only `PD MODE` | OK tests the charger, then starts continuous mode at 5 V (under a PD contract it first switches the charger out of PD); Left/Right move it by 0.2 V (repeats held); OK or Back closes it; the steps stay in force on other screens until `OFF` on QC 2.0 |
| **SCP** | identification, then the set voltage and current limit, the live output; `ACTIVE`, `SETTING`, `STOPPING` or `FAILED` | OK tests adapter-type registers; after a detection with ratings, OK, Left/Right voltage (20 mV, 100 mV held), OK, current limit (50 mA, 250 mA held), OK applies; Back cancels an edit, then leaves the page with the output still in force; hold OK: stop the output, or rescan when none runs; PD must stop first |
| **FCP** | identification, then the voltages the charger lists and `OFF`, the status on the requested row (`WAIT`, `SETTING`, `ACTIVE`, `STOPPING`); under a PD contract only `PD MODE` | OK tests the charger, then opens the choice at the voltage in force, else the first; Left/Right choose, OK requests and closes the choice, Back closes it; the request stays in force on other screens until `OFF`; hold OK: stop the output, or rescan when none runs; PD must stop first |
| **AFC** | identification, then 5 V, 9 V, 12 V and `OFF`, the status on the requested row; under a PD contract only `PD MODE` | as FCP |
| **PD Session** | sink: session state, CC levels, the source's offer and the port check (a dual-role device's sink PDOs and identity). Passthrough: CC pin, Rp level and the latest PD messages | OK to scroll; hold OK: port check (drops to fixed 5 V first, PD 3.x only) |
| **Charger** | the offer (`*` = needs a 5 A cable), the charger's identity, maker and peak ratings, power status and source info, the battery of a power bank or a phone powering the meter, QC, SCP, FCP and AFC results | OK to scroll; hold OK: full scan (Quick Charge, SCP/FCP identification, AFC voltage tests, PD, EPR, and the 5 A cable test with the plug in the charger) |
| **Cable** | the cable's e-marker: a readable summary (type, speed, rating, length, alt modes, maker), identity, ratings, status and modes | OK to scroll; hold OK to read the e-marker (drops to fixed 5 V first) |
| **System** | serial number, firmware version, estimated meter temperature, I2C bus state and counters, frame and button timing, stack use, `LAST RESET:` cause | OK to scroll |
| **Settings** | `BRIGHTNESS` (5 levels, 60% at first), `ROTATION` (`AUTO` follows the tilt sensor, `NORMAL`, `FLIPPED`), `ENERGY MEMORY`, `TIMER`, `CALIBRATION` and either `SHORTCUTS` (Lite) or `CHARGING LOGS` (full) | Left/Right row, OK change it, Left/Right value, OK or Back done |

**PD-only controls.** In ON/SINK with no load connected, hold OK for 0.5 s
on Charger to restart into a normal PD scan. Release the keys after each scan.
With the meter plugged directly into a source, hold OK + Left instead for
the dedicated 5 A test. While locked on 5A TEST, press OK to scroll, Back to
restart normally or hold OK to return to a regular Charger scan.

The selector pages only show the offer until a sink session has one. A
profile is requested only after the final OK; Left/Right alone just preview.

The heartbeat dot blinks while the meter runs. **Red means the sensor bus is
closed**: readings stop (`--.--`), and the System page says why. That happens
after a bus error, or after a failed PD session left the PD controller in an
unknown state. A port without PD does not close it.

### What is saved

Brightness, rotation, the energy-memory interval, timer mode, calibration and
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

The optional full build includes Charging Logs. Firmware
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

Firmware v0.15.0 uses the same log format and storage area as v0.14.0.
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
everything fits on one screen. Charger and Cable add their hold action,
`hold OK scan` and `hold OK read`, which replaces `BACK groups` when
everything fits.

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
- **Hint row**: `< > row  OK pick  BACK exit`, or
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

The meter starts on **Overview** (tab `OVERVIEW` in Monitor). All five fonts
use intermediate colours along diagonal edges, including units, menus and
plot labels. Small text uses lighter smoothing to keep thin strokes clear.
The grid, plotted samples and the spectrum bars are drawn separately.
The large layout is always on. Long labels still use a smaller font when
needed to fit. Earlier text-size preferences are ignored.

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
  - `PD`: the charger sent an offer, no contract known yet.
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
    (section 8.3.4); no rating is published.
  - `BC1.2`: a dedicated charging port with D+ shorted to D- (`5V
    shorted`). Only the Quick Charge test can see the short, so this shows
    after it ran.
  - `USB`: plain USB power (Type-C default current, or no Type-C at all).
  - `NONE`: no source identified yet.
- **Status text** after the protocol, in white: the CC pin in use (`CC1` or `CC2`),
  then one of `no source`, `5V default`, `5V 1.50A`, `5V 3.00A`,
  `offer, 5V`, the contract (for example `9V 3.00A`), or the Quick Charge
  and port values above.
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

The **Energy** screen (tab `ENERGY` in Monitor, after Lines) uses the same
smoothing, including over the reset sweep. It shows charge in Ah and energy
in Wh, with three decimals, and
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

#### CSV Lite

Hold **Left + Right** for 0.5 s to start or stop recording. Look for red REC
on Overview and a red mark on other screens. The first calibrated reading is
saved, then every three seconds the average of the readings since the last row.
Missing readings leave gaps in elapsed time. Yellow **NO DATA** on Overview, or
a yellow mark elsewhere, means that readings stopped and nothing is being saved.
The journal
holds 5,115 samples with all five sectors available. Old log sectors are skipped.
Recording never resumes automatically or replaces a saved session.

Stop and disconnect the meter. Leave its output empty and set OFF/PASS.
Hold **Left + Right** while plugging into a 5 V PC data port. Copy
`MEDIDAS.CSV` from the read-only **KWS CSV** volume, then eject and unplug.
The file uses a semicolon delimiter and decimal comma. Its columns are elapsed
seconds, volts, absolute amps and watts (average volts times average amps).
Excel can open it with Spanish locale.

To erase only the Lite session after copying it, use the same setup but hold
**OK + Right** at plug-in. Release both, then hold OK alone for two seconds
at the erase prompt. Back cancels. Wait for CSV CLEARED before unplugging.
**Back + OK** at plug-in remains the firmware bootloader.

#### 4. Graph

<img src="../pictures/graph_screen.webp" width="480" alt="Graph screen">

The **Graph** tab plots the newest point on the right. Tap OK to select
the trace with the arrows. Tap OK again to choose a time window and once
more to finish. Back closes either selector.

Choose **AUTO** between 3 h and 10 s to fit the current session to the full
plot width. The timer starts with the first poll after startup or Graph reset,
including gaps and time spent on other tabs. Each column spans one tenth of
the displayed duration. At three hours AUTO becomes a rolling three-hour view.
Graph starts in AUTO. All fixed windows are still available.

AUTO keeps 200 ms peaks for the last 60 complete seconds and the current
partial second. Each second is replaced by its average only once the entire
second has left the fast tail. From there to ten minutes, the plot uses
one-second averages. Older blocks retain the highest of those averages over
up to 30 seconds. A brief spike may look smaller after averaging. A/B freezes
the trace and the timing of both transitions. In Lite, HIST starts with the smallest fixed
window covering the session, with a one-minute minimum. Back restores live
AUTO. Changing the span does not reset the history or toggle CSV recording.

- The 10 s and 30 s windows show independent 200 ms peaks per trace.
- The 1, 2, 5 and 10 minute windows show one-second averages.
- The 30 minute, 1, 2 and 3 hour windows keep the latest 600 one-second averages
  and show earlier peaks in 30 second blocks. The block at the join can be partial.

The meter keeps all resolutions in RAM while powered. Gaps stay blank.
Stats shows NOW and MAX for the selected window. Hold OK directly on the
live Graph tab to erase history. A restart also clears it.

**Lite controls**

The top strip follows the selected trace in its own colour. It shows live
voltage (also in ZOOM), current magnitude or power to three decimal places.
Updates are paced at about four per second, independent of the window's
peaks and averages. Dashes indicate missing data. With A/B cursors open,
NOW marks the live reading while the trace and cursor values stay frozen.

Choose ZOOM next to voltage to fit the vertical axis to the visible voltage
range. The label shows both limits. The minimum span is 200 mV.

To inspect a trace, **tap OK first**, then hold OK for half a second with
either selector open. This freezes a copy of the displayed trace. The meter
keeps recording into the live history. Move A with the arrows. A tap moves one
data point, and holding an arrow moves faster. A's time is relative to the
newest block. Tap OK to place B at A, then move B. The footer gives the
absolute time separation and signed B minus A. These times refer to blocks,
so they cannot locate a peak within a block. Missing readings show dashes.
Tap OK again or use Back to resume the live view.

**View a saved recording (Lite)**

Hold both arrows for half a second on live Graph to start recording. Repeat
on the live screen to stop. After a normal boot, hold **OK + Left** for half
a second on live Graph. The **CSV** heading distinguishes the saved session
from the live plot. Arrows select power, voltage or current. OK or Back
restores the original live view. Recording continues while browsing if it
was active. The record shortcut is disabled inside this read-only view.

This uses the same validated rows as USB export. Each point is the average
up to the recorded time, nominally every three seconds. Missing intervals
appear as gaps. After power loss an unfinished row can be lost. Recording
does not resume automatically. The 200 ms live history is RAM-only.

**Browse a past peak (Lite)**

After startup, hold **OK + Right** for half a second on the live Graph tab.
At power-up this combination opens the CSV erase confirmation instead.
HIST freezes up to three hours of RAM for the selected trace. Live history
and any active CSV recording continue. The header shows the selected value.
Negative times count back from the newest point in the snapshot.
If the snapshot is empty, press Back, wait for data and re-enter.

- Tap Left for older or Right for newer records. Hold to move faster.
- Tap OK to zoom around the selection. The span cycles down from 3 h through
  2 h, 1 h, 30, 10, 5, 2 and 1 min, then wraps. Fast views start at 1 min.
- Hold OK in HIST to move A, tap OK to move B, then tap OK to browse from B.
  Holding OK on a normal A cursor also enters HIST for spans of at least 1 min.
- Back restores the original live window.

The footer shows the selected resolution. AUTO retains its 200 ms tail in
HIST. The rest of the last ten minutes uses one-second averages. Each older step represents the peak of those averages over a
30-second block, possibly partial at the transition. Its time marks the
block start. Zoom cannot recover the peak's exact time or duration.

Tap OK on Stats for DIPS. A stable level of at least 3 V within 3% for one
second arms the detector. A reading at least 10% below that level starts an
event. Recovery to 95% ends it. A stable lower plateau can rearm it after
two seconds. Observed time runs from the first to the last low reading.
One sample has unknown duration. A gap disarms detection. The counter and
last event stay in RAM. Hold OK on DIPS to clear them. OK or Back exits.
PD voltage changes can count as events. The 100 ms meter poll can miss
brief dips, and power loss clears this information.

#### 5. Ripple

<img src="../pictures/ripple_screen.webp" width="480" alt="Ripple screen">

The **Ripple** screen (tab `RIPPLE` in Monitor, after Stats) captures fast
bus-voltage variations. Statistics cover 1024 samples; the plot shows at
most 640, so peaks can lie outside the visible trace.

In Lite the FFT numbers refresh about four times per second while the plot
continues live. Tap OK on a running FFT to select AVG. Use the arrows to
choose OFF, 4, 8 or 16. The first N captures use their arithmetic mean,
then an exponential average of linear bin magnitudes with weight 1/N.
Tap OK again for PK and toggle it with the arrows. Yellow dots retain the
maximum per column on the same relative scale as the live bars. Hold OK
within either setting to clear both accumulators. Changing a setting or
the timebase also clears them. OK from PK or Back returns to the FFT tab.
The charging-logs build retains its original Graph, Stats and FFT controls.

RIPPLE and FFT aim to start a new capture every 33 ms while running.
The display takes the latest available capture and can skip frames under
load. HOLD pauses acquisition. The kS indication describes the sampling
rate inside a capture, independent of how often the screen refreshes.

- **`mV p-p`**: highest minus lowest sample, smoothed over the last 90
  captures (about 3 s at the target rate): 65% their average, 35% their maximum, a blend
  recovered from the stock firmware. It restarts when the timebase changes
  or the capture resumes.
- **`RMS`**: ripple RMS with the capture's mean removed, not total bus RMS.
  An oscilloscope's RMS can include a nonzero mean and is not always directly
  comparable.
- **`V` / `A`**: live bus voltage and signed current, including during hold.
- **`AUTO` / `LOCK …mV/div`**: automatic (default) or fixed vertical scale,
  2–500 mV/div.
- **`~50us/div`** selects the nominal time per division. Use Left/Right
  to step through 3, 5, 6, 10, 15, 20, 30, 50, 60, 100, 120, 200, 240
  and 500 microseconds. The eight divisions use all 224 horizontal pixels.
  Bins preserve low and high samples. Short windows interpolate between
  samples without adding measured data.
- **`1500kS`** means 1,500,000 samples per second during a capture.
  The title gives the nominal rate rounded to the nearest thousand,
  calculated from the same clock and conversion timing as the FFT.
  Warnings take priority. There are pauses between captures.
- From 3 to 20 us/div the ADC uses 8 bits at 1.5 or 1.875 MS/s according
  to the clock profile. At 3 us/div the screen spans 36 or 45 samples.
  Each step is roughly 6 mV at the amplifier input with a 3.3 V reference.
  Shorter settling can also reduce accuracy. For small ripple choose 30
  us/div or longer for 12 bits. At 500 us/div the rate is about 160 kS/s.
  Signals above half the sample rate can alias. Analog bandwidth has not
  been characterized.
- **Spectrum** (purple, on FFT): the whole capture's frequency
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
- **Hint row**: `< > tabs  OK pick a profile` (`< > tabs  OK select/scroll`
  with the scrollbar), then while choosing
  `OK request  BACK cancel`. Before the charger's offer arrives it
  reads `< > tabs  waiting for offer`; in `LEGACY MODE`,
  `< > tabs  OK back to PD`. While EPR is being entered or left, or after it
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
  `< > amps  OK request`, or `< > tabs  waiting for offer`; in
  `LEGACY MODE`, `< > tabs  OK back to PD`.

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
  `< > tabs  waiting for offer`; in `LEGACY MODE`,
  `< > tabs  OK back to PD`.

#### 9. QC 2.0

<img src="../pictures/qc2_screen.webp" width="480" alt="QC 2.0 screen">

This is the **QC 2.0** screen (tab `QC 2.0` in Trigger): Quick Charge 2.0
fixed voltages, to request one. It is laid out as the PD Profiles screen;
[Quick Charge](protocols.md#quick-charge) explains the switch out of PD, the test and
the requests.

- **Rows**: 5, 9, 12 and 20 V, then `OFF` (`plain USB`). Before the test
  20 V reads `Class B only`; after it a voltage the charger ignored is greyed
  out with `charger ignored it` (`needs Class B` on 20 V) and cannot be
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
  `D+ and D- are not shorted` or `NO QUICK CHARGE` / `D- stayed high` when
  the charger has no Quick Charge.
- **Hint row**: `< > tabs  OK pick a voltage`, then while choosing
  `OK request  BACK cancel`, and `< > tabs  OK change` once a
  request runs. Until the charger follows it: `< > tabs  handshake`,
  `< > tabs  waiting for VBUS`, `OK change  output unchanged`,
  `OK change  no D+/D- short` or `< > tabs  OK change  D- stayed
  high`. Before the test `OK test charger, up to 20V`, during it
  `BACK stop  up to 20V output` (`BACK` once it failed); in
  `PD MODE`, `OK switch to QC, up to 20V`.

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
- **`MAX VOLTAGE`**, **`MAX CURRENT`** and **`MODE`** (`LVC`, `HVC` or
  `LVC + HVC`, with `DETECTED`): shown instead when the charger is found but
  its ratings are incomplete (`ratings not reported`), so no output can be
  set.
- **`TESTING SCP` / `adapter identification`**: the test runs.
- **`SCP DETECTED`, `NO SCP`, `SCP NOT VERIFIED` or `SCP NOT TESTED`**: the
  result, with the reason below it (for example `TYPE NOT PROGRAMMABLE`), or
  `no output requested`.
- **`PD MODE` / `PD must stop before SCP detection`**: a PD contract holds
  the charger.
- **Hint row**: `< > tabs  OK test SCP`, and `BACK stop` while it runs.
  Once the ratings are read, `OK adjust  hold OK rescan`, then
  `< > volts  OK next: current` and `< > amps  OK request` while editing,
  and `OK adjust  hold OK stop` while an output runs; without
  complete ratings, `< > tabs  OK rescan SCP`. In `PD MODE`,
  `OK switch to SCP detection`.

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
  Once the voltages are read, `OK choose  hold OK rescan`, then
  `OK request  BACK cancel` while choosing, and
  `OK change  hold OK stop` while a request runs. A failed request
  shows its reason here instead. In `PD MODE`,
  `OK switch to FCP detection`.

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
- **`TRY ACK ACC RDY`**: request written, acknowledged with GoodCRC (`G`:
  GoodCRC seen without the send-done flag), `Accept` received, `PS_RDY`
  received. `Y` yes, `-` not yet.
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
  - `SEL:P07.02 05.00A [V] OK`: the selection being prepared (`P` for PPS,
    `A` for AVS; `[V]` or `[I]` for the value being changed).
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
| `0004` | Hard Reset received |
| `0005` | PD controller fault |
| `0006` | unexpected transmission |
| `0007` | receive buffer overflow |
| `0008` | malformed message |
| `0009` | unexpected acknowledgement |
| `000A` | request refused by the meter's checks |
| `000B` | message queue full |
| `000C` | polling budget used up |
| `000D` | transmit timeout (row 6 then shows `TO S1 IA N H`) |
| `000E` | could not complete the session |
| `000F` | protocol error from the charger |
| `0010` | PPS keep-alive deadline missed |
| `0011` | Hard Reset needed |
| `0012` | message not acknowledged |
| `0013` | VBUS drop or return not verified after a Hard Reset |
| `0014` | VBUS problem during a BIST test |
| `0020` | session stopped |
| `0021` | unsupported controller |
| `0022` | charger offer failed the safety checks |
| `0023` | charger protocol error |
| `0024` | received message discarded |
| `0025` | Hard Reset received |
| `0026` | transmit failed |
| `0027` | request declined |
| `0028` | no offer from the charger (port without PD) |
| `0029` | sending blocked |
| `002A` | PD engine error |
| `002B` | session ended without a contract |
| `002C` | Hard Reset sent |

#### 15. Charger

<img src="../pictures/charger_screen.webp" width="480" alt="Charger screen">

This is the **Charger** screen (tab `CHARGER` in Info): what the charger says
about itself, plus QC tests and SCP, FCP and AFC identification. The PD
parts are the charger's claims; legacy results come from active probes. It
scrolls (OK) through the parts; a long offer takes two screens.

**`CAPABILITIES`**

- Each row ends with the advertised or calculated maximum power in watts,
  rounded to two decimal places. The meter also shows these ratings in a
  captured Charger Offer in PASS. Actual consumption appears on Overview.
  - `FIX 9V 3A 27W` gives the voltage times the rated current.
  - `PPS 5-16V 2.8A 44.8W` uses the top voltage. For a PPS Power Limited
    profile the calculation also respects the reported SPR PDP. If that
    limit is unavailable, the row shows `LIM`.
  - `AVS 9-20V 3/3.25A 65W` shows the currents up to 15 V and above
    15 V, with the larger of the two bands' maximum powers. Equal currents
    appear once. A 15 V offer appears as `AVS 9-15V 3A 45W`.
  - `EAVS 15-48V 140W` uses the advertised EPR PDP. The display can show
    voltages beyond the meter's 30 V request limit.
  - `VAR` uses the top voltage and maximum current. `BAT` uses the
    advertised battery supply power.
  - `RAW xxxxxxxx`: an object type the meter does not decode.
- **`*`** after a row: offered at that current only with a 5 A cable. Then
  the note `* ONLY WITH 5A CABLE`.
- **Notes**:
  - `HOLD OK: FULL RESCAN` / `QC/SCP/FCP/AFC; RESTARTS` (`ALL + 5A TEST; RESTARTS`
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
  - `NO PD SESSION`, `NO OFFER YET`.
- **`KEEP:---- GAP:----MS`** (last row, in EPR mode): how many keep-alives
  the meter sent, and the longest gap between two PD messages it saw, in ms.

**`QUICK CHARGE 2.0`** and **`QUICK CHARGE 3.0`**

Quick Charge reports nothing itself, so these show the result of the full
scan or the last Quick Charge test, measured on VBUS:

- **2.0**: the class (`CLASS A, UP TO 12V` or `CLASS B, UP TO 20V`), then
  `YES` or `NO` for each fixed voltage, `5V` to `20V`. `NOT SUPPORTED`
  when the charger took no 9 V.
- **3.0**: `SUPPORTED` with `RANGE 3.6-12V` (up to 20 V for Class B) and
  `STEP 0.2V`, or `NOT SUPPORTED` / `NO 0.2V STEPS`.

A failed handshake shows one `QUICK CHARGE` section with `NOT A CHARGING
PORT` or `NO QUICK CHARGE`. Before any result it shows `NOT SCANNED YET`
with `HOLD OK: FULL RESCAN` and `(QC/SCP/FCP/AFC AND PD)`, or without a PD
contract `NOT TESTED YET` with `HOLD OK: FULL SCAN` and `(QC/SCP/FCP/AFC)`,
which runs QC, read-only SCP and FCP identification, then AFC voltage tests
and returns to Charger info without opening the trigger controls.

**`SUPERCHARGE (SCP)`**

<img src="../pictures/charger_scp_screen.webp" width="480" alt="Illustrative SCP and FCP results on the Charger screen">

*(Illustrative Charger view scrolled to the SCP and FCP sections.)*

Always present. `SCP DETECTED` requires
programmable-adapter type registers with checked framing, parity and CRC,
and a measured 5 V output. Reported low/high-voltage modes are capabilities,
not a negotiated output or current allowance. `NO SCP` means the charger
showed it has none: no reaction to the entry handshake, no answer to the
first read (`NO DIGITAL RESPONSE`), or a type that is not programmable
(`TYPE NOT PROGRAMMABLE`). `SCP NOT VERIFIED` means the test itself went
wrong (a damaged reply, timing, or a VBUS or line check); it includes the
live failure reason and does not mean unsupported. `NOT TESTED YET`
means no result. The result and any reported voltage, current, step and
power ratings survive scan restarts alongside QC. `RATINGS NOT AVAILABLE`
means the summary has type confirmation but no usable ratings. A new normal
attachment does not inherit a previous charger's SCP proof.

**`FAST CHARGE (FCP)`**

Always present, after SCP. `FCP DETECTED` lists the charger's voltages
(`VOUT: 5.2 / 9.0 / 12.0V`) and `MAX POWER` when it reports one. After the
full scan's restart, the highest voltage (`VOUT: UP TO 12.0V`) and reported
power are retained, not the full voltage list. `NO FCP`, `FCP NOT VERIFIED`
and `NOT TESTED YET` mean what they do for SCP. The result is kept in its own flash record beside the settings
and carried through the scan like SCP's.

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
inferred. `NO AFC`, `AFC NOT VERIFIED` and `NOT TESTED YET` mean what they do
for SCP. The results survive the scan's PD restart.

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
- **`CC RD OFF`** (passthrough only): when the meter turned its CC pull-downs
  off after power-up, in ms after the firmware started. The time before that
  (power-up and the bootloader) is not counted.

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

<img src="../pictures/settings_screen.webp" width="480" alt="Settings screen in the full build">

This is the **Settings** screen (Back on the overview): display preferences,
energy persistence, timer mode and calibration. The full build also has
[Charging Logs](#charging-logs).

- **`BRIGHTNESS`**: five bars, 20%, 40%, 60%, 80% and 95%. Saved; the backlight
  starts at the restored level, not always the default 60%.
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
- **`SHORTCUTS`** (Lite only) opens the built-in reference. From the
  Brightness row press Left, then OK. The arrows turn pages, OK advances
  and Back returns to the menu. Left from the first page jumps straight
  to USB startup keys. Button combinations are ignored inside the guide.
  Reading the guide leaves an active CSV session running.
- **`CHARGING LOGS`** (full build only): OK opens recording controls and log clearing.
- A failed settings save shows a storage-full or write-failure warning in
  place of the hint row.
- **Hint row**: `< > row  OK edit  BACK exit`, then
  `< > dimmer/brighter  OK done`, `< > rotation  OK done`,
  `OK done  shorter = more wear` or `< > elapsed/active  OK done`;
  on `CALIBRATION`, `OK calibrate  hold OK reset`; on
  `SHORTCUTS` or `CHARGING LOGS`, `OK open  BACK exit`.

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

Passthrough shows seven screens: Overview, Lines, Energy, Graph, Stats, Ripple and FFT in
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
- **`SNIFF STOP …`**: listening stopped: `CC ?`, `GUARD`, `VERIFY`, `DRIFT`
  (register checks), `FLUSH ST`, `BUS`, `HARD RESET`, `RX OVERFLOW`,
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
  `STARTING` or `WAITING FOR PD TRAFFIC`.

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
