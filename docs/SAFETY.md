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

## What decides about a PD message

Three layers, each with its own checks:

1. `firmware-core/src/pd_spr.rs` (`Selection`) is the policy: what is asked, when, and
   which voltages and currents can be selected at all.
2. The `pd-sink` engine owns the protocol. A Request can only be built from an object of
   the charger's current offer, within its limits. Messages that a sink may not send do
   not exist there.
3. `fusb302-pd/src/port.rs` is the radio: CRC and framing, the permission to start, and
   the write and exact readback of every controller setting. The bus gate checks the line
   again right before the transmission.

Every Request, answer and reset is tested on a PC with simulated controller registers and
a real source engine (`firmware-core/tests/pd_session`).

USB PD R3.3 V1.0 Alerts (Table 6.25 and Table 7.9) can refresh cached
answers. Update Power can arm Get_Source_Cap only with an established PD3
SPR contract. The reply goes through normal evaluation for the existing target; it cannot
authorize a new voltage or mode. Update Discovery can repeat an existing scan
at fixed 5 V but cannot start the first scan or request a move to 5 V.

The explicit partner port scan is PD3-only and runs from an established SPR
fixed 5 V contract; asked above it, the board first requests that contract
through the ordinary selection path. Get_Sink_Cap is sent only to a source
advertising dual-role power; USB PD R3.3 V1.0 section 7.5 and Table 7.4 let a
Sink-only port initiate it. SOP Discover Identity never uses the cable
transport or changes VCONN. The scan uses bounded seven-object replies, keeps
NAK/BUSY/timeout outcomes, and preserves the common SVDM version on later
requests until Hard Reset. Identity waits the 50 ms maximum of
tVDMSenderResponse (Table 7.10); another well-formed message in that window is
a Protocol Error (Soft Reset) and a malformed response fails closed. For PD3
Structured VDM requests the sink sends one NAK at the received version
(Table 7.2 and section 8.5). Attention and responses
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

When both quiet CC pins look like loaded Rp, the sniffer alternates the
receiver between them until a CRC-checked partner packet identifies a pin.
It checks the passive configuration before switching, waits for an idle
receiver, turns off reception and verifies the FIFO boundary before changing
the measurement pin. Only startup flushes the FIFO. A late frame at that
boundary stops capture rather than assigning it to the wrong pin. The
meter never asks the endpoints to repeat a missed exchange.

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
when its probe finishes or is cancelled, in its sixth start in a row, or after
10 s if still pending. This leaves the current boot silent but prevents a later
plug-in from running an old probe.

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

One case needs no drop. After the restart into a silent boot or the scan's PD
part, or the one that ends the 5 A cable test, the receiver stays on for 2 s with nothing acknowledged. A charger that
keeps VBUS up but still sends a valid message in that time has no contract: it
offers its capabilities again, or the unanswered message ends in its own Hard
Reset. The meter then restores the checked baseline and resets itself instead
of asking for a replug. A steady VBUS without messages still stops. So do the
restart into the 5 A cable test, which needs the power cycle, and a normal boot,
where a charger's own Hard Resets could repeat this without end.

The saved full scan and the standalone Quick Charge, SCP, FCP and AFC tests retry an
early entry failure. If the initial short was seen but D− did not stay low, the meter
releases both lines. It waits for the line driver to report idle and for 10 s of silent
boot uptime (nCapsCount × maximum tTypeCSendSourceCap). This is not proof
that PD offers have stopped. The retry requires a new default VBUS reading
and the complete handshake. A second failure in the same boot is final.
Output requests are never retried by this entry path.

Only on a passive 2.7 V / 2.7 V signature, QC detection and read-only
SCP/FCP probes prepare the divider. In a full scan without PD, QC pulls
only D+ low and samples both lines immediately. D+ must read below 0.25 V
(the CHY100 VDAT(REF) minimum). The meter switches D+ to 0.6 V on the
first sample with both lines below 0.25 V, within 300 ms. It does not wait
for another VBUS average or write a checkpoint between these levels.
Other QC tests and SCP/FCP still pull both lines low for 300 ms and
require both to read low throughout. Missing samples or VBUS outside
4.5–5.5 V abort preparation. No low reading here counts as evidence of
a short or its release.

A full scan without PD releases any previous QC output and waits for
default VBUS rather than reusing that session. The handshake starts its
timer on the first 0.5–0.7 V pair, not on the drive command. It requires
a match on the next sample and a sustained D− release. D+ must stay in
that band and VBUS in the default window. After release the meter checks
these levels and low D− for at least 310 ms (a fresh VBUS average) and
again after saving the requests checkpoint. A failed check releases both
lines without starting the QC voltage tests. There is no automatic QC retry.

In a PD-silent boot, a power loss before the result repeats the test. The scan's Quick
Charge stage and a standalone test start at most six times in a row. The sixth start
saves the boot that follows it in advance, so another power loss ends them. The scan's
SCP, FCP and AFC stages are repeated once.

The full scan retains QC, then runs read-only SCP and FCP identification
and checks AFC at 5 V, 9 V and 12 V. It saves the current stage and completed results
(including available SCP ratings) for source restarts and the PD/cable boot.
The final PD/cable part asks for the EPR offer and shows the carried results.

Without PD, a full scan waits for the initiating OK hold to be released
before saving its checkpoint or starting QC. A second key cancels the
prompt, as does a live PD offer. This keeps the original hold from
blocking recovery if the first drive interrupts power.

A user-started local test saves its tab before probing. A full scan
always saves **Charger**, never a standalone trigger. Its marker reuses the
otherwise empty QC/SCP fields for a diagnostic checkpoint at the start of
each stage. During QC, the line task waits for a save attempt before the
initial drive and before the first probe request. On a divider port it also
saves a checkpoint after two consecutive 0.5–0.7 V pairs, so a slow
write cannot hide the confirming sample. After each save it reads the current
request, both lines and VBUS again. D+ must still be mid and D− low at
default VBUS before probing. There are at most three extra settings records,
none per pulse or sample. A failed write can leave an earlier checkpoint.
A checkpoint cannot supply a protocol finding, authorize an output or
resume a full scan.
Completion and Back clear the marker. After power loss the meter consumes
it before starting tasks. A warm reset or failed clear disables recovery;
the diagnostic can still be inspected on Charger.
Quick Charge, AFC and full scans require a new OK gesture after release.
For Charger the three idle polls can complete during display initialization.
A key held across startup still blocks input until all keys are released.
After a local interruption the only automatic probes are read-only SCP
and FCP identification. The meter must clear the marker first, see no key pressed
and find a quiet sink port without PD. A reconnect can look like a power
cut, so it starts from scratch, never using earlier measurements, ratings
or setpoints.

A standalone probe retries that protocol once. For a local full scan,
one new identification pass requires a `QC DIVIDER` or `QC HANDSHAKE`
checkpoint and the power-on flag alone. Before each handshake the meter
checks for 4.5–5.5 V and both undriven data lines at or below 1 V for
300 ms. It verifies the short and sustained release as in a local scan,
but discards the QC session. Only a definite SCP answer leads to FCP.
There is no divider pull-down, raised D+, communication reset, QC or AFC
request, or new boot marker. Any key cancels the pass and must be released
before a new hold.

SCP detection is read-only: only the type registers (0x7E, legacy 0x80/0x81)
and the rating registers (0x90–0x97, 0x9C) are read. Register writes exist
only in the explicit output session, started by a confirmed request on the
SCP page and never by a scan. A zero or rejected voltage or current step
leaves the page read-only. A short OK on that result does not start
another probe. Saved ratings are for display, never permission to write.
The output session writes only the control, watchdog,
boundary and setpoint registers, keeps the charger's D+ protection bit and
temperature protection on, reads every write back, retries only damaged or
unanswered absolute writes (never a NACK), and ends on any mismatch,
fault or missed setpoint by releasing the lines to the charger's D+
protection and 2 s watchdog. A stop restores ordinary output mode and holds
the lines from Quick Charge until VBUS is back at 5 V, for at most 4 s.
A ping alone is not identification. For SCP and FCP the meter verifies
5 V before entry and after releasing the lines. It checks default VBUS,
D+ and D− idle low on each detection step that transmits. D+ must be at
0.5–0.7 V. Only after ten silent discovery pings may the final five
use raised D+ (2.6–3.0 V). A malformed ping prevents that change.
After a register reply the raised level may drop to 2.5 V: 2.56 V was
measured in a working SCP session. The 0.5 V minimum at the lower level
never changes. The meter yields between discovery attempts and rechecks
VBUS and both lines. A valid discovery ping opens the first read in that
same checked step. Register retries use fresh opening pings at that level.

Only after a valid discovery reply and exhausted read retries may identification
try **one** communication reset. It rechecks default VBUS and both lines, waits
16 ms with D− released, samples it low, then drives it high for 16 ms and low
for 160 µs before release. D+ must stay at the 0.6 V setting: raising both
lines could request 20 V. After at least 300 ms and fresh voltage and line
checks, one new ping can start identification from scratch. No reset on
silent discovery, local timing failure, a negative reply or an output request.
A failed check stops transmission even if the screen retains the original
register error. A VBUS failure takes priority.

This AFC path performs no register reads: detection sends the 5 V request, which a
charger already at its default output keeps, and VBUS must still be at 5 V
afterwards. The meter requests 9 V or 12 V only after confirmation on the
AFC page or as part of the user-started Full Scan, after successful 5 V
entry. In the scan each voltage is verified separately, and the next
request or PD restart requires measured default VBUS after AFC reset and
line release. Back cancels further tests but still waits for the same fresh
VBUS check before a PD restart. If that check times out, the scan retains the completed
results and asks the user to reconnect instead. AFC always keeps D+ at 0.6 V and
checks it at 0.5–0.7 V before transmitting.
Without status reads or a decoded reply, measured VBUS confirms an output.
The exchange checks all response pings using AFC's timing, not SCP's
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
Embassy tick. Startup explicitly sets SysTick to priority zero so it keeps
running under the external interrupt mask. Only an SCP/FCP transmit sync
defers the tick: two or three nominal 40 µs pulses through the edge that
starts the next bit or ping. That interval includes any pending tick work;
interrupts are not disabled for the whole bit, ping or transaction. A sync
counts GPIO setup time, with a 36 µs minimum wait and a 44 µs upper guard.
These software timings are not a measurement of the physical waveform.
Transmit overruns, slow samples, invalid sync, ping, parity,
CRC or ACK get up to three attempts per register, each after a 100 UI idle
gap or a completed closing ping, then fail; every attempt releases the data
line. A NACK is an answer and is not retried. During a released 100 UI
recovery gap the transport restores the incoming interrupt mask. The gap
still runs for at least 16 ms. Timed exchanges, including the driven AFC reset
pulse of the same length, keep the transaction mask.
Only valid programmable-adapter type responses produce an SCP finding.
The compact finding uses the two formerly reserved settings bits with a
new record tag (0x5f). The QC-only 0x5e records retain their field positions
and remain readable; old records with foreign evidence bits or a foreign
resume screen are rejected, not mislabelled as SCP confirmation. `SCP detected, 5V`
on the overview means verified capability; an applied output shows its
setpoint instead.

The Quick Charge 3.0 steps on its page go up to 12 V, or 20 V after a
probe found Class B, and enter and leave continuous mode through a 5 V
request. The Quick Charge 2.0 probe offers a higher voltage only after
VBUS rises from below the ±5% band into it and passes the protocol's
midpoint check. A partial rise cannot enable a higher setpoint or Class B.
An unmatched request allows 310 ms beyond the 610 ms transition budget
for the monitor's current average and one fresh average (two groups of
64 bus/shunt pairs at 1.21 ms per conversion, INA electrical characteristics).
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
This is a Protocol Error (Table 7.1). The meter sends one Soft_Reset, the contract is
negotiated again at the same voltage, and the interrupted question is not repeated.

A Hard Reset is sent only where USB PD demands it, for the user-started cable test
restart below and to leave a silent boot (above), never in the optional
SinkWaitCapTimer case and never because of a controller fault. There is no Cable_Reset or power-role swap.
After sent/received Hard Reset, the checked transition-to-default restores the
baseline without changing Rd, observes VBUS fall to vSafe0V and return to the
local 4.5–5.5 V window (vSafe5V starts at 4.75 V, USB PD Table 4.9),
then restarts the MCU. Because the meter is VBUS-powered, it may lose power first.
BIST Carrier Mode lasts 45 ms and is only answered at fixed 5 V.
When a session ends for any reason, the controller is reset to its power-on baseline
and all registers are verified: Rd on, nothing acknowledged. The shared bus then stays
open and measuring goes on. The bus is latched only if a transfer or this check fails.
Every boot starts with the same reset, because the controller can keep its registers
through a power loss that is long enough to restart the meter. If the check fails at
boot, PD stays off and the bus open.

Sink-initiated AMS normally requires a quiet line, empty RX FIFO and, under PD3,
SinkTxOK. **The board explicitly retains a nonstandard stale-SinkTxNG override**
(USB PD section 7.2): after a quiet 100 ms window, a final atomic quiet-line
and empty-FIFO sample permits sending. It is not a compliance claim or a default
for other callers.

The permission is read with the CC comparator, not from BC_LVL: the board's powered Rd
acts like about 2.9 kΩ instead of 5.1 kΩ, so BC_LVL reads every Rp level one band low.
`SINK_TX_OK` in `pd_spr_phy` puts the threshold between the two levels for this Rd, and
`INSPECTION_SINK_TX_OK` does the same while VCONN is on CC2 and only another resistor is
left on CC1. The override is thus only used under a real SinkTxNG, or with the default Rp
level that some chargers show when the meter's plug sits in them.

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
requires confirmation after at least 100 ms (section 7.4.5, Table 7.10). Every request in EPR mode is an
EPR_Request. Exit first establishes an SPR-object contract; stopping first
requests 5 V and exits before reception is disabled. Hard Reset clears EPR
state and uses the EPR transition-to-default timing boundaries.

Keep-alive is scheduled at 375 ms on the interrupt executor. Missing Ack causes Hard Reset. Telemetry
records keep-alive count and maximum observed SOP silence; this is not proof
of compliance under load. Hardware timing with continuous rendering remains
unverified and requires an explicitly approved hardware test.

**The board also retains a nonstandard cable identity** (`EMARKER` in
`pd_spr_phy`), as the source firmware did. Only when the meter's own plug sits
in the charger's receptacle (Rp on both CCs at startup) and the boot runs the
user-started 5 A cable test is SOP' reception on. The test is the last part
of the full scan (a long OK on the charger page, above) and ends with Back on
the charger page. Entering the scan and ending the test, the meter saves the
next boot's mode, ends the session at its idle contract and sends Hard Reset
Signaling (`pd_trial::restart`). An explicit restart skips the manual Back
hold (1 s), not the EPR exit, quiet-link or voltage checks. The charger
cycles VBUS and VCONN and starts over as at attach, and the checked
transition-to-default follows. Releasing Rd did not
make the charger detach, so it is not used. The test runs only on a boot
after a power-up (no reset cause flag other than power-on, reset pin or
multiple), once its mode was cleared and read back before any task starts;
any other boot runs normally and clears the mode later, so neither a reset
during the clear nor a later one can repeat the test. The test boot stays on
the charger page at its 5 V contract: navigation keeps that page and passes only
the EPR offer request and the restart, and the PD session drops any other
command. Back restarts the charger and the meter even without a contract, or
after the session has stopped. While the test runs:
that plug is then the cable between charger and meter (board rating 4-30 V,
0-12 A). A SOP' Discover Identity from the charger is acknowledged by the
FUSB302 automatic GoodCRC and answered with a 5 A, 20 V passive cable identity; other SOP' Messages get no
reply. One register bit fills bit 8 of every automatic GoodCRC. The test sets it,
because on SOP' it is Cable Plug, and a charger may ignore an answer that does
not come from a plug. On SOP the same bit then reads as the source role, which
a receiver must not verify (USB PD Table 6.2). A cable that follows the meter's
receptacle is not covered by this identity: the load behind the meter must be
rated for what is requested. SOP'
reception is switched off again before the baseline is verified.

## Startup, memory and persistent storage

Clock startup parks on HRC before changing PLL factors and verifies the final
state before publishing frequencies. The display retains its initialization,
window offsets and wire byte order. SRAM2 holds only the 64.8 KiB framebuffer;
startup initializes it before tasks run. The stack stays in SRAM1, leaving SRAM3
unused. No static crosses from SRAMH into SRAM1 at `0x20000000`: an access
spanning the two corrupts data (errata 2.2.1). `memory.x` starts SRAM1 with the
largest task pools and fails the build if the rest no longer fits below. Stack
high-water use is shown under **Info → System → Timing and Memory**.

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

The PD stack, protocol crates, FFT tables, and the drawing code for the
charger's PD details and the ripple screen run outside the bootloader's erase
range. Upper code starts at `0x44000` and ends before `0x64000`.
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
hole. Only scan continuations persist protocol findings. Both local and
silent probe requests reserve room for their cancellation, including any
companion records. A stale silent request without that room is ignored at boot.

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

The stock firmware rotates its own charge, energy and time counter through four
sectors, two of which are this pair. That counter is erased only while Energy
memory is on, at boot or when the setting is turned on. The sector must hold
nothing but its 16-byte records (first word `000000A1`, or `A2A1` in the lower
half) followed by blank words, and the partner must be blank. The partner gets
the energy header first, so after a power cut the next boot finishes the erase.
A header cut short, with nothing after it, is erased and written again.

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
