//! The PD task: selects sink or passthrough mode at boot, then runs the sink
//! session or the receive-only sniffer and keeps publishing the observation.

use core::sync::atomic::Ordering;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use firmware_core::settings::NextBoot;
use hc32f460_hal::gpio::InputPin;

use crate::bus::{BUS_LATCH, I2C3, bus_failed, note_bus_failure};
use crate::{
    PD_IRQ_COUNT, pd, pd_cc, pd_service, pd_sniff, pd_trial, publish_observation, store_observation,
};

/// Set by the task once the slider is read and, in passthrough, the PD chip's
/// power-on Rd released: startup waits for it before any flash write masks
/// interrupts, so no PHY transfer is in flight during one.
pub static SAMPLED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// What startup learns from the saved settings, sent once it has finished
/// with flash. The task waits for it before the session or the sniffer.
pub struct Startup {
    pub boot: NextBoot,
    pub cable_test_skipped: bool,
}
pub static STARTED: Signal<CriticalSectionRawMutex, Startup> = Signal::new();

/// Slider-selected boot: one persistent fixed-target SPR session, or passive.
///
/// PC13 (slider sense, latched once at boot as the original firmware does) is read
/// before any PHY access. Low (sink mode): the session starts at boot, inside
/// the source's Source_Capabilities window (nCapsCount, USB PD §7.32.4); a
/// later start must not use the optional SinkWaitCapTimer Hard Reset (§7.31.3.2).
/// High (passthrough): read-only snapshot plus one verified SWITCHES0 = 0x00
/// write (FUSB302 Rd off, as the original firmware does), then the receive-only sniffer
/// (`docs/SAFETY.md`): never GoodCRC, TX or reset signaling.
/// The task starts right after the upper region check, before startup's flash
/// work: the controller powers up with Rd on both CCs (SWITCHES0 = 0x03), and
/// with a device's own Rd on the same CC the pair can read as Ra (USB Type-C
/// Table 4-36), and a strict charger may remove VBUS before the release. After
/// a power-up, startup already wrote SWITCHES0 (`early`, `main::release_early`):
/// the snapshot must then match the released baseline, with no second write.
/// A silent `boot` (`NextBoot::silent`) stops the sink after the CC check, on
/// its verified baseline: Rd on, automatic GoodCRC off, nothing sent, until
/// the input task asks to restart the charger (`docs/SAFETY.md`). PHY
/// interrupts remain globally masked. Errors halt without reset, retry or
/// cleanup.
#[embassy_executor::task]
pub async fn run(mut input: hc32f460_hal::exti::ExtiInput, pc13: InputPin, early: pd::Early) {
    let mut observation = pd::Observation::new();
    observation.reset_flags = crate::reset_flags();
    // Three equal samples or passthrough: an unsettled level never starts a
    // sink, so the first high sample already selects passthrough, including
    // the one startup took for the early release.
    let mut sink_mode = early == pd::Early::NotTried;
    for _ in 0..3 {
        sink_mode &= pc13.is_low();
        if !sink_mode {
            break;
        }
        Timer::after_millis(1).await;
    }
    observation.pc13_high = Some(!sink_mode);
    observation.irq_high = input.is_high();
    observation.irq_count = PD_IRQ_COUNT.load(Ordering::Relaxed);
    let released = if sink_mode {
        None
    } else {
        passthrough(&mut observation, early).await
    };
    SAMPLED.signal(());
    let Startup {
        boot,
        cable_test_skipped,
    } = STARTED.wait().await;
    observation.cable_test = boot == NextBoot::CableTest;
    observation.scan_pd = boot == NextBoot::ScanPd;
    observation.cable_test_skipped = cable_test_skipped;
    observation.quick_charge = !cfg!(feature = "pd-only") && sink_mode && boot.silent();
    if sink_mode && !observation.quick_charge {
        let mut spr = pd::SprObservation::pending();
        spr.target_mv = 5_000;
        observation.spr = Some(spr);
    }
    store_observation(&observation);
    if sink_mode {
        // `pd-boot-diagnostic`: step 1 = boot, before the CC check.
        let steps = cfg!(feature = "pd-boot-diagnostic");
        if steps {
            observation.boot_step = 1;
            store_observation(&observation);
        }
        if let Some(report) = sink_session(&mut observation).await {
            if steps {
                observation.boot_step = 2;
                store_observation(&observation);
            }
            if observation.quick_charge || cfg!(feature = "pd-hold-diagnostic") {
                // CC check restored the power-on baseline: Rd on, AUTO_CRC off.
                observation.spr = None;
                observation.phase = pd::Phase::Hold;
                if observation.quick_charge {
                    silent_hold(&mut input, &mut observation, report).await;
                }
            } else {
                pd_trial::run(&mut observation, report).await;
            }
        }
    } else if let Some(released) = released {
        sniff(&mut observation, released).await;
    }
    loop {
        observation.irq_high = input.is_high();
        observation.irq_count = PD_IRQ_COUNT.load(Ordering::Relaxed);
        store_observation(&observation);
        // Already-low input is still published without depending on an edge.
        // Timer updates level even if the PHY holds INT_N low indefinitely.
        let _ = embassy_time::with_timeout(
            embassy_time::Duration::from_millis(1000),
            input.wait_for_edge(),
        )
        .await;
    }
}

/// Silent wait budget: nCapsCount (50) × tTypeCSendSourceCap maximum
/// (200 ms, USB PD Tables 7.10 and 7.12). This covers a full interval of
/// tNoResponse (at most 5.5 s), not a guarantee that offers stop: a source
/// may continue at tTypeCSendSourceCapIdle (§7.32.4).
const SILENT_SETTLED: Duration = Duration::from_secs(10);

/// Bound the wait for a legacy supply to return to 5 V before any PHY
/// writes. Same application budget as the single-wire shutdown.
const DEFAULT_WAIT: Duration = Duration::from_millis(crate::single_wire_drive::STOP_TIMEOUT_MS);

/// Leave a silent boot only after the input task has saved the request
/// and the line task has acknowledged that D+ and D− are released.
async fn silent_hold(
    input: &mut hc32f460_hal::exti::ExtiInput,
    observation: &mut pd::Observation,
    report: pd_cc::Report,
) {
    loop {
        observation.irq_high = input.is_high();
        observation.irq_count = PD_IRQ_COUNT.load(Ordering::Relaxed);
        observation.silent_settled = Instant::now().as_millis() >= SILENT_SETTLED.as_millis();
        store_observation(observation);
        if embassy_time::with_timeout(crate::METER_READ_PERIOD, crate::PD_COMMANDS.wait_restart())
            .await
            .is_ok()
        {
            break;
        }
    }
    observation.phase = pd::Phase::Negotiating;
    publish_observation(observation);
    let deadline = Instant::now() + DEFAULT_WAIT;
    // An in-range reading left over from SCP isn't a post-release sample.
    Timer::after_millis(crate::ina226::DEFAULT_SETTLE_MS).await;
    while pd_trial::restart_unheard(observation, report).await {
        // Only the pre-write input voltage guard can ask us to wait.
        if Instant::now() + crate::METER_READ_PERIOD >= deadline {
            break;
        }
        observation.phase = pd::Phase::Negotiating;
        Timer::after(crate::METER_READ_PERIOD).await;
    }
    store_observation(observation);
}

/// Passthrough: release the FUSB302 Rd once; no GoodCRC or TX. Returns the
/// verified released snapshot, the only state the sniffer may start from.
async fn passthrough(observation: &mut pd::Observation, early: pd::Early) -> Option<pd::Snapshot> {
    let mut guard = I2C3.lock().await;
    if bus_failed() {
        // Startup's early write may have failed on the bus, which latched it.
        observation.restore_unverified |= early == pd::Early::Unverified;
        observation.phase = pd::Phase::Skipped;
        return None;
    }
    let Some(bus) = guard.as_mut() else {
        observation.phase = pd::Phase::Skipped;
        return None;
    };
    let mut released = None;
    match pd::snapshot(bus).await {
        Ok(snapshot) => {
            observation.snapshot = Some(snapshot);
            let result = match early {
                pd::Early::Released(_) | pd::Early::Unverified => {
                    early_check(snapshot).map_err(|error| fusb302_pd::startup::Failure {
                        error,
                        unverified: true,
                    })
                }
                // A VBUS dip can reset the MCU while the controller keeps an
                // earlier boot's sniffer listening (Rd already off). Its only
                // differences from the released baseline are SWITCHES0 (one
                // CC's measure bit) and POWER (Measure): the sniffer resumes
                // on that CC from the checked released values, writing
                // nothing here.
                pd::Early::NotTried | pd::Early::Passthrough
                    if snapshot.values[7] == 0x07 && matches!(snapshot.values[1], 0x04 | 0x08) =>
                {
                    observation.selected_cc = Some(snapshot.values[1] >> 2);
                    let mut idle = snapshot;
                    idle.values[1] = pd_cc::PASSIVE_EXPECTED[1];
                    idle.values[7] = pd_cc::PASSIVE_EXPECTED[7];
                    early_check(idle).map_err(|error| fusb302_pd::startup::Failure {
                        error,
                        unverified: false,
                    })
                }
                pd::Early::NotTried | pd::Early::Passthrough => {
                    pd_cc::passive().release(bus, snapshot).await
                }
            };
            match result {
                Ok(after) => {
                    let ms = match early {
                        pd::Early::Released(ms) => u64::from(ms),
                        _ => Instant::now().as_millis(),
                    };
                    observation.released_ms = Some(ms.min(u64::from(u16::MAX)) as u16);
                    observation.snapshot = Some(after);
                    observation.phase = pd::Phase::Passive;
                    released = Some(after);
                }
                Err(failure) => {
                    observation.restore_unverified |= failure.unverified;
                    cc_failure(observation, bus, failure.error);
                }
            }
        }
        Err(failure) => {
            observation.failed_register = failure.register;
            observation.phase = pd::Phase::Failed;
            note_bus_failure(bus, failure.source);
        }
    }
    released
}

/// Startup's early release, checked as `Passive::release` checks its own
/// write: every configuration register at the released baseline.
fn early_check(
    after: pd::Snapshot,
) -> Result<pd::Snapshot, pd_cc::Error<hc32f460_hal::i2c::Error>> {
    for (&register, (&value, &expected)) in fusb302_pd::snapshot::REGISTERS
        .iter()
        .zip(after.values.iter().zip(&pd_cc::PASSIVE_EXPECTED))
    {
        if value != expected {
            return Err(pd_cc::Error::Verify { register, value });
        }
    }
    Ok(after)
}

/// Longest gap between two full sniffer polls. In between, a 1 ms STATUS1
/// sample starts one as soon as a message arrives, so this only bounds how
/// late the latched interrupt flags (Hard Reset, collision) and the Rp level
/// are read. Each full poll is five I2C reads, and each read wakes the PD
/// executor several times: polling them every 1 ms measured a 63% PD
/// executor load with the screen starved, against 6% in the I2C handlers.
const SNIFF_FULL_POLL: embassy_time::Duration = embassy_time::Duration::from_millis(10);

/// How long the sniffer listens on one CC, while both read alike and no
/// message has arrived yet, before trying the other. A PPS sink repeats its
/// request at least every 10 s (USB PD tPPSRequest).
const SNIFF_HUNT: embassy_time::Duration = embassy_time::Duration::from_secs(12);

/// Receive-only passthrough sniffer: verified start (orientation, flush,
/// listen), then per I2C3 lock every nominal 1 ms a STATUS1 sample or a full
/// poll (see [`SNIFF_FULL_POLL`]) and a read-only configuration check every
/// second. Any error stops it for good, without
/// cleanup writes; bus errors and configuration mismatches also latch the bus.
async fn sniff(observation: &mut pd::Observation, released: pd::Snapshot) {
    let mut view = pd::SniffObservation::new();
    observation.sniff = Some(view);
    publish_observation(observation);
    // The active CC from the meter's own ADC, so the chip's CC pins are not
    // switched for measurement while the source and sink negotiate.
    let known = match observation.selected_cc {
        Some(cc) => Some(cc),
        None => adc_orientation().await,
    };
    // Both CCs read alike: start on CC1 and alternate until a message shows
    // which line carries the traffic (`SNIFF_HUNT`).
    let mut hunting = known == Some(0);
    let known = known.map(|cc| cc.max(1));
    let started = {
        let mut guard = I2C3.lock().await;
        if bus_failed() {
            view.stop = Some(pd::SniffStop::Halted);
            None
        } else if let Some(bus) = guard.as_mut() {
            let mut delay = embassy_time::Delay;
            // Sole bus ownership through both nominal 10 ms CC settles.
            match pd_sniff::once()
                .start(bus, &mut delay, released, known)
                .await
            {
                Ok(mut sniffer) => {
                    view.cc_status = Some(sniffer.cc_status());
                    view.cc = Some(sniffer.selected());
                    view.flags = sniffer.flags();
                    Some(sniffer)
                }
                Err(failure) => {
                    view.cc_status = failure.cc_status;
                    view.flags = failure.flags;
                    observation.restore_unverified |= failure.unverified;
                    sniff_stop(&mut view, bus, failure.error);
                    None
                }
            }
        } else {
            view.stop = Some(pd::SniffStop::Halted);
            None
        }
    };
    observation.sniff = Some(view);
    publish_observation(observation);
    let Some(mut sniffer) = started else {
        return;
    };
    let mut next_check = Instant::now() + embassy_time::Duration::from_secs(1);
    let mut next_poll = Instant::now();
    let mut next_switch = Instant::now() + SNIFF_HUNT;
    while view.stop.is_none() {
        Timer::after_millis(1).await;
        let mut changed = false;
        {
            let mut guard = I2C3.lock().await;
            let Some(bus) = guard.as_mut().filter(|_| !bus_failed()) else {
                view.stop = Some(pd::SniffStop::Halted);
                break;
            };
            let now = Instant::now();
            hunting &= view.log.messages == 0;
            let result = if now >= next_check {
                next_check += embassy_time::Duration::from_secs(1);
                sniffer.check(bus).await.map(|()| None)
            } else if hunting && now >= next_switch && sniffer.pending(bus).await == Ok(false) {
                // Only between messages: nothing waits in the receiver.
                next_switch = now + SNIFF_HUNT;
                let switched = sniffer.switch_cc(bus).await.map(|()| None);
                view.cc = Some(sniffer.selected());
                view.rp = None;
                changed = true;
                switched
            } else {
                let due = if now >= next_poll {
                    Ok(true)
                } else {
                    sniffer.pending(bus).await
                };
                match due {
                    Ok(true) => {
                        next_poll = now + SNIFF_FULL_POLL;
                        sniffer.poll(bus).await.map(Some)
                    }
                    Ok(false) => Ok(None),
                    Err(error) => Err(error),
                }
            };
            view.flags = sniffer.flags();
            match result {
                Ok(Some((outcome, status0))) => {
                    // BC_LVL is only meaningful between BMC transmissions.
                    let rp = firmware_core::pd_sniff::rp(status0);
                    if firmware_core::pd_sniff::quiet(status0) && rp != view.rp {
                        view.rp = rp;
                        changed = true;
                    }
                    if let pd_service::Outcome::Packet(packet) = outcome {
                        #[cfg(feature = "charging-logs")]
                        crate::logger::pd_packet(packet.bytes());
                        view.record(&packet.frame());
                        changed = true;
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    sniff_stop(&mut view, bus, error);
                    changed = true;
                }
            }
        }
        if changed {
            observation.sniff = Some(view);
            publish_observation(observation);
        }
    }
    #[cfg(feature = "charging-logs")]
    crate::logger::pd_stopped();
    observation.sniff = Some(view);
    publish_observation(observation);
}

/// The active CC from the line task's ADC readings, waiting up to 0.5 s for
/// one. `None` if none arrives or they are ambiguous; the sniffer then
/// measures with the chip.
async fn adc_orientation() -> Option<u8> {
    let deadline = Instant::now() + embassy_time::Duration::from_millis(500);
    loop {
        if let Some(Some(lines)) = crate::LINE_VOLTAGES.try_get() {
            return fusb302_pd::pd_sniff::orientation_mv([lines.cc1_mv, lines.cc2_mv]);
        }
        if Instant::now() >= deadline {
            return None;
        }
        Timer::after_millis(5).await;
    }
}

/// Record why the sniffer stopped. Bus errors and configuration mismatches latch
/// the bus; wire events (Hard Reset, overflow, bad frame) stop only the sniffer.
fn sniff_stop(
    view: &mut pd::SniffObservation,
    bus: &mut hc32f460_hal::i2c::I2c3,
    error: pd_sniff::Error<hc32f460_hal::i2c::Error>,
) {
    use pd::SniffStop as Stop;
    view.stop = Some(match error {
        pd_sniff::Error::Stopped => Stop::Halted,
        pd_sniff::Error::Orientation(_) => Stop::Orientation,
        pd_sniff::Error::Boundary { status } => Stop::Boundary(status),
        pd_sniff::Error::Config(pd_cc::Error::Baseline { register, value }) => {
            Stop::Guard { register, value }
        }
        pd_sniff::Error::Config(pd_cc::Error::Verify { register, value }) => {
            BUS_LATCH.fail();
            Stop::Verify { register, value }
        }
        pd_sniff::Error::Drift { register, value } => {
            BUS_LATCH.fail();
            Stop::Drift { register, value }
        }
        pd_sniff::Error::Config(pd_cc::Error::Bus { register, source })
        | pd_sniff::Error::Rx(pd_service::Error::Bus { register, source }) => {
            note_bus_failure(bus, source);
            Stop::Bus(register)
        }
        pd_sniff::Error::Rx(pd_service::Error::HardReset) => Stop::HardReset,
        pd_sniff::Error::Rx(pd_service::Error::RxFull) => Stop::Overflow,
        pd_sniff::Error::Rx(pd_service::Error::Fifo(_) | pd_service::Error::Frame(_)) => {
            Stop::Frame
        }
        pd_sniff::Error::Rx(
            pd_service::Error::UnexpectedTransmission | pd_service::Error::TransmissionFault,
        ) => Stop::UnexpectedTx,
        pd_sniff::Error::Rx(pd_service::Error::PhyFault) => Stop::PhyFault,
        pd_sniff::Error::Rx(pd_service::Error::Halted) => Stop::Halted,
    });
}

/// Record a configuration failure; only a bus error latches the bus here.
fn cc_failure(
    observation: &mut pd::Observation,
    bus: &mut hc32f460_hal::i2c::I2c3,
    error: pd_cc::Error<hc32f460_hal::i2c::Error>,
) {
    match error {
        pd_cc::Error::Baseline { register, value } => {
            observation.failed_register = register;
            observation.failed_value = Some(value);
            observation.phase = pd::Phase::Guarded;
        }
        pd_cc::Error::Bus { register, source } => {
            observation.failed_register = register;
            observation.phase = pd::Phase::Failed;
            note_bus_failure(bus, source);
        }
        pd_cc::Error::Verify { register, value } => {
            observation.failed_register = register;
            observation.failed_value = Some(value);
            observation.phase = pd::Phase::Verify;
            BUS_LATCH.fail();
        }
    }
}

/// Sink mode: the one-shot CC diagnostic on the power-on configuration.
async fn sink_session(observation: &mut pd::Observation) -> Option<pd_cc::Report> {
    let mut guard = I2C3.lock().await;
    if bus_failed() {
        observation.phase = pd::Phase::Skipped;
        return None;
    }
    let Some(bus) = guard.as_mut() else {
        observation.phase = pd::Phase::Skipped;
        return None;
    };
    let snapshot = match pd::snapshot(bus).await {
        Ok(snapshot) => snapshot,
        Err(failure) => {
            observation.failed_register = failure.register;
            observation.phase = pd::Phase::Failed;
            note_bus_failure(bus, failure.source);
            return None;
        }
    };
    observation.snapshot = Some(snapshot);
    observation.phase = pd::Phase::Measuring;
    store_observation(observation);
    let mut delay = embassy_time::Delay;
    // Deliberately retain sole bus ownership through the two nominal 10 ms
    // settles: one coherent, non-repeating session.
    // A successful report requires full restored baseline verification; no
    // failed/cancelled session claims restore.
    match pd_cc::diagnostic().run(bus, &mut delay, snapshot).await {
        Ok(report) => {
            observation.cc_status = Some(report.status);
            observation.listen = report.listen;
            observation.post_snapshot = Some(report.after);
            Some(report)
        }
        Err(failure) => {
            observation.restore_unverified |= failure.unverified;
            cc_failure(observation, bus, failure.error);
            None
        }
    }
}
