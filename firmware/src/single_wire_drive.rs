//! Hardware adapter for SCP, FCP and AFC detection and output control.
//! Table numbers refer to Appendix B of the SCP draft standard cited in
//! `single-wire-protocols`.

use core::convert::Infallible;
use core::ops::RangeInclusive;
use cortex_m::peripheral::{DWT, SYST};
use firmware_core::qc::{ScanEntry, VDP_SRC_MV};
use firmware_core::single_wire::LineFault;
use qc_protocol::qc2::{Handshake, Progress};
use single_wire_protocols::{
    DiscoveryError, Error, Transport, afc,
    control::{ControlError, RequestError},
    fcp, scp,
};

use crate::{
    ina226::DEFAULT_SETTLE_MS,
    line_adc::{DmInput, LineAdc, LineVoltages},
    qc_drive::{DataDrive, WireDp},
};
mod afc_scan;
pub use firmware_core::single_wire::{Adapter, DEFAULT_VBUS_MV, Failure, Output, Protocol, Status};

/// Time in ms both lines stay released before entry. Application choice,
/// well past the charger's 20 ms minimum glitch filter (CHY100
/// TGLITCH(V)CHANGE), so the charger sees the lines idle.
pub(crate) const RELEASE_MS: u64 = 100;
/// Passive D+/D− ceiling in mV for a one-shot recovery. Application guard
/// below the 1.2 V bias range (TPS2513 §7.5); never clear a divider again.
const RECOVERY_IDLE_MAX_MV: u16 = 1_000;
/// Time in ms after release for VBUS to reach the default window before the
/// probe gives up. Application choice.
const SETTLE_MS: u64 = 1_000;
/// Huawei's sc8545_protocol.c waits 82 ms before each group of five
/// discovery pings. SC8545_SCP_PING_DETECT_MAX_CNT limits the whole
/// search to 15. Each ping gets its own line task step and ADC checks.
const GROUP_WAIT_MS: u64 = 82;
const PINGS_PER_GROUP: u8 = 5;
const DISCOVERY_PINGS: u8 = 15;
/// Raised D+ settling window in ms (Table B.4, Tvdp_src_on). Check at
/// 40 ms for a nominal 60 ms first ping, allowing 80 ms for a slow rise.
const DP_SETTLE_MIN_MS: u64 = 40;
const DP_SETTLE_MAX_MS: u64 = 80;
/// D+ detection-source level in mV, `VDP_SRC_SCP` (Table B.2).
const SCP_DP_MV: RangeInclusive<u16> = 2_600..=3_000;
/// Lower bound after a register reply, in mV. A working session loaded
/// raised D+ to 2.56 V. Keep the Table B.2 VDP_THRESH floor even then.
const LOADED_DP_MIN_MV: u16 = 2_500;
/// Highest idle-low D− in mV, the terminal `VIL` (Table B.2).
const IDLE_MAX_MV: u16 = 600;
/// Application bounds in ms: verify a new setpoint within 2 s, and refresh
/// protocol communication every 500 ms, ahead of the adapter's 2 s watchdog.
const OUTPUT_SETTLE_MS: u64 = 2_000;
const REFRESH_MS: u64 = 500;
/// Longest stop in ms before the released lines are given up without a
/// default VBUS reading: the adapter's 2 s watchdog (single-wire-protocols
/// `scp::control`), then `OUTPUT_SETTLE_MS` for the output to fall. Application
/// bound, so a lost VBUS read cannot hold the lines or a PD restart.
pub(crate) const STOP_TIMEOUT_MS: u64 = 2_000 + OUTPUT_SETTLE_MS;

/// An output request: mV and, for SCP, the current limit in mA (0 for FCP
/// and AFC).
pub type Request = (u16, u16);

/// The window D+ must measure in while it is driven to `dp`.
fn dp_window(dp: WireDp) -> RangeInclusive<u16> {
    match dp {
        WireDp::Scp => SCP_DP_MV,
        WireDp::Mid => VDP_SRC_MV,
    }
}

/// A protocol's identification, one transaction per poll.
enum Detection {
    Scp(scp::Detection),
    Fcp(fcp::Detection),
    Afc(afc::Detection),
}

impl Detection {
    fn answered(&self) -> bool {
        match self {
            Self::Scp(detection) => detection.answered(),
            Self::Fcp(detection) => detection.answered(),
            Self::Afc(detection) => detection.answered(),
        }
    }

    fn poll(&mut self, phy: &mut Phy<'_>) -> Result<Option<Adapter>, Failure> {
        let result = match self {
            Self::Scp(detection) => detection.poll(phy).map(|a| a.map(Adapter::Scp)),
            Self::Fcp(detection) => detection.poll(phy).map(|a| a.map(Adapter::Fcp)),
            Self::Afc(detection) => detection.poll(phy).map(|a| a.map(Adapter::Afc)),
        };
        match result {
            Err(Error::Timeout) if matches!(self, Self::Afc(_)) => Err(Failure::Silent),
            // On failure neither detector advances past the failed read.
            Err(error) => Err(Failure::Wire(error).at_register(match self {
                Self::Scp(detection) => detection.next_register(),
                Self::Fcp(detection) => detection.next_register(),
                Self::Afc(_) => 0,
            })),
            Ok(adapter) => Ok(adapter),
        }
    }
}

/// A protocol's output session.
enum Session {
    Scp(single_wire_protocols::scp::control::Session),
    Fcp(fcp::Session),
    Afc(afc::Session),
}

impl Session {
    fn start(adapter: Adapter, (mv, ma): Request) -> Result<Self, RequestError> {
        match adapter {
            Adapter::Scp(adapter) => firmware_core::scp::request(adapter, mv, ma)
                .and_then(|output| {
                    single_wire_protocols::scp::control::Session::start(adapter, output)
                })
                .map(Self::Scp),
            Adapter::Fcp(adapter) => fcp::Output::new(adapter, mv)
                .and_then(|output| fcp::Session::start(adapter, output))
                .map(Self::Fcp),
            Adapter::Afc(adapter) => afc::Voltage::from_millivolts(mv)
                .map(|voltage| Self::Afc(afc::Session::start(adapter, voltage)))
                .ok_or(RequestError::Range),
        }
    }

    fn output(&self) -> Output {
        match self {
            Self::Scp(session) => Output::Scp(session.output()),
            Self::Fcp(session) => Output::Fcp(session.output()),
            Self::Afc(session) => Output::Afc(session.output()),
        }
    }

    fn busy(&self) -> bool {
        match self {
            Self::Scp(session) => session.busy(),
            Self::Fcp(session) => session.busy(),
            Self::Afc(session) => session.busy(),
        }
    }

    fn set(&mut self, (mv, ma): Request) -> Result<(), RequestError> {
        match self {
            Self::Scp(session) => session
                .request(mv, ma)
                .and_then(|output| session.set(output)),
            Self::Fcp(session) => session.request(mv).and_then(|output| session.set(output)),
            Self::Afc(session) => afc::Voltage::from_millivolts(mv)
                .ok_or(RequestError::Range)
                .and_then(|voltage| session.set(voltage)),
        }
    }

    /// No AFC status/watchdog refresh is implemented; VBUS is still checked.
    fn refresh(&mut self) {
        match self {
            Self::Scp(session) => session.refresh(),
            Self::Fcp(session) => session.refresh(),
            Self::Afc(_) => {}
        }
    }

    fn stop(&mut self) {
        match self {
            Self::Scp(session) => session.stop(),
            Self::Fcp(session) => session.stop(),
            Self::Afc(session) => session.stop(),
        }
    }

    fn poll(&mut self, phy: &mut Phy<'_>) -> Result<(), ControlError<Infallible>> {
        match self {
            Self::Scp(session) => session.poll(phy),
            Self::Fcp(session) => session.poll(phy),
            Self::Afc(session) => session.poll(phy),
        }
    }
}

/// The request `output` answers, to compare with the request in force.
fn requested(output: Output) -> Request {
    (output.millivolts(), output.milliamps().unwrap_or(0))
}

/// Whether `request` is inside the application's power-path envelope.
fn allowed((mv, ma): Request) -> bool {
    (firmware_core::single_wire::MIN_MV..=firmware_core::single_wire::MAX_MV).contains(&mv)
        && ma <= firmware_core::single_wire::MAX_MA
}

/// SCP, FCP or AFC over the shared entry, PHY and checks: one copy of
/// this logic, the protocol chosen at run time.
pub struct Trigger {
    run: Run,
    afc_scan: Option<afc_scan::Scan>,
}

struct Run {
    protocol: Protocol,
    /// One-shot identification: no divider drive, raised D+ or bus reset.
    recovering: bool,
    /// D+ while D− carries data: the level the charger answered at.
    dp: WireDp,
    /// Activity without a valid ping is not a silent bus.
    malformed_ping: bool,
    /// Also consumes this identification's single bus-reset allowance.
    first_fault: Option<Failure>,
    state: State,
}

enum State {
    Releasing(u64),
    Divider(u64),
    Entering(Handshake),
    Recovering(ScanEntry),
    /// Wait before a discovery group or for D+ to settle.
    Settling(u64, u8),
    /// Remaining discovery attempts, including this one.
    Pinging(u8),
    /// A failed read yielded the bus. Recheck the lines before resetting.
    ResetBus,
    /// Wait for a fresh VBUS average before a single new opening ping.
    AfterReset(u64),
    /// Identification and ratings, one register read per step.
    Detecting(Detection),
    Checking(Adapter),
    Detected(Adapter),
    Output {
        session: Session,
        /// First completed setpoint request; retries keep this deadline.
        /// `None` while the initial request is being written.
        written_ms: Option<u64>,
        /// AFC voltage-mismatch retries; never resets `written_ms`.
        afc_retry: Option<firmware_core::afc::OutputRetry>,
        refresh_ms: u64,
        applied: bool,
    },
    /// The stop's transactions run, one per step.
    Closing(Session),
    Stopping(u64, Option<Failure>),
    Failed(Failure),
}

impl Trigger {
    pub fn start(protocol: Protocol, now_ms: u64, drive: &mut DataDrive) -> Self {
        drive.set(None, None);
        Self {
            run: Run {
                protocol,
                recovering: false,
                dp: WireDp::Mid,
                malformed_ping: false,
                first_fault: None,
                state: State::Releasing(now_ms),
            },
            afc_scan: None,
        }
    }

    pub fn recover(protocol: Protocol, now_ms: u64, drive: &mut DataDrive) -> Self {
        let mut trigger = Self::start(protocol, now_ms, drive);
        trigger.run.recovering = true;
        trigger
    }

    pub fn start_afc_scan(now_ms: u64, drive: &mut DataDrive) -> Self {
        Self {
            afc_scan: Some(afc_scan::Scan::new()),
            ..Self::start(Protocol::Afc, now_ms, drive)
        }
    }

    pub fn cancel_afc_scan(&mut self) {
        if let Some(scan) = &mut self.afc_scan {
            scan.cancel();
        }
    }

    pub fn protocol(&self) -> Protocol {
        self.run.protocol
    }

    pub fn recovering(&self) -> bool {
        self.run.recovering
    }

    pub fn update(
        &mut self,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        now_ms: u64,
        lines: Option<LineVoltages>,
        vbus_mv: Option<u16>,
        request: Option<Request>,
    ) -> Status {
        match &mut self.afc_scan {
            Some(scan) => scan.update(&mut self.run, drive, adc, now_ms, lines, vbus_mv),
            None => self.run.update(drive, adc, now_ms, lines, vbus_mv, request),
        }
    }

    /// An external stop must finish before a new run can start. An AFC
    /// scan's own return to default is stepped by the scan instead.
    pub fn stopping(&self) -> bool {
        self.afc_scan.is_none() && matches!(self.run.state, State::Closing(_) | State::Stopping(..))
    }

    /// Work a faster step rate finishes sooner: entry, detection, a
    /// setpoint being written or not yet followed, a refresh, or a stop.
    pub fn busy(&self) -> bool {
        match &self.run.state {
            State::Detected(_) | State::Failed(_) => false,
            State::Output {
                session, applied, ..
            } => session.busy() || !applied,
            _ => true,
        }
    }

    /// Discard the scan, if any, and finish shutting down the active run.
    pub fn stop(
        &mut self,
        now_ms: u64,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        vbus_mv: Option<u16>,
    ) -> Status {
        self.afc_scan = None;
        self.run.stop(now_ms, drive, adc, vbus_mv)
    }
}

impl Run {
    fn update(
        &mut self,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        now_ms: u64,
        lines: Option<LineVoltages>,
        vbus_mv: Option<u16>,
        request: Option<Request>,
    ) -> Status {
        let at_default = vbus_mv.is_some_and(|mv| DEFAULT_VBUS_MV.contains(&mv));
        let dp = self.dp;
        let dp_mv = dp_window(dp);
        let answered = matches!(&self.state, State::Detecting(detection) if detection.answered());
        let min_dp_mv = if answered && dp == WireDp::Scp {
            LOADED_DP_MIN_MV
        } else {
            *dp_mv.start()
        };
        let line_fault = match lines {
            None => Some(LineFault::Unreadable),
            Some(lines) if lines.dm_mv > IDLE_MAX_MV => Some(LineFault::DmHigh),
            Some(lines) if lines.dp_mv < min_dp_mv => Some(LineFault::DpLow),
            Some(lines) if lines.dp_mv > *dp_mv.end() => Some(LineFault::DpHigh),
            Some(_) => None,
        };
        let settle_ms = match (dp, line_fault) {
            (WireDp::Mid, _) if self.protocol != Protocol::Afc => GROUP_WAIT_MS,
            (WireDp::Mid, _) | (_, Some(LineFault::DpLow)) => DP_SETTLE_MAX_MS,
            _ => DP_SETTLE_MIN_MS,
        };
        // A failed AFC request may already have raised VBUS. This AFC path
        // configures no watchdog to undo an ambiguous exchange.
        let afc_output =
            self.protocol == Protocol::Afc && matches!(self.state, State::Output { .. });
        let state = core::mem::replace(&mut self.state, State::Failed(Failure::Vbus));
        // Only a read-only probe at 0.6 V may reset. Holding D− high
        // with raised D+ could look like a QC 20 V request.
        let can_reset = !self.recovering
            && request.is_none()
            && dp == WireDp::Mid
            && matches!(state, State::Pinging(_) | State::Detecting(_));
        self.state = match state {
            _ if self.recovering && !at_default => State::Failed(Failure::Vbus),
            _ if self.recovering && lines.is_none() => {
                State::Failed(Failure::Line(LineFault::Unreadable))
            }
            State::Releasing(since) if self.recovering => match lines {
                Some(l) if l.dp_mv > RECOVERY_IDLE_MAX_MV => {
                    State::Failed(Failure::Line(LineFault::DpHigh))
                }
                Some(l) if l.dm_mv > RECOVERY_IDLE_MAX_MV => {
                    State::Failed(Failure::Line(LineFault::DmHigh))
                }
                _ if now_ms.saturating_sub(since) < DEFAULT_SETTLE_MS => State::Releasing(since),
                _ => {
                    drive.set(Some(qc_protocol::qc2::Level::Mid), None);
                    State::Recovering(ScanEntry::AwaitShort(now_ms))
                }
            },
            State::Recovering(entry) => match entry.poll(now_ms, lines, vbus_mv) {
                Ok(ScanEntry::Ready(_)) => State::Settling(now_ms, DISCOVERY_PINGS),
                Ok(next) => State::Recovering(next),
                Err(qc_protocol::qc2::Failure::NotDcp) => State::Failed(Failure::NoShort),
                Err(qc_protocol::qc2::Failure::NoEntry) => State::Failed(Failure::NoRelease),
            },
            State::Releasing(since) if now_ms.saturating_sub(since) < RELEASE_MS => {
                State::Releasing(since)
            }
            State::Releasing(_) if at_default => {
                self.dp = WireDp::Mid;
                self.malformed_ping = false;
                self.first_fault = None;
                if request.is_none() && self.protocol != Protocol::Afc && DataDrive::divider(lines)
                {
                    drive.stage_divider();
                    State::Divider(now_ms)
                } else {
                    State::Entering(drive.enter(now_ms))
                }
            }
            State::Releasing(since) if now_ms.saturating_sub(since) < SETTLE_MS => {
                State::Releasing(since)
            }
            State::Releasing(_) => State::Failed(Failure::Vbus),
            State::Divider(since) => match DataDrive::divider_fault(lines) {
                _ if !at_default => State::Failed(Failure::Vbus),
                Some(fault) => State::Failed(Failure::Line(fault)),
                None if now_ms.saturating_sub(since) < DEFAULT_SETTLE_MS => State::Divider(since),
                None => State::Entering(drive.enter(now_ms)),
            },
            State::Entering(handshake) => match lines {
                None => State::Failed(Failure::Line(LineFault::Unreadable)),
                Some(lines) => match handshake.poll(now_ms, lines.dm_mv) {
                    Progress::Waiting(handshake) => State::Entering(handshake),
                    Progress::Failed(reason) => State::Failed(match reason {
                        qc_protocol::qc2::Failure::NotDcp => Failure::NoShort,
                        qc_protocol::qc2::Failure::NoEntry => Failure::NoRelease,
                    }),
                    Progress::Ready(_) => State::Settling(now_ms, DISCOVERY_PINGS),
                },
            },
            State::Settling(since, left) if now_ms.saturating_sub(since) < settle_ms => {
                State::Settling(since, left)
            }
            // Recheck the measurements on the step that actually transmits.
            State::Settling(..)
            | State::Pinging(_)
            | State::Detecting(_)
            | State::ResetBus
            | State::AfterReset(_)
                if !at_default =>
            {
                State::Failed(Failure::Vbus)
            }
            State::Settling(..)
            | State::Pinging(_)
            | State::Detecting(_)
            | State::ResetBus
            | State::AfterReset(_)
                if let Some(fault) = line_fault =>
            {
                State::Failed(if answered {
                    Failure::LineAfterReply(fault)
                } else {
                    Failure::Line(fault)
                })
            }
            State::ResetBus => match Phy::new(drive, adc.dm_input(), dp) {
                None => State::Failed(Failure::Clock),
                Some(mut phy) => match single_wire_protocols::reset_bus(&mut phy) {
                    Ok(()) => State::AfterReset(embassy_time::Instant::now().as_millis()),
                    Err(error) => State::Failed(Failure::Wire(error)),
                },
            },
            State::AfterReset(since) if now_ms.saturating_sub(since) < DEFAULT_SETTLE_MS => {
                State::AfterReset(since)
            }
            // No partial ratings, level change or second discovery sweep.
            State::AfterReset(_) => State::Pinging(1),
            State::Settling(..) if self.protocol == Protocol::Afc => {
                State::Detecting(Detection::Afc(afc::Detection::new()))
            }
            // Compatibility policy, not a protocol requirement: reserve
            // the last group for raised D+ only after complete silence.
            State::Settling(_, PINGS_PER_GROUP)
                if !self.recovering && dp == WireDp::Mid && !self.malformed_ping =>
            {
                self.dp = WireDp::Scp;
                drive.wire(self.dp, None);
                State::Settling(embassy_time::Instant::now().as_millis(), PINGS_PER_GROUP)
            }
            State::Settling(_, left) => State::Pinging(left),
            State::Pinging(left) => self.ping(drive, adc, left),
            State::Detecting(mut detection) => {
                let result = Phy::new(drive, adc.dm_input(), dp)
                    .ok_or(Failure::Clock)
                    .and_then(|mut phy| detection.poll(&mut phy));
                match result {
                    Ok(None) => State::Detecting(detection),
                    Ok(Some(adapter)) => {
                        // Identification alone releases the lines. An output
                        // request keeps D+ asserted into the session.
                        if request.is_none() {
                            drive.set(None, None);
                        }
                        State::Checking(adapter)
                    }
                    Err(error) => State::Failed(error),
                }
            }
            State::Checking(adapter) if at_default => match request {
                None => State::Detected(adapter),
                // Only queued here: the transactions run one per step.
                Some(request) => match Session::start(adapter, request) {
                    Ok(session) => State::Output {
                        session,
                        written_ms: None,
                        afc_retry: None,
                        refresh_ms: now_ms,
                        applied: false,
                    },
                    Err(error) => State::Failed(Failure::Control(ControlError::Request(error))),
                },
            },
            State::Checking(_) => State::Failed(Failure::Vbus),
            State::Detected(_) if request.is_some() => {
                drive.set(None, None);
                State::Releasing(now_ms)
            }
            State::Detected(adapter) => State::Detected(adapter),
            State::Output {
                mut session,
                mut written_ms,
                mut afc_retry,
                mut refresh_ms,
                mut applied,
            } => {
                let result = (|| {
                    let vbus = vbus_mv.ok_or(Failure::Vbus)?;
                    if vbus > firmware_core::single_wire::MAX_MV {
                        return Err(Failure::Vbus);
                    }
                    let request = request.ok_or(Failure::Vbus)?;
                    // Revalidate against freshly read ratings, not cached UI evidence.
                    if !allowed(request) {
                        return Err(Failure::Vbus);
                    }
                    let target = session.output();
                    // A changed request waits for the running procedure.
                    if !session.busy() && requested(target) != request {
                        session
                            .set(request)
                            .map_err(|error| Failure::Control(ControlError::Request(error)))?;
                        written_ms = None;
                        afc_retry = None;
                        applied = false;
                    }
                    if !session.busy() {
                        if let Some(written) = written_ms {
                            let followed =
                                firmware_core::single_wire::followed(target.millivolts(), vbus);
                            if (applied && !followed)
                                || (!followed && now_ms.saturating_sub(written) >= OUTPUT_SETTLE_MS)
                            {
                                return Err(Failure::Vbus);
                            }
                            applied |= followed;
                            if let (Some(retry), Output::Afc(voltage)) = (&mut afc_retry, target)
                                && retry.retry(
                                    now_ms.saturating_sub(refresh_ms),
                                    voltage,
                                    Some(vbus),
                                )
                            {
                                // Re-send the same setpoint without extending
                                // its original voltage-verification deadline.
                                session.set(request).map_err(|error| {
                                    Failure::Control(ControlError::Request(error))
                                })?;
                            }
                        }
                        if !session.busy() {
                            if now_ms.saturating_sub(refresh_ms) < REFRESH_MS {
                                return Ok(());
                            }
                            session.refresh();
                        }
                    }
                    // One transaction per step; any traffic refreshes the
                    // watchdog.
                    communicate(drive, adc, dp, |phy| session.poll(phy))?;
                    refresh_ms = now_ms;
                    if !session.busy() && written_ms.is_none() {
                        written_ms = Some(now_ms);
                        if self.protocol == Protocol::Afc {
                            afc_retry = Some(firmware_core::afc::OutputRetry::default());
                        }
                    }
                    Ok(())
                })();
                match result {
                    Ok(()) => State::Output {
                        session,
                        written_ms,
                        afc_retry,
                        refresh_ms,
                        applied,
                    },
                    Err(error) => State::Failed(error),
                }
            }
            State::Closing(session) => State::Closing(session),
            State::Stopping(since, error) => State::Stopping(since, error),
            State::Failed(error) => State::Failed(error),
        };
        if let State::Failed(fault) = self.state {
            match fault {
                // Only a VBUS failure or a valid negative reply supersedes
                // the original read. An aborted reset still releases both lines.
                Failure::Vbus | Failure::Wire(Error::NotScp | Error::NotFcp | Error::Nack) => {}
                _ if let Some(first) = self.first_fault => self.state = State::Failed(first),
                Failure::Read { error, .. } if can_reset && !error.is_timing() => {
                    self.first_fault = Some(fault);
                    self.state = State::ResetBus;
                }
                _ => {}
            }
        }
        match self.state {
            State::Releasing(_) | State::Divider(_) | State::Entering(_) | State::Recovering(_) => {
                Status::Entering
            }
            State::Settling(..)
            | State::Pinging(_)
            | State::ResetBus
            | State::AfterReset(_)
            | State::Detecting(_)
            | State::Checking(_) => Status::Reading,
            State::Detected(adapter) => Status::Detected(adapter),
            State::Output {
                ref session,
                applied,
                ..
            } => Status::Output {
                output: session.output(),
                applied,
            },
            State::Closing(_) | State::Stopping(_, _) => Status::Stopping,
            State::Failed(error) => {
                if afc_output {
                    // Best effort: retain the original failure if reset also
                    // fails. Shutdown still measures VBUS before handoff.
                    let _ = reset_afc(drive, adc);
                }
                drive.set(None, None);
                Status::Failed(error)
            }
        }
    }

    /// Once a charger responds, never switch D+ because a command failed.
    fn ping(&mut self, drive: &mut DataDrive, adc: &mut LineAdc, left: u8) -> State {
        let Some(mut phy) = Phy::new(drive, adc.dm_input(), self.dp) else {
            return State::Failed(Failure::Clock);
        };
        // Use the reply as the opening ping of the first read. Yielding here
        // would miss the 1–2 UI request window. AFC never uses this link.
        let (register, result) = match self.protocol {
            Protocol::Scp => (
                scp::Detection::new().next_register(),
                scp::Detection::discover(&mut phy).map(Detection::Scp),
            ),
            Protocol::Fcp => (
                fcp::Detection::new().next_register(),
                fcp::Detection::discover(&mut phy).map(Detection::Fcp),
            ),
            Protocol::Afc => return State::Detecting(Detection::Afc(afc::Detection::new())),
        };
        match result {
            Ok(detection) => return State::Detecting(detection),
            Err(DiscoveryError::Ping(Error::Timeout)) => {}
            Err(DiscoveryError::Ping(Error::Framing)) => self.malformed_ping = true,
            Err(DiscoveryError::Read(error)) => {
                return State::Failed(Failure::Wire(error).at_register(register));
            }
            Err(DiscoveryError::Ping(error)) => return State::Failed(Failure::Wire(error)),
        }
        drop(phy);
        match left - 1 {
            0 if self.malformed_ping => State::Failed(Failure::Wire(Error::Framing)),
            0 => State::Failed(Failure::NoPing),
            n if n.is_multiple_of(PINGS_PER_GROUP) => {
                State::Settling(embassy_time::Instant::now().as_millis(), n)
            }
            n => State::Pinging(n),
        }
    }

    /// On an orderly stop, run the protocol's stop (SCP leaves protocol
    /// output mode, FCP sets its lowest voltage, AFC sends its reset pulse),
    /// then release D+. SCP errors use D+ protection and its watchdog;
    /// AFC output errors get a best-effort reset, not another setpoint.
    /// Do not hand the lines to QC until measured VBUS is back at default,
    /// or `STOP_TIMEOUT_MS` has passed.
    fn stop(
        &mut self,
        now_ms: u64,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        vbus_mv: Option<u16>,
    ) -> Status {
        let state = core::mem::replace(&mut self.state, State::Failed(Failure::Vbus));
        let (since, error) = match state {
            State::Stopping(since, error) => (since, error),
            State::Output {
                session: Session::Afc(_),
                ..
            } => {
                // The reference driver's leave path uses a 100-UI reset,
                // independent of whether the last setpoint was acknowledged.
                let error = reset_afc(drive, adc).err();
                return self.settle(now_ms, error, now_ms, drive, vbus_mv);
            }
            State::Output { mut session, .. } => {
                // Queued work is replaced: a half-written setpoint ends here.
                session.stop();
                return self.close(session, now_ms, drive, adc, vbus_mv);
            }
            State::Closing(session) => return self.close(session, now_ms, drive, adc, vbus_mv),
            State::Failed(error) => (now_ms, Some(error)),
            _ => (now_ms, None),
        };
        self.settle(since, error, now_ms, drive, vbus_mv)
    }

    /// Run one stop transaction; release once they are all done or one fails.
    fn close(
        &mut self,
        mut session: Session,
        now_ms: u64,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        vbus_mv: Option<u16>,
    ) -> Status {
        match communicate(drive, adc, self.dp, |phy| session.poll(phy)) {
            Ok(()) if session.busy() => {
                self.state = State::Closing(session);
                Status::Stopping
            }
            result => self.settle(now_ms, result.err(), now_ms, drive, vbus_mv),
        }
    }

    /// Release the lines and wait for default VBUS, at most
    /// `STOP_TIMEOUT_MS` from `since`.
    fn settle(
        &mut self,
        since: u64,
        error: Option<Failure>,
        now_ms: u64,
        drive: &mut DataDrive,
        vbus_mv: Option<u16>,
    ) -> Status {
        drive.set(None, None);
        self.state = State::Stopping(since, error);
        let settled = vbus_mv.is_some_and(|mv| DEFAULT_VBUS_MV.contains(&mv)) && now_ms > since;
        if settled || now_ms.saturating_sub(since) >= STOP_TIMEOUT_MS {
            return Status::Stopped;
        }
        error.map_or(Status::Stopping, Status::Failed)
    }
}

/// Samsung's `afc_reset`: a 100-UI D− high pulse, not a register write.
fn reset_afc(drive: &mut DataDrive, adc: &mut LineAdc) -> Result<(), Failure> {
    communicate(drive, adc, WireDp::Mid, |phy| {
        afc::reset(phy).map_err(ControlError::Wire)
    })
}

fn communicate<R>(
    drive: &mut DataDrive,
    adc: &mut LineAdc,
    dp: WireDp,
    operation: impl FnOnce(&mut Phy<'_>) -> Result<R, ControlError<Infallible>>,
) -> Result<R, Failure> {
    let mut phy = Phy::new(drive, adc.dm_input(), dp).ok_or(Failure::Clock)?;
    operation(&mut phy).map_err(Failure::Control)
}

/// BASEPRI during timed exchanges: masks every NVIC line (priorities 1
/// and above, `NVIC_PRIO_BITS` = 4) so no handler stretches a bit; SysTick
/// (priority 0) still runs outside syncs. Handlers delayed samples by
/// 33 µs against the 8 µs budget on hardware. Masked lines stay pending and
/// run on restore, including during a released recovery gap. Thread-mode
/// tasks still wait for this busy loop.
const TRANSACTION_BASEPRI: u8 = 1 << (8 - hc32f460_pac::NVIC_PRIO_BITS);

/// The pinned transport's 100-UI retry gap (also before an AFC reset).
/// The *driven* AFC and SCP/FCP reset pulses are just as long.
const RECOVERY_US: u32 = 100 * single_wire_protocols::UI_US;

struct Phy<'a> {
    drive: &'a mut DataDrive,
    dp: WireDp,
    receiver: DmInput<'a>,
    /// Only an explicit D− release can start an interruptible recovery gap.
    released: bool,
    start: u32,
    cycles_per_us: u32,
    basepri: u8,
}

impl Drop for Phy<'_> {
    fn drop(&mut self) {
        self.restore_mask();
    }
}

/// Start the DWT cycle counter and return HCLK cycles per µs, or `None`
/// when that clock cannot time microseconds.
pub fn cycle_clock() -> Option<u32> {
    // The HAL's SysTick reload is HCLK cycles per one millisecond tick.
    const MICROS_PER_TICK: u32 = 1_000;
    let period = SYST::get_reload() + 1;
    let cycles_per_us = period / MICROS_PER_TICK;
    if cycles_per_us == 0 || !period.is_multiple_of(MICROS_PER_TICK) {
        return None;
    }
    // SAFETY: only enable the shared read-only cycle clock; never reset it.
    // The energy-store adapter also enables/reads DWT without resetting.
    let mut core = unsafe { cortex_m::Peripherals::steal() };
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    let start = DWT::cycle_count();
    cortex_m::asm::delay(cycles_per_us);
    if DWT::cycle_count() == start {
        return None;
    }
    Some(cycles_per_us)
}

impl<'a> Phy<'a> {
    fn new(drive: &'a mut DataDrive, receiver: DmInput<'a>, dp: WireDp) -> Option<Self> {
        let cycles_per_us = cycle_clock()?;
        let basepri = cortex_m::register::basepri::read();
        cortex_m::register::basepri_max::write(TRANSACTION_BASEPRI);
        let start = DWT::cycle_count();
        Some(Self {
            drive,
            dp,
            receiver,
            released: false,
            start,
            cycles_per_us,
            basepri,
        })
    }

    fn restore_mask(&self) {
        // SAFETY: this thread-mode owner raised BASEPRI solely for wire
        // timing. No critical section relies on it; restore the incoming mask.
        unsafe { cortex_m::register::basepri::write(self.basepri) };
    }
}

impl Transport for Phy<'_> {
    type Error = Infallible;
    fn drive(&mut self, high: Option<bool>) -> Result<(), Infallible> {
        self.drive.wire(self.dp, high);
        self.released = high.is_none();
        Ok(())
    }
    fn sample(&mut self) -> Result<bool, Infallible> {
        Ok(self.receiver.high())
    }
    fn with_tx_sync<R>(&mut self, send: impl FnOnce(&mut Self) -> R) -> R {
        // BASEPRI leaves SysTick running, but even 5 µs of timer work can
        // spoil a 40 µs sync. Defer it through the next edge only: at most
        // three nominal 40 µs pulses, well under the 1 ms tick period.
        cortex_m::interrupt::free(|_| send(self))
    }
    fn now_us(&self) -> u32 {
        // A bounded detection finishes well before one 32-bit counter wrap.
        DWT::cycle_count().wrapping_sub(self.start) / self.cycles_per_us
    }
    fn delay_us(&mut self, us: u32) {
        // Keep RX waits and all driven pulses masked. During recovery no
        // edge is timed; an interrupt may lengthen but never shorten the gap.
        let recovery = us == RECOVERY_US && self.released;
        if recovery {
            self.restore_mask();
        }
        let start = DWT::cycle_count();
        while DWT::cycle_count().wrapping_sub(start) < us * self.cycles_per_us {
            core::hint::spin_loop();
        }
        if recovery {
            cortex_m::register::basepri_max::write(TRANSACTION_BASEPRI);
        }
    }
}
