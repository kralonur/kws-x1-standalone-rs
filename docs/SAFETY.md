# Firmware safety contract

## Ownership and failure

The application owns clock startup, pins, interrupts, the display and I2C3.
The shared bus mutex covers whole transactions; PD AMS gating holds one lease
from status sampling through TXON without an executor turn. The HAL's bounded
transfer and bus-failure latch remain in place. Unexpected configuration, bus
errors, uncertain traffic and cancellation fail closed, without blind cleanup
writes, retries or a fresh receiver over an unknown FIFO boundary.

The PD session runs on its own interrupt-mode executor, above the thread-mode
tasks, so a frame draw cannot delay a reply past the source's
SenderResponseTimer (a draw measured up to 42 ms; the timer is at least 27 ms).
Its idle receive polls pause `IDLE_POLL_MS` (4 ms) so it does not starve them in
turn: polling every 1 ms took 79% of the CPU, 4 ms about 20%.
Everything it shares with the other tasks is behind a critical-section mutex, a
channel or an atomic.

The experimental meter-temperature display uses an additional analog input,
selected in ADC2 scans only while the System page is shown; other scans keep
only the four line inputs and internal reference. Channel selection changes
only while ADC2 is stopped. Its sensor and calibration are unverified, and a
floating input may look valid. The estimate is informational only and is not
used for safety or control.

Controller configuration is checked against the supplied baseline and read back
after writes. Interrupt registers are read-clear, never written. FIFO reads are
consuming operations, not a recoverable stream: the receiver marks itself halted
before its first await and only clears that mark on successful completion.
Packets have private, immutable bytes and are CRC-checked before publication.
Frames remain bounded to 35 bytes; extended traffic supports single chunks with
at most 26 data bytes, not arbitrary reassembly.

## Independent PD gates

All of these must authorize a transaction:

1. The pinned `pd-protocol` policy wrapper and its receive/transmit allowlists.
2. `fusb302-pd/src/phy.rs`, including native receive authorization and `send_sop`.
3. The portable framing decoder and local `service.rs` FIFO boundary checks.
4. The pinned `usbpd` engine, protocol layer and device policy manager.

New message support must be reviewed at every gate, not just the engine.

USB PD R3.3 V1.0 Alerts (Table 6.25 and Table 7.9) can refresh cached
answers. Update Power can arm Get_Source_Cap only with an established PD3
SPR contract. Policy and native transmit gates check authorization separately.
The reply goes through normal evaluation for the existing target; it cannot
authorize a new voltage or mode. Update Discovery can repeat an existing scan
at fixed 5 V but cannot start the first scan or request a move to 5 V.

The explicit partner port scan is PD3-only and runs from an established SPR
fixed 5 V contract; asked above it, the board first requests that contract
through the ordinary selection path. Both policy and native TX gates require
the requested scan; the native PHY also measures vSafe5V before each scan
request and otherwise defers it unsent. Get_Sink_Cap is sent only to a source
advertising dual-role power; USB PD R3.3 V1.0 section 7.5 and Table 7.4 let a
Sink-only port initiate it. SOP Discover Identity never uses the cable
transport or changes VCONN. The scan uses bounded seven-object replies, keeps
NAK/BUSY/timeout outcomes, and preserves the common SVDM version on later
requests until Hard Reset. Identity waits the 50 ms maximum of
tVDMSenderResponse (Table 7.10); another well-formed message in that window is
a Protocol Error (Soft Reset) and a malformed response fails closed. For PD3
Structured VDM requests the sink sends one NAK at the received version,
authorized by both TX gates (Table 7.2 and section 8.5). Attention and responses
get no reply (section 8.6.6). Identity requires the three mandatory VDOs;
absent or unknown Product Type VDO layouts are never decoded. Confirmation of a power change and
cable inspection are blocked during the scan; reset/cancellation revokes
pending scan work. Passthrough and cable-test boots cannot start it. No source
operation, role swaps or new reset permissions are added. Calculated input
watts and decoded identity fields are informational claims only; they never
authorize a request, role swap or VCONN change. Offline checks do not qualify
interoperability, timing under display load or physical protection.

Board limits, scheduling, voltage measurements and routing remain caller inputs.
The sink uses the unassigned identity convention; no VID or metadata is invented.
Protocol responses are not proof of physical fault detection or protection.

## Modes, resets and deviations

The slider is sampled three times at boot. Only three low samples select a
sink session; an uncertain level selects passthrough. Passthrough releases Rd
from a verified baseline and then listens without GoodCRC, transmission or
reset signaling. A changed configuration or any transmit evidence halts it.
The controller powers up with Rd on both CCs, and with a device's own Rd on
the same CC the pair can read as Ra (USB Type-C Table 4-36), so passthrough
releases Rd as early as it can: a strict charger may remove VBUS within
its detach debounce. After a power-up, main-region code releases it at reset,
before RAM initialization and clock setup (`reset_release`), by driving
I2C3's pins directly: only with the slider high, without the log chord, on
an idle bus, and only if DEVICE_ID and SWITCHES0 read their power-on values;
then it writes SWITCHES0 = 0x00. Any NACK or other value leaves the
controller alone. Before the upper region check, one high slider sample
then reads both registers again: the released value is accepted, the
power-on values are released and read back as before. The PD task, started
right after the upper check, then requires every configuration register at
the released baseline and halts on any mismatch. After a reset that kept power, the PD task
releases Rd itself from the full power-on baseline, before startup's flash
work; the log chord's boot leaves the controller alone. One high slider
sample already selects passthrough.
Startup waits for the samples (and the release) before any flash write
masks interrupts; the sink session and the sniffer still start after that
flash work.
The sniffer takes the active CC from the meter's own ADC readings of CC1
and CC2 when one line reads in the Rd range (0.25-2.0 V) and the other
below 0.15 V or above 2.3 V, so the controller's measure switches never
toggle while source and sink negotiate; otherwise it measures both CCs
with the controller as before.
A VBUS dip can reset the MCU while the controller keeps its registers. When
every register reads as the sniffer left it (released baseline, SWITCHES0
measuring one CC, POWER 0x07), passthrough writes nothing: Rd is already off,
and the sniffer resumes on that CC from its flush.
When both CCs read in the Rd range (a source with Rp on both pins and a sink
with Rd on both), the sniffer starts on CC1 and, until a message arrives,
moves its SWITCHES0 measure bit to the other CC every 12 s, between
messages, verifying the configuration after each move.
The hold diagnostic keeps Rd but does not start the policy engine.

A boot into a saved silent mode stops the sink after the CC check: verified
baseline, Rd on, automatic GoodCRC off, nothing transmitted. After nCapsCount
unacknowledged offers a source may switch to periodic idle offers (USB PD
section 7.32.4). It stays at 5 V, where a USB-C charger may take Quick Charge
requests on D+/D−. Under a PD contract the Quick Charge pages' OK and the
charger page's long OK (the full scan) enter silent mode through the cable
test's Hard Reset restart. After that Hard Reset
a source that hears nothing within NoResponseTimer (4.5-5.5 s) may send up to
nHardResetCount (2) more (USB PD section 7.31.5.4, Tables 7.10 and 7.12).
Some sources then recover by detaching. Each reset costs the VBUS-powered
meter a boot. A Quick Charge boot clears the saved silent mode
when its probe finishes or is cancelled, or after 10 s if still pending. This
leaves the current boot silent but prevents a later plug-in from running an
old probe.

A silent boot is left by a user action (OK on the PD profiles, PPS or AVS page,
or the scan's end). After saving the restart request and withdrawing the
legacy trigger, the meter waits for a fresh D+/D− release report. It allows
300 ms for a new VBUS average before starting on the boot's checked baseline.
Only the pre-write 4.5–5.5 V guard may be retried, each read period, for up
to 4 s including that settling time. Release alone is not proof of 5 V.

On a successful start, `restart_unheard` sends Hard Reset Signaling once
to restart the source as at attach. The PHY refuses it once anything was
received. The checked transition-to-default follows. If the voltage drop
or return cannot be verified, the meter reports the failed stage and
requires a replug; it does not retry the reset.
The full scan retains QC, then runs read-only SCP and FCP identification
and checks AFC at 5 V, 9 V and 12 V. It saves the current stage and completed results
(including available SCP ratings) for source restarts and the PD/cable boot.
Without PD, the scan completes on Charger info in the same boot without saving
a restart request. The final PD/cable part asks for the EPR offer and shows
the carried results.

SCP detection is read-only: only the type registers (0x7E, legacy 0x80/0x81)
and the rating registers (0x90–0x97, 0x9C) are read. Register writes exist
only in the explicit output session, started by a confirmed request on the
SCP page and never by a scan. It writes only the control, watchdog,
boundary and setpoint registers, keeps the charger's D+ protection bit and
temperature protection on, reads every write back, retries only damaged or
unanswered absolute writes (never a NACK), and ends on any mismatch,
fault or missed setpoint by releasing the lines to the charger's D+
protection and 2 s watchdog. A stop restores ordinary output mode and holds
the lines from Quick Charge until VBUS is back at 5 V, for at most 4 s.
A ping alone is not identification. The adapter verifies 5 V before
entry, checks its D+ drive at 2.6–3.0 V and D− idle low before transmitting,
and verifies 5 V after releasing the lines. The opposite D+ resistor-pair
encoding is not assumed correct: the ADC gate must validate it each attempt.

This AFC path performs no register reads: detection sends the 5 V request, which a
charger already at its default output keeps, and VBUS must still be at 5 V
afterwards. The meter requests 9 V or 12 V only after confirmation on the
AFC page or as part of the user-started Full Scan, after successful 5 V
entry. In the scan each voltage is verified separately, and the next
request or PD restart requires measured default VBUS after AFC reset and
line release. Back cancels further tests but still waits for the same fresh
VBUS check before a PD restart. If that check times out, the scan retains the completed
results and asks the user to reconnect instead. AFC keeps D+ at 0.6 V and
checks it at 0.5–0.7 V before transmitting.
Without status reads or a decoded reply, measured VBUS confirms an output.
The exchange checks all response pings using AFC's timing, not SCP's narrow
ping window or reply-byte parser; response data is skipped as in Samsung's
published driver. Detection does not establish support for higher voltages
or a current rating. An acknowledged but unmatched output can retry up to
five request groups total, spaced at least 300 ms apart; retries neither extend the
original 2 s deadline nor relax the 5% voltage check. Missing measurements
and loss of an applied voltage still fail rather than triggering retries.
A missed or lost voltage ends the request with a best-effort 100-UI
(16 ms) D− reset pulse, then releases D+; orderly shutdown uses that reset
as well. Releasing D+ alone is not assumed to restore AFC's default output.
Shutdown is bounded to 4 s, but a timeout is not proof of 5 V: Quick Charge
entry still requires a measured default output. Manual 5 V, 9 V and 12 V
switching has worked on hardware, but physical signaling, reset behavior
and charger compatibility are not electrically qualified.

SCP shares QC's exclusive D+/D− owner and is suppressed during passthrough
or a live PD session. Generation-tagged requests reject stale completions.
A terminal-result watch preserves evidence independently of display timing.
During a synchronous transaction, an exclusive borrow of the idle ADC2 owner
makes PB0 a digital input for 40 µs sync detection; its exact control word is
restored by a drop guard before ADC conversions can resume. GPIO unlocks
are interrupt-guarded. No other pin is reconfigured.

The portable PHY uses a DWT-derived microsecond clock, not the millisecond
Embassy tick. Transmit overruns, slow samples, invalid sync, ping, parity,
CRC or ACK get up to three attempts per register, each after a 100 UI idle
gap or a completed closing ping, then fail; every attempt releases the data
line. A NACK is an answer and is not retried.
Only valid programmable-adapter type responses produce an SCP finding.
The compact finding uses the two formerly reserved settings bits with a
new record tag (0x5f). The QC-only 0x5e records retain their field positions
and remain readable; old records with foreign evidence bits or a foreign
resume screen are rejected, not mislabelled as SCP confirmation. `SCP detected, 5V`
on the overview means verified capability; an applied output shows its
setpoint instead.

The Quick Charge 3.0 steps on its page go up to 12 V, or 20 V after a
probe found Class B, and enter and leave continuous mode through a 5 V
request; Quick Charge 2.0 offers only the voltages the probe saw followed.
The Quick Charge probe runs when Quick Charge first starts in a boot (OK on
a Quick Charge page, or the switch out of PD that OK there asks for), on a
long OK on the charger page without PD, and in the full scan; each page
that starts it warns it tests up to 20 V. It requests continuous mode and its steps first, then 5 V, 9, 12
and up to 20 V, so the load behind the meter must be rated for it, and it
ends on a 5 V request. Its Quick Charge 3.0 step pulse is a 1 ms busy wait,
which only an interrupt can lengthen: its levels also code a fixed request,
which a charger takes after 20 ms at the earliest.

The sink selects the CC that alone carries Rp. When both do (the meter's plug
sits in the charger's receptacle, which drives Rp on both pins), it listens
300 ms on each CC, Rd kept and nothing transmitted, and uses the one CC with
BMC activity; no activity or activity on both refuses the session as before.
During that listen SOP'/SOP'' reception is on with AUTO_CRC off, so cable
packets are only counted, never acknowledged; it is switched off and the FIFO
flushed before the baseline is verified again.
When exactly one quiet CC is above the 2.1 V MDAC level (the charger powers
VCONN there; Rd lines stay below 2.04 V), the other CC is taken as the
talking line and the listen is skipped, as the source firmware decided from
its CC voltages, so the session can acknowledge the charger's early SOP'
Discover Identity requests.

At the default SPR 5 V contract, a Source can interrupt Get_Source_Cap_Extended
with Get_Battery_Cap and then immediately send Source_Capabilities_Extended.
This is still a Protocol Error (Table 7.1). Before Soft_Reset the PHY checks
the next queued packet, or polls through tReceiverResponse from the query's
GoodCRC. Only a complete PD3 Source/DFP answer with the next MessageID after
a validated battery request is accounted for as the interrupted query's reply.
Only this overlap check ignores the request's final padding byte. It still
requires a one-byte payload and a valid battery reference. The reply contents
are not used. Other queued traffic still blocks reset, and the contract must
be renegotiated through the usual checks.

SOP Soft_Reset is independently gated in policy and PHY. Hard Reset is allowed
only in validated mandatory cases, the user-started cable test restart below
and leaving a silent boot (above), never the optional SinkWaitCapTimer case
and never as generic fault recovery. There is no Cable_Reset or power-role swap.
After sent/received Hard Reset, the checked transition-to-default restores the
baseline without changing Rd, observes VBUS fall to vSafe0V and return to the
local 4.5–5.5 V window (vSafe5V starts at 4.75 V, USB PD Table 4.9),
then restarts the MCU. Because the meter is VBUS-powered, it may lose power first.
BIST handling retains its separately armed and bounded path.
A session that never heard the source (no packet received, nothing sent, no
PHY error), as on a port without PD, restores and verifies the same baseline
and keeps the shared bus open. Any other failed session leaves the PHY as it is
and latches the bus.

Sink-initiated AMS normally requires a quiet line, empty RX FIFO and, under PD3,
SinkTxOK. **The board explicitly retains a nonstandard stale-SinkTxNG override**
(USB PD section 7.2): after a quiet 100 ms window, a final atomic quiet-line
and empty-FIFO sample permits sending. It is not a compliance claim or a default
for other callers. Missing GoodCRC still follows the gated protocol-error path. With the meter's plug in the
charger (Rp on both CCs) a quiet BC_LVL 1 is treated the same way: the
talking CC was measured at BC_LVL 1 for a whole PD3 contract.

The override exists because the board's powered Rd acts like about 2.9 kΩ
instead of 5.1 kΩ, so BC_LVL reads every Rp level one band low: SinkTxOK
shows as the SinkTxNG band (BC_LVL 2), and SinkTxNG as BC_LVL 1. At BC_LVL 2
the override therefore sends under what is really SinkTxOK, only 100 ms late.
At BC_LVL 1 it may send under a real SinkTxNG, which is the remaining
deviation.

Cable inspection retains explicit CC2 VCONN routing and bounded SOP'/SOP''
queries in the reviewed fixed-5 V scope, not general VCONN role negotiation. It never
starts in a session whose startup saw Rp on both CCs: CC2 is then the
charger's own CC pin, so VCONN would be driven into the charger.
The board's 51 ms receive and 1000 ms no-progress bounds, request limits,
refresh intervals and UI confirmation behavior are unchanged.

**EPR is explicitly confirmed and bounded** (USB PD section 7.30). The board
advertises EPR capability in its SPR RDO, EPR Sink Capabilities and SKEDB; the
reserved Fixed Sink PDO bits remain clear. Only fixed 28 V and AVS at or below
30 V/5 A are requestable. The EPR maximum PDP is bounded at 150 W. A real EPR
cable is required; the fake marker remains 20 V/non-EPR.

The offer query alone never enters EPR. Confirmation starts the ordered
Enter/Ack/Succeeded handshake under one continuous entry timer. A pre-Ack
Not_Supported preserves the SPR contract (section 9.2.27.2.1). Another entry
requires confirmation after at least 100 ms (section 7.4.5, Table 7.10). Independent
policy and native wire gates review mode messages, bounded capability chunks,
exact RDO/PDO copies and keep-alive exchanges. Every request in EPR mode is an
EPR_Request. Exit first establishes an SPR-object contract; stopping first
requests 5 V and exits before reception is disabled. Hard Reset clears EPR
state and uses the EPR transition-to-default timing boundaries.

Keep-alive is scheduled at 375 ms on the interrupt executor, with native
receive cancellation protection. Missing Ack causes Hard Reset. Telemetry
records keep-alive count and maximum observed SOP silence; this is not proof
of compliance under load. Hardware timing with continuous rendering remains
unverified and requires an explicitly approved hardware test.

**The board also retains a nonstandard cable identity** (`EMARKER` in
`pd_spr_phy`), as the source firmware did. Only when the meter's own plug sits
in the charger's receptacle (Rp on both CCs at startup) and the boot runs the
user-started 5 A cable test is SOP' reception on. In the full firmware the test is the last part
of the full scan. In PD-only, only an explicit half-second OK + Left on
Charger with an active sink offer and direct plug can schedule the test.
Use the meter with the output disconnected. Back ends the test. In PD-only
holding OK always requests an ordinary PD scan, including when leaving
the test. Entering the scan and ending the test, the meter saves the
next boot's mode, ends the session at its idle contract (the stop path, held
1 s), and sends Hard Reset Signaling through the PHY's own Hard Reset gate
(`Session::restart`): the charger cycles VBUS and VCONN and starts over as at
attach, and the checked transition-to-default follows. Releasing Rd did not
make the charger detach, so it is not used. The test runs only on a boot
after a power-up (no reset cause flag other than power-on, reset pin or
multiple), once its mode was cleared and read back before any task starts;
any other boot runs normally and clears the mode later, so neither a reset
during the clear nor a later one can repeat the test. The test boot stays on
the charger page at its 5 V contract: navigation keeps that page and passes only the EPR offer request
and the restart, and the PD session drops any other command. While the test runs:
that plug is then the cable between charger and meter (board rating 4-30 V,
0-12 A). A SOP' Discover Identity from the charger is acknowledged by the
FUSB302 automatic GoodCRC (its Cable Plug bit is the sink role bit, clear) and
answered with a 5 A, 20 V passive cable identity; other SOP' Messages get no
reply. The reply keeps the port's own GoodCRC timer origin and transmit
evidence. A cable that follows the meter's receptacle is not covered by this
identity: the load behind the meter must be rated for what is requested. SOP'
reception is switched off again before the baseline is verified.

## Startup, memory and persistent storage

Clock startup parks on HRC before changing PLL factors and verifies the final
state before publishing frequencies. The display retains its initialization,
window offsets and wire byte order. SRAM2 holds only the 64.8 KiB framebuffer;
startup initializes it before tasks run. The stack stays in SRAMH/SRAM1, leaving
SRAM3 unused. Stack high-water use is shown under
**Info → System → Timing and Memory**.

The application starts at `0x10000`. Release code plus initialized data must
fit below the footer descriptor at `0x433fc` (209916 bytes), enforced by the
FLASH length in `memory.x` and by the packager. This layout reserves 16 bytes
before the checksum at `0x4340c`; it is not a measured bootloader size limit.
Standalone packaging uses the established checksum/trailer offsets and
`0x44000` erase ceiling. It generates the container directly from the release
application, zero fill and the fixed descriptor. No copied baseline application
code or data is embedded. The descriptor fields remain undecoded. The canonical
payload length is `0x33640` (210,496 bytes, 3,289 chunks), producing the 26-sector
erase range `[0x10000, 0x44000)`. Bootloader and settings regions remain outside
that range. The generated layout passed batch checks and final bootloader
verification on Linux.

The PD stack, protocol crates and FFT tables run outside the bootloader's
erase range. Upper code starts at `0x44000` and ends before `0x64000`.
On first boot the unpacker runs from RAM
with interrupts disabled. In a standalone image it checks both compressed
streams' lengths and hashes before writing the upper region. In a two-stage
image it checks the main stream first, then receives the upper region from
the flasher if the matching region is not already installed. It verifies the
upper region before installing the main firmware over itself and resetting.

Installer writes are fenced to the build's upper code region and the
application erase range. A sector that already holds its bytes is skipped;
a sector is erased only when a word is neither wanted nor blank. The unpacker
never erases a sector containing unread stream bytes; `firmware-pack` replays
the same unpacking to verify the erase boundary before packing. Device data
at `0x6e000` and above is outside the installer write range.

The backlight is lit while the unpacker works and blinks on failure. An
interrupted upper transfer can be retried with the exact same two-stage
image; an interrupted main write may require flashing again from the factory
bootloader. On a normal boot, the firmware checks the upper region against
its expected hash before using it and shows a missing-code screen if it does
not match. See [update recovery](flashing.md#recover-from-an-interrupted-update).
Matching hashes do not establish runtime safety or authorize flashing.

Settings, diagnostic logs and energy memory use only the sectors from
`0x72000` through `0x7c000`, never the final `0x7e000` boot-swap sector.
New settings and diagnostic allocations exclude the energy pair at `0x78000`
and `0x7a000`. A legacy settings claim there is read-only. Diagnostic builds
append from the high end and skip the reserved settings partner, even after
an interrupted move. Normal builds do not append diagnostics.

Settings append changed 8-byte records (a word and its complement) after
editing. Boot reads legacy `KWST` sectors in ascending address order, ignoring
incomplete records. Writes go after the last occupied record, never into a
hole. Only scan continuations persist protocol findings. A silent restart
reserves room for its cancellation, including companion records. A stale
request without that room is ignored at boot.

On rollover, prefer a blank sector, then a legacy settings sector whose
removal leaves the same decoded settings and calibration, and finally, only
in non-logging builds, a retired `KWLG` diagnostic sector. These are separate
from Charging Logs and snapshots. The unused second header word holds the
partner index and generation with their complements. Generation zero on a
surviving legacy claim reserves the destination before erase; boot still
merges the legacy records, excluding that destination. If no header can
hold this intent (e.g. a torn word), recycling an older settings sector also
requires a complete independent source. If an interrupted erase or seal leaves
no proof of ownership, that sector is left untouched, even if it costs capacity.

The writer seals the destination before copying, so an interrupted first
snapshot can be identified even without a source intent. It writes and
verifies the complete snapshot, then commits `KWST` last. Only adjacent
generations coexist (1 through 255, then 1 again). The newer copy wins
regardless of address. An interrupted rotation leaves the previous copy
and its authorization to reuse the partner intact. Only that inactive
partner is erased. This protects rollover, not
atomicity across several independent record appends. With no safe destination,
changes stay in RAM. Failed attempts remain failures until a change triggers
another save. The settings page distinguishes full storage from write failure.
Old settings decode with energy memory Off. Startup applies the saved brightness
to PWM immediately rather than initializing PWM to 60% while the renderer
assumes the saved level is already applied.

Energy memory defaults Off, with no totals writes or restoration on boot.
Enabled intervals are 5, 10, 30 and 60 seconds. Charge/energy integrate fresh
voltage and current-magnitude samples, independent of navigation. Failed samples
or gaps over one second break integration; missing usage is not invented.
By default, elapsed time since the last reset counts on through them. In active
mode, only intervals bounded by two samples above 0.2 W in either direction
count; missing samples and gaps over one second do not count.
The selected interval checkpoints changed totals; enabling or changing an enabled
interval, and resetting totals, also checkpoint immediately. Disabling memory
preserves the live counters but ignores old checkpoints on the next boot.

Before I2C, panel DMA or protocol tasks start (and only after the upper code
check succeeds), energy preparation automatically migrates recognized `KWLG`
legacy logs inside the dedicated pair. It is not a blanket erase of unused
flash. Without a committed journal header or migration intent, both sectors
must be entirely blank or have that known legacy ownership tag; settings and
unknown data stay untouched. The legacy log's header has three unused words at
bytes 4..16. One word commits `ENMG` migration intent only after both sectors
were checked; a torn word is skipped in favor of another blank header word,
never reprogrammed. The survivor's tag/intent remain while its partner is erased
and given a complemented energy header. That energy header then remains while
the survivor is erased. A power cut during either erase or claim therefore
retains proof of the pair's ownership, and the next boot resumes preparation.
This one-time migration also runs with Energy memory Off. Blank or initialized
pairs incur no recurring cleanup write or erase; unknown data is never cleared.

Absent migration, the energy journal claims its pair only after verifying both
sectors blank. The complemented version/ownership header in either sector
establishes ownership of both, permitting recovery after a torn erase of its
partner. Boot recovery never erases a sector with a valid energy header, so
existing checkpoints are preserved. A pair in the previous record format
(`EN01`, without elapsed time) migrates once: its sector holding the newest
checkpoint keeps its header while the partner is erased, given that checkpoint
(elapsed time zero) and only then the current header, after which the old
sector is erased. A power cut at any step leaves either the old header and its
checkpoint or the new header and the carried one.
Each 60-byte record contains a sequence, three u64 counters (charge, energy,
elapsed time), their word-wise complements and a final nonblank commit word. Boot scans both claimed sectors,
skips incomplete records and chooses the newest valid sequence. A full sector
rotates to its partner, erasing only the older checkpoint sector. The newest
complete checkpoint and its ownership header remain intact until the replacement
is committed. A write/erase error stops further energy writes for that boot and
is shown on the Energy page, separately from occupied/unclaimable storage.
The read-only System storage section reports all six sector headers, their
erased-word counts, and the last failed flash operation's start address/error
flags this boot. Low bits retain EFM flags; bit 6 means a rejected software
precheck and bit 7 a read-back verification failure. These diagnostics do not
claim sectors or authorize erasing unknown data.
Power loss can lose usage since the last checkpoint;
there is no power-fail interrupt or guaranteed last-second flush.

The firmware reserves five sectors in `[0x64000, 0x6e000)` and append committed
records without erasing during recording. The export boot mounts that journal
read-only and does not start a writer. Clearing requires recording disabled,
a passthrough boot and explicit confirmation; only recognized log sectors are
erased, with the slider and measured 5 V rechecked before each erase.
Page snapshots share the journal and are erased when the logs are cleared.
The [Web Viewer](web-viewer.md) reads exported files in the browser; it does not
access the meter's USB interface, modify storage or flash firmware.

Both programming and erase narrow and restore the EFM window, run from RAM with
interrupts disabled and read back their result. The sector erase routine is
shared with the unpacker; the energy runtime adapter exposes only the energy
pair. Boot-time journal erases require verified upper code and precede I2C,
panel DMA and protocol tasks. At runtime the meter task holds the I2C lease
after its panel transfer ends for energy saves; settings rollover takes the
display lock and then the I2C lease. SysTick coalesces masked interrupts;
both journals use DWT core-cycle counting and the SysTick phase to replay
missed millisecond driver ticks, leaving one pending hardware tick to the
handler. This preserves nominal integration time but does not remove the
interrupt pause. Datasheet rev 1.61 table 3-55 specifies
up to 20 ms plus six HCLK cycles for sector erase. Live PD response timing, the
cycle-counter compensation and power-cut recovery require explicitly approved
hardware validation; host fault-injection tests and a build do not qualify them.

The pair holds 136 checkpoints per sector. Datasheet table 3-56 specifies at
least 10,000 erase cycles (20-year retention at 85 C): two-sector rotation gives
about 2.72 million checkpoints, roughly 157 days at 5s or five years at 60s of
continuous running, not an endurance guarantee. Settings and energy storage
are outside both firmware install regions and survive updates. Flash references:
[erase/program timing and endurance](https://oss-nc-beijing-2.cecloudcs.com/doc-ds/DS_HC32F460SeriesDatasheet_Rev1.61.pdf),
[EFM operations](https://oss-nc-beijing-2.cecloudcs.com/doc-rm/RM_HC32F460_F45x_A460SeriesReferenceManual_Rev1.5.pdf).

The Rust `firmware-pack` CLI takes the built firmware and unpacker, validates
their vectors and sizes, packs the release, generates the standalone layout using
`firmware-image::build_container`, and exclusively creates a new output file.
No original firmware or scripting runtime is required. Its offline audit checks
the confirmed image hash, repacks the supplied builds, and requires the
image to match the reconstructed canonical container byte-for-byte, including
length, zero fill, descriptor, checksum, marker and zero trailer/alignment.
The generated erase envelope is checked against the application ceiling.
These checks do not establish bootloader acceptance or runtime safety.

The Rust `flasher` accesses the bootloader and USB installer. It checks the
exact candidate hash, container framing/checksum and erase ceiling before
discovering hardware, and keeps the validated payload in memory rather than
rereading the image after approval. It has no hash deny list, accepts stock/custom
application layouts and zero-pads a partial final HID report. Neither acceptance
nor padding establishes runtime safety. Bootloader mode is required before erase.
Transport and protocol errors stop without retries. Final bootloader verification
code 4 permits one additional full erase-and-write pass with the same approved
image; a second failure stops without restoration or reboot. The tool never
restores another image. Only successful verification permits the final reboot
command.
`--dry-run` never discovers/opens a device, and refuses combination with `--info`.

No flashing, probing or other device I/O is authorized by a build or migration.
Any hardware operation requires explicit approval; programming requires the
exact image and hash. `--info` is device I/O, not an offline validation command.
