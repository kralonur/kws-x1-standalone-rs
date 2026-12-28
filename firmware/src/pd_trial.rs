//! The charger-facing PD session: the FUSB302 as radio, the `pd-sink` engine and
//! [`Selection`] as its policy, side by side on the interrupt executor.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
use core::sync::atomic::AtomicU32;
use core::{
    cell::{Cell, RefCell},
    convert::Infallible,
    future::pending,
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};

use embassy_futures::select::{Either3, select3};
use embassy_time::{Duration, Instant, Timer};
use embedded_hal_async::i2c::{ErrorType, I2c, Operation};
use firmware_core::pd_spr::{self, EprOffer, Selection};
use firmware_core::settings::NextBoot;
use fusb302_pd::{
    config,
    observation::{Recorder, ResetTimeout, SprObservation},
    port::{self, GatedBus, HardReset, Port, Setup, Shared, Status, Stop},
};

use crate::bus::{BUS_LATCH, bus_failed, note_bus_failure};
use crate::ina226;
use crate::pd_spr_phy::{BOARD, EMARKER};
use crate::{pd, pd_cc};

/// How often the session looks at the buttons and at VBUS.
const CONTROL_PERIOD: Duration = Duration::from_millis(10);
/// How often the screens get news.
const PUBLISH_PERIOD: Duration = Duration::from_millis(100);
/// Back held this long ends the session.
const STOP_HOLD: Duration = Duration::from_secs(1);
/// After Hard Reset Signaling, VBUS falls below vSafe0V within tPSHardReset and
/// tSafe0V (35 + 650 ms), or tPSSourceOff from EPR (1400 ms), and returns within
/// tSrcRecover and tSrcTurnOn (1000 + 275 ms) (USB PD Tables 4.7, 4.9 and 7.10). Allow
/// a margin for the sensor. The 5 V window widens the vSafe5V minimum of 4.75 V.
/// A source that never drops VBUS gets time for its first two offers instead: another
/// tFirstSourceCap and tTypeCSendSourceCap (250 + 200 ms, Table 7.10).
const VBUS_OFF: Duration = Duration::from_millis(2_000);
const VBUS_ON: Duration = Duration::from_millis(1_500);
const VBUS_SAFE0_MV: u32 = 800;
const VBUS_SAFE5_MV: core::ops::RangeInclusive<u32> = 4_500..=5_500;

/// I2C3, for one transfer at a time.
#[derive(Clone, Copy)]
struct SharedBus;

/// `pd-boot-diagnostic` (`docs/SAFETY.md`): the longest I2C3 lock wait,
/// I2C transfer and overshoot of a delay in this session, ms.
/// `cable-log` uses the same record layout, with zeroes for unmeasured maxima.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
pub static LOCK_WAIT_MAX: AtomicU32 = AtomicU32::new(0);
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
pub static TRANSFER_MAX: AtomicU32 = AtomicU32::new(0);
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
pub static DELAY_OVER_MAX: AtomicU32 = AtomicU32::new(0);

#[cfg(feature = "pd-boot-diagnostic")]
fn note_max(max: &AtomicU32, since: Instant) -> Instant {
    let now = Instant::now();
    max.fetch_max(
        now.duration_since(since).as_millis() as u32,
        AtomicOrdering::Relaxed,
    );
    now
}

impl ErrorType for SharedBus {
    type Error = hc32f460_hal::i2c::Error;
}
impl I2c for SharedBus {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        transfer(address, operations, None).await.map(|_| ())
    }
}

/// Run `future` to completion here, never returning to the executor. The HAL
/// waits re-read the I2C status on every poll and the generic timer queue
/// accepts any waker, so only interrupt handlers run until it completes.
fn spin<F: core::future::Future>(future: F) -> F::Output {
    let mut future = core::pin::pin!(future);
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    loop {
        if let core::task::Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
    }
}

/// SinkTxOK gate (section 7.2, `docs/SAFETY.md`): one I2C3 lease and no
/// executor turn from the STATUS0 sample to the TXON byte. At 400 kHz the status
/// read and a FIFO write of at most 39 bytes take under 1.3 ms nominal; tSinkDelay is
/// 5 ms. Each HAL operation keeps its own 50 ms timeout as the hard ceiling.
impl GatedBus for SharedBus {
    async fn gated_write(
        &mut self,
        address: u8,
        status_register: u8,
        allow: impl FnOnce(Status) -> bool,
        bytes: &[u8],
    ) -> Result<bool, Self::Error> {
        let mut gate = Some(allow);
        transfer(
            address,
            &mut [Operation::Write(bytes)],
            Some((status_register, &mut |status| {
                gate.take().is_some_and(|allow| allow(status))
            })),
        )
        .await
    }
}

/// Share one lease and error path for ordinary transfers and gated writes.
/// Awaiting each HAL byte took 14 ms for a 31-byte FIFO read on hardware,
/// missing SenderResponseTimer. Spin under the lease (50 ms HAL timeout).
async fn transfer(
    address: u8,
    operations: &mut [Operation<'_>],
    gate: Option<(u8, &mut dyn FnMut(Status) -> bool)>,
) -> Result<bool, hc32f460_hal::i2c::Error> {
    #[cfg(feature = "pd-boot-diagnostic")]
    let asked = Instant::now();
    let mut guard = crate::bus::I2C3.lock().await;
    #[cfg(feature = "pd-boot-diagnostic")]
    let locked = note_max(&LOCK_WAIT_MAX, asked);
    if bus_failed() {
        return Err(hc32f460_hal::i2c::Error::NotReady);
    }
    let bus = guard.as_mut().ok_or(hc32f460_hal::i2c::Error::NotReady)?;
    let result = (|| {
        if let Some((register, allow)) = gate {
            // Same contiguous STATUS0/1 read as Fusb302::status (DS Tables 37–38).
            let mut samples = [0; 2];
            spin(bus.transaction(
                address,
                &mut [Operation::Write(&[register]), Operation::Read(&mut samples)],
            ))?;
            let [status0, status1] = samples;
            if !allow(Status { status0, status1 }) {
                return Ok(false);
            }
        }
        spin(bus.transaction(address, operations))?;
        Ok(true)
    })();
    #[cfg(feature = "pd-boot-diagnostic")]
    note_max(&TRANSFER_MAX, locked);
    if let Err(error) = result {
        note_bus_failure(bus, error);
    }
    result
}

/// Latest input state from `button_task`; nothing pressed on the meter page
/// until its first poll.
fn input() -> firmware_core::buttons::Input {
    crate::BUTTON_STATE.get().unwrap_or_default()
}

/// The cable list section at the top of the screen, while it is shown.
fn detail_page() -> Option<u32> {
    use firmware_core::buttons::{Detail, View};
    let shown = matches!(
        input().page.view(),
        View::Detail {
            page: Detail::Cable,
            ..
        }
    );
    let (page, view) = crate::DETAIL_VIEW.get()?;
    (shown && page == Detail::Cable).then_some(u32::from(view.section))
}

/// `PdCommand::Restart` was received: the session stops at its next idle
/// point and restarts the charger and the meter with a Hard Reset.
static RESTART: AtomicBool = AtomicBool::new(false);

fn restart_requested() -> bool {
    RESTART.load(AtomicOrdering::Relaxed)
}

/// Applies the input task's requests. With `plug_in_charger` (both CCs
/// carried Rp at startup) CC2 is the charger's own CC pin, not a cable's VCONN
/// pin, so no cable query starts: it would drive VCONN into the charger.
/// `list_all` (the cable test, the full scan) asks for the EPR offer unasked.
fn control(
    observation: &mut fusb302_pd::observation::Observation,
    selection: &Selection,
    plug_in_charger: bool,
    cable_test: bool,
    list_all: bool,
) {
    use firmware_core::buttons::PdCommand;
    // The session asks the cable and the partner only under PD 3.x
    // (`pd_spr::Selection::request_cable`, `request_port_scan`): a PD 2.0
    // contract is not dropped to 5 V for a query that cannot follow.
    let pd3 = observation.spr.and_then(|spr| spr.peer_revision) == Some(3);
    while let Some(command) = crate::PD_COMMANDS.try_receive() {
        match command {
            PdCommand::Restart => RESTART.store(true, AtomicOrdering::Relaxed),
            PdCommand::QueryCable if plug_in_charger => {}
            PdCommand::QueryCable | PdCommand::QueryPort if !pd3 => {}
            // The cable test only lists the offer: it keeps the boot's 5 V.
            _ if cable_test && command != PdCommand::QueryEpr => {}
            _ => selection.apply(command),
        }
    }
    // The cable test and full scan list everything at once, and an EPR capable
    // charger's selectable EPR profiles need its offer: ask as soon as the
    // contract allows; a later long OK asks again.
    if (list_all || !cable_test && selection.epr_capable())
        && selection.epr_offer() == EprOffer::NotAsked
    {
        selection.request_epr_offer();
    }
    selection.resume_5v_query();
    if !plug_in_charger {
        let store = Some(&crate::CABLE_SVID_STORE as _);
        pd::control_cable_selection(observation, selection, detail_page(), store);
    }
}

/// Only manual Back needs a hold; a restart is already confirmed.
fn end_requested() -> Option<End> {
    if restart_requested() {
        Some(End::Restart)
    } else {
        (input().pressed & firmware_core::buttons::BACK != 0).then_some(End::Stop)
    }
}

/// Why the session is over, without a fault.
#[derive(Clone, Copy)]
enum End {
    Stop,
    Restart,
    /// A port without PD.
    Silent,
}

enum Outcome {
    End(End),
    HardReset(HardReset),
    Failed,
}

/// Error codes on the PD screen (`docs/meter-guide.md`).
mod code {
    pub const BUS: u8 = 0x01;
    pub const BOUNDARY: u8 = 0x03;
    pub const CONTROLLER: u8 = 0x05;
    pub const UNEXPECTED_TX: u8 = 0x06;
    pub const PEER: u8 = 0x0f;
    pub const HARD_RESET_FAILED: u8 = 0x11;
    pub const VBUS: u8 = 0x13;
    pub const HARD_RESET_RECEIVED: u8 = 0x25;
    pub const NO_OFFER: u8 = 0x28;
    pub const ENGINE: u8 = 0x2a;
    pub const HARD_RESET_SENT: u8 = 0x2c;
}

type BusError = hc32f460_hal::i2c::Error;

/// One session from the checked startup until Back, a restart or a failure.
pub async fn run(observation: &mut pd::Observation, report: pd_cc::Report) {
    // Presses made before this session (e.g. an OK with no charger) must not
    // request anything now; a pending Restart is preserved.
    crate::PD_COMMANDS.clear_stale();
    observation.phase = pd::Phase::Negotiating;
    let plug = observation.cable_test.then_some(EMARKER);
    let Ok(setup) = start(observation, &report, plug).await else {
        return;
    };
    match session(observation, setup).await {
        Outcome::End(End::Stop) => {
            let before = vbus_mv().await;
            if settle(observation).await {
                observation.phase = pd::Phase::Contracted;
                let after = vbus_mv().await;
                let spr = spr(observation);
                spr.vbus_rdy_mv = before.map(millivolts);
                spr.vbus_post_mv = after.map(millivolts);
                spr.tx_off_verified = true;
            }
        }
        Outcome::End(End::Silent) => {
            if settle(observation).await {
                observation.phase = pd::Phase::NoCapabilities;
                observation.rx_error = code::NO_OFFER;
            }
        }
        Outcome::End(End::Restart) => restart(observation).await,
        Outcome::HardReset(reset) => {
            let code = match reset {
                HardReset::Sent => code::HARD_RESET_SENT,
                HardReset::Received => code::HARD_RESET_RECEIVED,
            };
            transition_to_default(observation, code).await;
        }
        // Every transfer has ended, so a working bus can still be handed back.
        Outcome::Failed if bus_failed() => observation.restore_unverified = true,
        Outcome::Failed => {
            settle(observation).await;
        }
    }
}

/// Leave a silent boot (`docs/SAFETY.md`): start a session on the boot's
/// checked startup and send Hard Reset Signaling at once, so the charger,
/// which gave up on PD, starts over as at attach. The checked transition to
/// default and an MCU reset follow; on VBUS power the meter loses power
/// first. Returns only after a failure, recorded in `observation`: `true`
/// when VBUS was outside the start window, before anything was written.
pub async fn restart_unheard(observation: &mut pd::Observation, report: pd_cc::Report) -> bool {
    match start(observation, &report, None).await {
        Ok(_) => {
            restart(observation).await;
            false
        }
        Err(settling) => settling,
    }
}

/// Fails with `true` if VBUS was outside the start window and nothing else happened.
async fn start(
    observation: &mut pd::Observation,
    report: &pd_cc::Report,
    plug: Option<[u32; 4]>,
) -> Result<Setup, bool> {
    let Some(mv) = vbus_mv().await else {
        bus_fault(observation, ina226::ADDRESS, ina226::BUS_VOLTAGE);
        return Err(false);
    };
    spr(observation).vbus_pre_mv = Some(millivolts(mv));
    let (error, written) = match port::start(SharedBus, &BOARD, report, mv, plug).await {
        Ok(setup) => {
            observation.selected_cc = Some(setup.pin as u8);
            return Ok(setup);
        }
        Err(failure) => failure,
    };
    if written && !bus_failed() {
        settle(observation).await;
    }
    observation.phase = pd::Phase::Failed;
    match &error {
        port::Error::Config(error) => config_fault(observation, error),
        port::Error::Orientation | port::Error::InputVoltage { .. } => {
            observation.phase = pd::Phase::Guarded;
            observation.rx_error = pd::ERR_NOT_STARTED;
        }
        port::Error::Boundary { status } => {
            observation.failed_register = fusb302_pd::register::STATUS1;
            observation.failed_value = Some(*status);
            observation.rx_error = code::BOUNDARY;
        }
        port::Error::Flags => observation.rx_error = code::UNEXPECTED_TX,
    }
    Err(matches!(error, port::Error::InputVoltage { .. }))
}

/// The engine, its radio and the board's controls side by side. The radio ends
/// last, after its transfer in progress.
async fn session(observation: &mut pd::Observation, setup: Setup) -> Outcome {
    let shared = Shared::new(&BOARD);
    let selection = Selection::new(&shared);
    let plug_in_charger = observation.listen.is_some();
    selection.set_plug_in_charger(plug_in_charger);
    let cable_test = observation.cable_test;
    let list_all = cable_test || observation.scan_pd;
    let shown = RefCell::new(&mut *observation);
    let steps = cfg!(feature = "pd-boot-diagnostic").then(Instant::now);
    let mut recorder = Recorder::new(steps);
    let failure = Cell::new(None);
    let end = Cell::new(None);

    let watch = |at, trace| recorder.record(&mut shown.borrow_mut(), at, &trace);
    let store = Some(&crate::CABLE_SVID_STORE as _);
    let radio = port::drive(&shared, &BOARD, setup, SharedBus, store, watch);
    let engine = async {
        let Err(error) = pd_sink::run(&mut Port(&shared), &mut &selection, pd_spr::config()).await;
        failure.set(Some(error));
        shared.stop();
        pending::<Infallible>().await
    };
    let controls = async {
        let (mut held_since, mut ending) = (None, None);
        let mut published = Instant::now();
        loop {
            #[cfg(feature = "pd-boot-diagnostic")]
            let asleep = Instant::now();
            Timer::after(CONTROL_PERIOD).await;
            #[cfg(feature = "pd-boot-diagnostic")]
            let now = note_max(&DELAY_OVER_MAX, asleep + CONTROL_PERIOD);
            #[cfg(not(feature = "pd-boot-diagnostic"))]
            let now = Instant::now();
            let vbus = vbus_mv().await;
            if vbus.is_none() || shared.hard_reset().is_some() {
                shared.stop();
                continue;
            }
            let mut phy = shown.borrow_mut();
            selection.show(&mut phy);
            control(&mut phy, &selection, plug_in_charger, cable_test, list_all);
            if let Some(spr) = &mut phy.spr {
                shared.show_mode(spr.cable_modes.mode);
                spr.vbus_live_mv = vbus.filter(|_| spr.contract_seen).map(millivolts);
            }
            if let Some(mv) = vbus {
                shared.set_vbus(mv);
            }
            if selection.is_silent() && phy.rx_packets == 0 {
                end.set(Some(End::Silent));
                shared.stop();
            }
            match end_requested() {
                Some(End::Restart) => ending = Some(End::Restart),
                None => held_since = None,
                wanted if now >= *held_since.get_or_insert(now) + STOP_HOLD => ending = wanted,
                Some(_) => {}
            }
            // From here on the button does not matter: leaving EPR takes a while.
            // Without a contract there is nothing to leave before a restart.
            let unbound = matches!(ending, Some(End::Restart))
                && !phy.spr.is_some_and(|spr| spr.contract_seen);
            if unbound || ending.is_some() && selection.is_idle() && shared.is_quiet() {
                end.set(ending);
                shared.stop();
            } else if ending.is_some() {
                selection.request_epr_exit();
            }
            if now >= published + PUBLISH_PERIOD {
                published = now;
                crate::store_observation(&phy);
            }
        }
    };
    let Either3::First(stop) = select3(radio, engine, controls).await;

    selection.show(observation);
    if let Some(reset) = shared.hard_reset() {
        return Outcome::HardReset(reset);
    }
    if let Some(end) = end.get() {
        return Outcome::End(end);
    }
    observation.phase = pd::Phase::Failed;
    observation.rx_error = match (stop, failure.take()) {
        _ if bus_failed() => code::BUS,
        (Stop::Unstable(_), _) => code::CONTROLLER,
        (_, Some(pd_sink::Error::DataRoleConflict)) => code::PEER,
        (_, Some(pd_sink::Error::HardResetFailed)) => code::HARD_RESET_FAILED,
        (_, Some(pd_sink::Error::VbusTimeout)) => code::VBUS,
        (_, Some(pd_sink::Error::NoResponse)) => code::NO_OFFER,
        _ => code::ENGINE,
    };
    Outcome::Failed
}

/// Hard Reset Signaling makes the charger start over as at attach
/// (`docs/SAFETY.md`), and the meter with it.
async fn restart(observation: &mut pd::Observation) {
    crate::logger::prepare_restart().await;
    match port::send_hard_reset(SharedBus).await {
        Ok(()) => transition_to_default(observation, code::HARD_RESET_SENT).await,
        Err(error) => config_fault(observation, &error),
    }
}

/// PE_SNK_Transition_to_default (USB PD section 9.2.4.9), without changing Rd: see
/// VBUS fall to vSafe0V and return, then restart like a power-up. On VBUS power the
/// meter loses power during the wait instead. A source that keeps VBUS up has still
/// started over if it talks while nothing is acknowledged ([`port::overheard`]). That
/// is enough to leave the cable test, and for a saved silent boot or PD scan. It is not
/// for entering the cable test, which needs the power cycle, nor for a normal boot,
/// where a source's own Hard Resets could repeat this forever. Returns only after a failure.
async fn transition_to_default(observation: &mut pd::Observation, code: u8) {
    observation.phase = pd::Phase::Failed;
    observation.rx_error = code;
    crate::store_observation(observation);
    if !settle(observation).await {
        return;
    }
    // A failure leaves nothing overheard, and the last step checks the registers.
    let _ = port::overhear(SharedBus, observation.selected_cc).await;
    let began = Instant::now();
    let mut lowest_mv = u16::MAX;
    let mut off_at = None;
    let timeout = loop {
        let Some(mv) = vbus_mv().await else {
            return bus_fault(observation, ina226::ADDRESS, ina226::BUS_VOLTAGE);
        };
        lowest_mv = lowest_mv.min(millivolts(mv));
        match off_at {
            None if mv < VBUS_SAFE0_MV => off_at = Some(Instant::now()),
            None if began.elapsed() >= VBUS_OFF => {
                break Some(ResetTimeout::NoDrop { lowest_mv });
            }
            Some(_) if VBUS_SAFE5_MV.contains(&mv) => break None,
            Some(at) if at.elapsed() >= VBUS_ON => {
                break Some(ResetTimeout::NoReturn {
                    last_mv: millivolts(mv),
                });
            }
            _ => {}
        }
        Timer::after(CONTROL_PERIOD).await;
    };
    let started_over = timeout.is_none()
        || (observation.cable_test
            || !matches!(
                input().settings.next_boot,
                NextBoot::Normal | NextBoot::CableTest
            ))
            && port::overheard(SharedBus).await;
    if !settle(observation).await {
        return;
    }
    if started_over {
        cortex_m::peripheral::SCB::sys_reset();
    }
    spr(observation).reset_timeout = timeout;
    observation.rx_error = code::VBUS;
}

/// Put the controller back to its checked power-on baseline: Rd on, nothing
/// acknowledged. Only then may others keep using the bus.
async fn settle(observation: &mut pd::Observation) -> bool {
    observation.post_snapshot = reset_controller(observation).await;
    if observation.post_snapshot.is_none() {
        observation.restore_unverified = true;
        BUS_LATCH.fail();
    }
    observation.post_snapshot.is_some()
}

/// Also needed at boot: the controller can keep its registers through a power loss
/// that is long enough to restart the meter.
pub async fn reset_controller(observation: &mut pd::Observation) -> Option<pd::Snapshot> {
    match port::restore(SharedBus, &BOARD).await {
        Ok(snapshot) => Some(snapshot),
        Err(error) => {
            config_fault(observation, &error);
            None
        }
    }
}

fn config_fault(observation: &mut pd::Observation, error: &config::Error<BusError>) {
    match *error {
        config::Error::Bus { register, .. } => {
            bus_fault(observation, fusb302_pd::snapshot::ADDRESS, register);
        }
        config::Error::Baseline { register, value } | config::Error::Verify { register, value } => {
            observation.phase = pd::Phase::Verify;
            observation.rx_error = code::BUS;
            observation.failed_register = register;
            observation.failed_value = Some(value);
        }
    }
}

fn bus_fault(observation: &mut pd::Observation, address: u8, register: u8) {
    observation.phase = pd::Phase::Failed;
    observation.rx_error = code::BUS;
    observation.failed_register = register;
    spr(observation).failed_address = address;
    BUS_LATCH.fail();
}

fn spr(observation: &mut pd::Observation) -> &mut SprObservation {
    observation.spr.get_or_insert_with(SprObservation::pending)
}

fn millivolts(mv: u32) -> u16 {
    mv.min(u16::MAX.into()) as u16
}

/// The meter's own reading, an average over about 141 ms (`ina226::INIT`).
async fn vbus_mv() -> Option<u32> {
    let mut raw = [0; 2];
    SharedBus
        .write_read(ina226::ADDRESS, &[ina226::BUS_VOLTAGE], &mut raw)
        .await
        .ok()?;
    // 1.25 mV for each bit (INA Table 7-7).
    Some(u32::from(u16::from_be_bytes(raw)) * 5 / 4)
}
