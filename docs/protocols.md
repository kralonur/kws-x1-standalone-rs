# Charging protocols and charger tests

[Project home](../README.md) · [Meter guide](meter-guide.md) · [Safety contract](SAFETY.md)

- [SCP](#scp), [FCP](#fcp), and [AFC](#afc)
- [Quick Charge](#quick-charge)
- [Full charger offer and 5 A without a cable](#full-charger-offer-and-5-a-without-a-cable)

Standalone Quick Charge, SCP, FCP and AFC tests resume across charger restarts while
leaving PD. Once the handshake succeeds, the meter clears the saved restart
without waiting for identification to finish. Standalone results stay in RAM.
Full scans save their stage and findings across required restarts.

**`CHARGER NOT READY`** (`Try 2 of max 6, may restart`): a charger that gets no
answer to its PD offers may still be trying PD, and D− staying high then says nothing
about the protocol. The meter releases both lines and tests once more at 10 s after its
start. Such a charger may cut the power several times first, about every 5 s, which
restarts the meter and the test. The number counts these starts: a charger that keeps
the power on stays at 1. If it also cuts the sixth, a standalone test returns to PD and
a full scan goes on with its PD part. A charger that does not connect D+ to D−, like
most PD-only chargers, is not waited for. Back cancels.

## SCP

The [SCP screen](meter-guide.md#11-scp) shows each field. Open **Trigger → SCP** and press OK. Under PD, the first OK switches to a
PD-silent boot and starts SCP detection automatically. After BC1.2 entry and
a successful discovery ping, the meter reads [adapter type 0x7E](https://github.com/Huawei-Dev/android_kernel_huawei_kirin970/blob/f99bc558da4d80203fe5a50143f244b27faab1d2/drivers/hwpower/cc_protocol/adapter_protocol/adapter_protocol_scp/adapter_protocol_scp.c#L1046-L1168),
with 0x80/0x81 fallback when appropriate, and the read-only rating registers
(voltage and current ranges, steps and rated power). Each read gets up to
three attempts. Rated power is shown only when the charger reports it. Back
stops the probe.

### SCP and FCP discovery

[Huawei's driver](https://github.com/Huawei-Dev/android_kernel_huawei_kirin970/blob/f99bc558da4d80203fe5a50143f244b27faab1d2/drivers/hwpower/cc_hardware_ic/switch_capacitor/sc8545/sc8545_protocol.c#L416-L489)
and its [retry limit](https://github.com/Huawei-Dev/android_kernel_huawei_kirin970/blob/f99bc558da4d80203fe5a50143f244b27faab1d2/drivers/hwpower/cc_hardware_ic/switch_capacitor/sc8545/sc8545_protocol.h#L25-L30)
distinguish link discovery from register access. The meter sends up to
three groups of five discovery pings, waiting at least 82 ms before each
group. Unanswered attempts are at least 20 ms apart to check cancellation,
VBUS and both data lines. A valid reply opens the first register read:
the meter sends the command after 1.5 measured bit intervals (nominally
240 µs, within Figure B.12's 1–2 UI request window), not after another
line task step and ping. This is a compatibility experiment. Only checked
register responses identify SCP or FCP. Read retries use fresh opening
pings without restarting discovery or switching D+.

[NXP, slide 22](https://community.nxp.com/pwmxy87654/attachments/pwmxy87654/ftf2016/7/1/MHW-N1922%20Smart%20USB%20Fast%20Charging%20Products.pdf)
describes keeping D+ at 0.6 V after BC1.2. Table B.2 of the
[approval draft on the YD/T 3815-2021 registry page](https://hbba.sacinfo.org.cn/portal/online/12bebc74402d9eced9cc0440ef6e4f87f204873b3c79b0816c27ef88a54f8416)
also lists a 2.6–3.0 V SCP detection source. The meter starts at 0.6 V.
Only if the first ten pings see **no response activity** does it raise D+
for the final five, allowing 40–80 ms for the rise. This split is a
compatibility choice, not a prescribed sequence. A malformed pulse is
not a valid ping, but prevents switching levels. Outputs keep the level
at which the charger responded. AFC has its own handshake.

Tables B.3 and B.4 give 144–176 µs per bit and 2304–2816 µs per ping.
The 23% receiver clock tolerance is not an extra allowance on pulse width.
The receiver accounts for timestamp uncertainty, measures the clock from
the ping and waits through the fifth bit interval at the slowest clock.

If a read exhausts its retries after discovery at 0.6 V, identification can
try one communication reset (Appendix B.3.4, Figure B.11). After checking
VBUS and the lines, the meter waits 100 UI with D− released, checks it low,
drives it high for 100 UI (16 ms) and low for one UI, then releases it.
After 300 ms and fresh checks, one new discovery ping starts the first
register again. This is not a PD reset or a voltage request. It is never
used with raised D+, on silent discovery, for a negative answer or a local
timing fault, or when setting an output.

### Output control

The voltage and current step registers (`0x96` and `0x97`) must both
give positive increments. The SCP and Charger screens distinguish a checked
`NACK` from either zero encoding (`0x00` or `0x80`). A damaged reply still
fails the probe. Table B.14 of the approval draft gives maximum increments,
not defaults for missing values in Table B.19. The meter does not guess.
On a read-only result, short OK neither probes nor requests power. Hold OK
to rescan. Older snapshots retain their original hint and cannot tell why
a step was missing.

When the charger reports complete ratings (voltage and current ranges, both
steps and rated power), OK on the SCP page opens the setpoint: Left/Right
change the voltage like PPS (20 mV, 100 mV held, rounded up to whole
reported steps), OK moves to the current limit (50 mA, 250 mA held), and a
final OK applies it. Nothing is written before that
OK. The meter then re-enters SCP, re-reads the ratings, checks the request
against them, the rated power and its own 4–30 V / 5 A envelope, and enables
protocol output mode with the charger's D+ protection bit and temperature protection left on and a 2 s
watchdog. Current is lowered before a voltage change and raised only after
it. Every write is read back; a damaged or unanswered reply is retried up to
three attempts, as for reads, and a NACK ends the request. The session is refreshed
every 500 ms.

The output counts as `ACTIVE` once VBUS is within 5% of the setpoint; it
must get there within 2 s and stay there. A missed setpoint, protection or
mode loss, readback mismatch or failed transaction ends the request and
releases the lines, so the charger's D+ protection and watchdog return it to
5 V; OK starts a new request. Back only cancels an edit, restoring the
preview to the output in force, or leaves the page: like Quick Charge, the
output stays in force on other screens. Hold OK on the SCP page stops it:
the meter restores ordinary output mode and releases the lines, which pass
to Quick Charge only once VBUS is back at 5 V or 4 s have passed. No authentication registers are written.

Charger info retains the result; the overview says `SCP` / `detected, 5V`
only with confirmed evidence at default VBUS, not as an active SCP power
contract. Existing PD and QC requests take precedence. Full scans run this
identification after QC and before PD/cable checks. Failures remain unverified.

This is an active digital probe, not passive voltage-signature detection.
Even after successful detection, the meter checks D+ and D− again before
activating the output. `LINE LEVEL CHECK FAILED` means the meter could not
read the lines, D+ was outside 0.5–0.7 V (or 2.6–3.0 V when raised), or idle
D− was above 0.6 V. After a register reply the raised D+ may fall to 2.5 V.
The meter stops before sending the output request. Local timing diagnostics
distinguish a slow input read, missed sample deadline, overlong transmit sync
and other overlong holds. After a two-pulse sync the receiver uses the
first bit it already sampled at the centre instead of checking that deadline
twice. Three-pulse syncs still require a separate centre sample. Neither a
timing failure nor a register timeout proves that the charger lacks SCP. The
Charger snapshot keeps the reason for an inconclusive SCP or FCP probe
even after the scan restarts into PD. If communication fails again during
recovery, it keeps the original read error and register address instead
of replacing them with a later timeout.

The portable detector lives in the `scp` module of `single-wire-protocols`
in the charging-protocols workspace. Its source is selected in the root
`Cargo.toml`. Nothing is flashed automatically.

### Returning to PD after SCP

While SCP is `ACTIVE`, open **Trigger → PD Profiles** and press **OK** on
`LEGACY MODE`. The meter stops SCP for you and may reboot during the switch.

Some chargers support both protocols but do not resume PD automatically.
If you see `Failed - reconnect charger`, [save a snapshot](meter-guide.md#page-snapshots)
of **Info → PD Session** if you want to report the failure. Then unplug the
meter from the charger and plug it back in.

## FCP

The [FCP screen](meter-guide.md#12-fcp) shows each field. Open **Trigger → FCP** and press OK. Under PD, the first OK switches to a
PD-silent boot and starts FCP detection automatically. The probe uses the same entry
and line checks as SCP, then reads the charger's FCP capability (0x21), each
output voltage it lists (0x30 onwards) and its rated power (0x22). A charger
that rejects those registers or lists voltages out of order shows `NO FCP`
with `NO FCP VOLTAGES`. Back stops the probe. The result also shows on the
Charger page, and the full scan runs this probe after SCP.

Once a charger is found, the page lists its voltages and `OFF`. OK opens the
choice and a second OK requests the previewed voltage. The meter re-enters
FCP, clears the charger's latched fault flags (0x28), writes the voltage
(0x2C), reads it back and applies it (0x2B), then checks the flags every
500 ms and before each change. The lowest voltage is usually 5.2 V, the
draft standard's default. The
output counts as `ACTIVE` once VBUS is within 5% of the voltage; it must get
there within 2 s and stay there. A fault flag, readback mismatch, missed
voltage or failed transaction ends the request and releases the lines; the
reason shows at the bottom. `OFF` or hold OK sets the lowest voltage again
and releases the lines, which pass to Quick Charge only once VBUS is back at
5 V or 4 s have passed.

See [Huawei's FCP capability reads](https://github.com/Huawei-Dev/android_kernel_huawei_kirin970/blob/f99bc558da4d80203fe5a50143f244b27faab1d2/drivers/hwpower/cc_protocol/adapter_protocol/adapter_protocol_fcp/adapter_protocol_fcp.c#L419-L512)
and [register definitions](https://github.com/Huawei-Dev/android_kernel_huawei_kirin970/blob/f99bc558da4d80203fe5a50143f244b27faab1d2/include/chipset_common/hwpower/protocol/adapter_protocol_fcp.h#L100-L151).
The meter checks the voltage list directly rather than inferring FCP from
an unsuccessful SCP read. FCP voltage switching has not
yet been verified on hardware.

## AFC

The [AFC screen](meter-guide.md#13-afc) shows each field. Open **Trigger → AFC** and press
OK. Under PD, the first OK switches to a PD-silent boot and automatically
starts AFC detection after the restart. The probe uses the same BC1.2 entry
as SCP but always keeps D+ at 0.6 V, checks D+ is there, then
sends AFC's 5 V request (`0x08`) over the same electrical interface, but
with AFC-specific framing. Detection requires the complete response-ping
sequence, not just one ping. As in Samsung's driver, response data is skipped
rather than interpreted as an acknowledgement or capability byte. Nothing
answering the initial ping shows `NO AFC` with `FIRST EXCHANGE TIMEOUT`; an
incomplete exchange leaves support unverified. Back stops the probe. The
result also shows on the Charger page. In Full Scan, after FCP, a successful
5 V exchange is followed by separate 9 V and 12 V requests, checked against
measured VBUS using the manual trigger's tolerance and timeout. The scan
resets AFC and checks for default VBUS after each voltage test. A 9 V miss does
not skip the 12 V test if default VBUS returns. If default VBUS cannot be
verified, the scan stops without restarting into PD.

Once a charger is found, the page lists 5 V, 9 V, 12 V and `OFF`. OK opens the
choice and a second OK requests the previewed voltage: `0x08` for 5 V, `0x46`
for 9 V or `0x79` for 12 V. These choices are not detected voltage ratings.
This AFC path reads no status registers and configures no watchdog. If an
acknowledged request does not change VBUS to the target, it repeats up to five
request groups in total, at least 300 ms apart, without restarting the original
2 s deadline.
The output counts as `ACTIVE` once VBUS is within 5% of the voltage and
must stay there; an applied output gets no periodic AFC traffic. A missed voltage or failed exchange ends the request and
sends a best-effort reset and releases the lines; the reason shows at the
bottom. `OFF` or hold OK uses Samsung's 100-UI (16 ms) D− reset pulse and
releases the lines. Shutdown waits for 5 V for at most 4 s; that timeout
releases ownership but does not authorize a Quick Charge entry while VBUS
is still raised or unmeasured.

The 5 V and 9 V request bytes, 160 µs UI, UI-spaced response-ping sampling and
count bounds, trailing sync, the 2 ms response-data skip, 200 µs final gap
and reset pulse are based on the nominal values in the
[public AFC driver](https://github.com/gta7lite/android_kernel_samsung_mt6765/blob/de3c7f5140460fd449a970613f94f7c16c7f579c/drivers/power/supply/afc_charger_intf.c)
and [header](https://github.com/gta7lite/android_kernel_samsung_mt6765/blob/de3c7f5140460fd449a970613f94f7c16c7f579c/drivers/power/supply/afc_charger_intf.h).
These are community-hosted implementation references, not a public normative
AFC specification. The reference's delay macro is platform-tuned; this PHY
uses nominal intervals rather than copying its delay compensation. The 12 V
byte comes from a [submitted scope capture](https://github.com/kralonur/kws-x1-standalone-rs/issues/41#issuecomment-7619351638)
using another tester. Manual AFC detection and 5 V, 9 V and 12 V requests
have worked on hardware.

## Quick Charge

Quick Charge asks the charger for a higher voltage over D+ and D− instead of
PD. The QC 2.0 and QC 3.0 screens drive it; the overview names it while the
charger follows.

**Switching out of PD.** Under a PD contract a USB-C charger ignores Quick
Charge, so the Quick Charge screens show only `PD MODE`, and the PD Profiles
and PPS screens stay in use. OK there (`< > tabs  OK switch to QC, up to 20V`)
switches: the meter restarts the charger with a Hard Reset and boots with PD
silent (Rd held, nothing acknowledged), so the charger falls back to non-PD
5 V and takes Quick Charge. The charger may restart one or two more times
before it settles. The meter comes back on the Quick Charge screen it left
and tests the charger at once. OK on the PD Profiles, PPS or AVS screen
(`LEGACY MODE`) requests a [return to PD](meter-guide.md#6-pd-profiles).
If the switch succeeds, the meter returns to the selected screen.
The meter clears the saved restart once the probe finishes or is cancelled
(or after 10 s if still pending). The current boot remains PD-silent, but a
later plug-in starts normally.

**Divider entry (experimental).** Some [automatic charging ports](https://www.ti.com/lit/ds/symlink/tps25860-q1.pdf)
start with both data lines biased at 2.7 V and pass through a 1.2 V mode
before switching to a BC1.2 short (§10.3.17.3). Only on this passive
signature (`DIVIDER 5V 2.40A`), a Full Scan without PD first pulls D+ low
and leaves D− undriven. It samples immediately and, if D− is still high,
checks again at 20 ms intervals. The first reading with both lines below
0.25 V starts the 0.6 V drive. The 300 ms limit is a deadline, not a hold.
Other QC tests and read-only SCP/FCP probes still pull both lines low
during preparation. This does not guarantee uninterrupted power.

In a Full Scan without PD the meter then drives D+ to 0.6 V and waits up
to 1.5 s for D− to follow, even if there was no divider. This is a scan
timeout, not a protocol requirement. A 1.2 V bias cannot start the clock.
The first 0.5–0.7 V pair starts a fresh QC handshake. Both lines must
still be in that band on the next sample. After the charger releases D−
the meter waits for a fresh 5 V average before testing voltages.

**The test** (`TESTING THE CHARGER`) runs the first time Quick Charge starts
in a boot, without a PD contract on OK, or straight after the switch out of
PD. It holds D+ at 0.6 V until the charger releases D−, then requests Quick
Charge 3.0 continuous mode and three 200 mV steps up from 5 V, then 5 V
again (a charger ignored fixed requests sent straight from continuous mode),
9, 12 and 20 V, and ends at 5 V. The checked requests all raise the output,
so a slowly falling VBUS cannot hide the steps. **It puts up to 20 V on the
output port**, so disconnect anything that cannot take that first. It ends
in `NO CHARGING PORT` if the meter did not see the initial D+/D− short or
`NO QUICK CHARGE` if it saw the short but could not confirm D− stayed low.

**Fixed voltages (2.0).** After the test the QC 2.0 choice opens at 5 V:
Left/Right choose among the voltages the charger took, and OK requests one and
closes the choice; Back closes it without a request. OK reopens it at the
voltage in force. The request stays in force while other screens show, so the
overview can watch it. `OFF` releases D+/D−, and the charger returns to plain
USB at 5 V.

**Steps (3.0).** On the QC 3.0 screen OK starts continuous mode at 5 V;
Left/Right then move the output by 0.2 V (held, they repeat), from 3.6 V up
to 12 V (20 V on a Class B charger), one step per 100 ms scan. OK or Back
stops adjusting; the output stays where the steps put it while other screens
show. OK reopens it there, and `OFF` on the QC 2.0 screen ends the steps.

The set voltage counts requested steps, not confirmed changes. VBUS may
lag while settling or drift by several steps. If `CHECK VBUS` persists,
stop with `OFF` on QC 2.0 and verify the return to 5 V before starting
again. The meter never sends extra pulses to compensate for a mismatch.

**Checking fixed requests.** Quick Charge never acknowledges a request.
The test offers 9, 12 or 20 V only if VBUS starts below the target's ±5%
band, moves at least halfway toward the target and reaches that band. If
the reading is still outside the band, the test holds the request until
the first reading at or after 920 ms. That allows 60 ms for the request
filter, 550 ms for the supply transition (a budget borrowed from PD, not a
QC guarantee) and 310 ms for the meter to finish the current average and
take a new one. A late 9 V reading cannot establish support for 12 V.

For a manual request from outside the band, `ACTIVE` indicates movement
halfway toward the target, not a settled output. Without that move after
920 ms, the row shows `IGNORED`. Confirming the same voltage again starts a
fresh check. If VBUS was already within ±5%, or the initial reading was
missing, a matching measurement shows `IN RANGE`, not proof of negotiation.
Without sufficient evidence the row shows `SENT`.

## Full charger offer and 5 A without a cable

**The full scan.** Hold OK on the Charger screen (`HOLD OK: FULL RESCAN`). A
charger ignores Quick Charge under a PD contract, so the meter:

1. Restarts the charger with a Hard Reset into a boot with PD silent, and
   runs the Quick Charge test on the QC 2.0 screen. It comes first, so it is the test
   that may show `CHARGER NOT READY` (above), with `OK skip` for step 3 at once. If D−
   still stays high in the end, the scan skips step 2 too: SCP, FCP and AFC start with
   the same handshake, so they get the same result. Back cancels.
2. Keeps the QC result, reads the SCP type and rating registers and the FCP
   voltage list and rated power, then detects AFC at 5 V and tests 9 V and
   12 V. It releases the data lines and verifies default VBUS after each
   AFC voltage request. A source restart repeats the stage it interrupts, the second
   one in a row moves on to the next.
3. Saves the results, restarts the charger into PD, asks for the EPR offer by
   itself, and opens the Charger screen with the offer, the EPR offer, the
   QC, SCP, FCP and AFC sections and the charger's answers. With the plug in the charger
   that boot is the 5 A cable test below.

If step 1 or 3 shows **`PD RESET FAILED`**, keep the load disconnected and
[reconnect the meter to the same port](meter-guide.md#15-charger) to resume.
In step 3, the completed legacy results remain below the reset warning.
While a scan restart is pending, OK cannot replace it with another scan
or a legacy trigger. Scrolling and snapshots still work.
A steady 5 V alone cannot distinguish a reset from an existing 5 V PD
contract, so the meter does not start Quick Charge on that alone. A charger
that keeps 5 V up but talks again while the meter stays silent has ended the
contract, and the scan goes on without a replug. The 5 A cable test in step 3
always needs the power cycle.

Without PD, release OK at `RELEASE OK TO START`. Only then does the meter
begin QC, SCP, FCP and AFC testing. It finishes on Charger info without a
PD restart. If power is interrupted, the meter reopens
Charger rather than repeating a voltage-changing scan. After a power-on
reset during QC divider preparation or handshake it can identify SCP and
FCP once at 5 V on a quiet port. It starts from new measurements, skips
FCP if SCP could not be verified, and stops without running QC or AFC
voltage tests. Any key cancels identification. A new full scan always
requires a fresh long OK.

The interruption notice shows the last saved checkpoint, not a live reading
or proof that the charger removed power. QC records a checkpoint before
driving the lines, another on a divider port after two consecutive
0.5–0.7 V pairs, and a final one before testing voltages. It does not prove the
operation finished or identify a particular voltage. Save a snapshot before
retrying.

**Disconnect the load before a Full Scan.** Quick Charge can put up to 20 V
on the output and AFC can put up to 12 V. The SCP and FCP stages only read
reported capabilities.
See the [Charger section](meter-guide.md#15-charger) for how to read the results.
Once the scan finishes, hold **OK + Right** on the Charger page to save its
results as a [snapshot](meter-guide.md#page-snapshots). The
[Web Viewer](web-viewer.md) can show the full saved list. A snapshot is not a
trace of the scan: PD traffic logs record only in passthrough, and the logs
do not capture Quick Charge, SCP, FCP or AFC messages.

USB PD chargers only offer more than 3 A (for example 20 V 5 A, or PPS 5 A)
when they know the cable can carry it. A 5 A cable proves that with an
electronic marker ("e-marker"): a small chip in the plug that answers the
charger's SOP' `Discover Identity` question with a Passive Cable VDO saying
"5 A". Without that answer the charger caps every object at 3 A.

When the meter's own plug sits directly in the charger, there is no cable:
the meter's plug *is* the cable. For a capability test the meter can answer
that question itself, as the source firmware did. It does so only in the
**5 A cable test**. Otherwise it stays silent, and the charger offers what it
would through any 3 A cable.

**Running the test.** It is the last part of the full scan: on the charger
page, hold OK (`HOLD OK: FULL RESCAN`). The charger asks the cable question only
right after plug-in, so the meter restarts the charger to be asked again:

1. After QC, SCP, FCP and AFC identification, it saves a one-boot "cable test"
   mode with the settings.
2. It sends a Hard Reset. The charger removes VBUS and VCONN, which powers the
   meter off, then turns them back on and starts over as at plug-in.
3. That boot reads and clears the mode. It opens the charger page, answers the
   cable question as a 5 A cable, and asks for the EPR list by itself.

During the test the meter stays on the charger page at the boot's 5 V: it
only scrolls, asks for the EPR list again (hold OK) or ends the test. Other
pages and profile selection are locked out, in the buttons and again in the PD
session.

During the test the `CAPABILITIES` heading also names how that boot started:
`POWER` alone is the expected power cycle. The test runs only on a boot that
follows a power-up, after its one-boot mode was cleared and read back. A boot
after any reset without power loss (for example one during that clear), or a
failed clear, runs normally on the charger page with `5A TEST DID NOT START`;
the mode is then cleared once the meter is up, and holding OK tries again. So
no reset can repeat the test.

**Back** on the charger page during the test restarts the same way into normal
mode. A meter powered another way through the VBUS drop sees VBUS go and come
back, then resets itself.

Releasing Rd instead, so the charger would see an unplug, does not work: the
charger kept VBUS on, and the meter's next boot got no Source_Capabilities
(`ERR:0028`).

Answering is a deliberate stretch of USB PD: only a real, certified cable's
e-marker is meant to answer SOP'. It also tells the charger that the whole path
can carry 5 A, so a load on the meter's output must then be connected with a
5 A cable.

In the test:

1. **Spot the setup at startup.** A charger drives Rp on both CC pins of its
   receptacle, so the meter sees Rp on both. The charger also powers VCONN on
   the plug's second CC pin, the pin a cable's e-marker would use. The CC check
   compares each pin against a 2.1 V threshold, which is above any valid
   Rd-line level (max 2.04 V). One pin above it is the VCONN pin, so the charger
   talks on the other pin.
2. **Start immediately.** The charger asks the cable question only in the first
   moments after attach and gives up after about 20 unanswered tries. So the
   meter picks the talking pin from the voltages instead of listening for
   traffic first, and starts its PD session at once with SOP' reception on.
3. **Answer as a 5 A passive cable.** A SOP' `Discover Identity` from the
   charger is acknowledged and answered with an ACK carrying the Cable Plug
   flag, an ID Header (passive cable, Type-C plug), and a Passive Cable VDO for
   5 A, 20 V, USB 2.0 (`firmware/src/pd_spr_phy.rs`, `EMARKER`). Other SOP'
   messages get their GoodCRC and no reply, like a cable without modes.
4. **The charger raises its offer.** From then on Source_Capabilities show the
   5 A objects, as with a real 5 A cable.

**EPR objects.** The 28 V and higher objects are sent only on request. Once a
charger whose first object sets EPR Mode Capable gives a contract, the meter
sends `EPR_Get_Source_Cap` by itself, then collects the chunked
`EPR_Source_Capabilities` answer. The page then lists every object the charger
has. The query alone does not enter EPR mode.
Confirming a supported 28 V or EPR AVS profile starts entry and reports entry
failure in the UI. Selecting an SPR profile exits through an SPR-object
EPR_Request; stopping first establishes a 5 V SPR contract and exits EPR mode,
and completes even if Back is released during the exit. A real EPR cable is
required; the fake marker is unchanged. With the meter's plug straight in the
charger there is no cable, so the profile and AVS pages leave EPR out; the
charger page still lists it. If the charger keeps the line busy, the
query is retried a bounded number of times, and the page then says to hold OK
again.

**Sending while the plug sits in the charger.** In this setup the talking pin can
show the plain default Rp level instead of the PD 3 "you may send" level. Like any
"wait" level that stays on a quiet line for 100 ms, it is overridden, so the meter can
still start its own requests.

The meter itself is rated 4-30 V, 0-12 A, so 5 A through its plug is within
its rating. This is only done with the meter's plug in the charger and during
the test; with a real cable in between, the cable answers for itself. Without
the test, the cable page reads `NOT ACTING AS 5A CABLE`, and the charger page
marks objects that are only offered at 5 A with `*`.
