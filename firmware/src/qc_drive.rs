//! Quick Charge trigger: the D+/D− drive, and the entry handshake, requests
//! and probe the Quick Charge page asks for, each checked against the
//! measured output.
//!
//! Each line has two port B outputs; the source firmware's encoding of a level
//! on a pair is: GND drives both low, 0.6 V drives the first high and the
//! second low, 3.3 V drives both high. The resistor network between the pins
//! and the lines is not documented, so the line ADC reads the driven levels
//! back.

use embassy_time::Duration;
use firmware_core::buttons::QcTarget;
use firmware_core::charger_scan::Recovery;
use firmware_core::dcp::{self, Dcp};
use firmware_core::lines::LineVoltages;
use firmware_core::qc::{FixedCheck, Probe, ScanEntry};
use firmware_core::settings::QcPhase;
use firmware_core::single_wire::LineFault;
use hc32f460_hal::gpio::{Level as GpioLevel, OutputGroup, Port};
use qc_protocol::detect::{Action, Outcome, Report};
use qc_protocol::qc2::{Failure, Handshake, Level, Progress, REQUEST_SETTLE_MS, Session, Voltage};
use qc_protocol::qc3::{Continuous, PULSE_US};

use crate::ina226::DEFAULT_SETTLE_MS;
use crate::single_wire_drive::{self, Protocol};

pub use firmware_core::qc::Status;

/// Port B pins driving D+ and D−, each line through a pair, first then
/// second, as the source firmware drives them.
const PINS: [u8; 4] = [8, 3, 9, 4];

/// Each pin's level putting `level` on its pair.
fn encode(level: Level) -> [GpioLevel; 2] {
    match level {
        Level::Low => [GpioLevel::Low, GpioLevel::Low],
        Level::Mid => [GpioLevel::High, GpioLevel::Low],
        Level::High => [GpioLevel::High, GpioLevel::High],
    }
}

/// D+ pair for the SCP detection source, the 0.6 V pair reversed. Its level
/// through the undocumented network is unknown, so the SCP probe measures
/// it against `VDP_SRC_SCP` (2.6–3.0 V) before transmitting anything.
const SCP_DP: [GpioLevel; 2] = [GpioLevel::Low, GpioLevel::High];

/// D+ while D− carries single-wire data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WireDp {
    /// SCP's detection source ([`SCP_DP`]), which FCP shares.
    Scp,
    /// BC1.2's 0.6 V, kept after entry.
    Mid,
}

/// Owns PB3, PB4, PB8 and PB9.
pub(crate) struct DataDrive {
    pins: OutputGroup<4>,
}

impl DataDrive {
    /// # Safety
    /// See [`Trigger::new`].
    unsafe fn new() -> Self {
        Self {
            // SAFETY: forwarded from this function's contract.
            pins: unsafe { OutputGroup::new_high_drive(Port::B, PINS) },
        }
    }

    /// Drive each line to its level, or leave it undriven (`None`). Both
    /// lines change together, well inside the charger's 20 ms minimum
    /// Output Voltage Glitch Filter Time (CHY100 TGLITCH(V)CHANGE).
    pub(crate) fn set(&mut self, dp: Option<Level>, dm: Option<Level>) {
        let [dp1, dp2] = dp.map_or([None; 2], |level| encode(level).map(Some));
        let [dm1, dm2] = dm.map_or([None; 2], |level| encode(level).map(Some));
        self.pins.drive([dp1, dp2, dm1, dm2]);
    }

    pub(crate) fn divider(lines: Option<LineVoltages>) -> bool {
        lines.and_then(|l| dcp::read(l.dp_mv, l.dm_mv)) == Some(Dcp::Divider3)
    }

    /// Some automatic DCPs start with both lines biased at 2.7 V before
    /// switching to the BC1.2 short (TPS25860-Q1 §10.3.17.3). Experiment:
    /// bring both lines low so D+ cannot stay biased above VDAT(REF)
    /// during the idle interval (CHY100). This is not short evidence.
    pub(crate) fn stage_divider(&mut self) {
        self.levels((Level::Low, Level::Low));
    }

    /// Both lines must be below the comparator band at divider handoff.
    pub(crate) fn divider_fault(lines: Option<LineVoltages>) -> Option<LineFault> {
        match lines {
            None => Some(LineFault::Unreadable),
            Some(l) if l.dp_mv >= dcp::VDAT_REF_MIN_MV => Some(LineFault::DpHigh),
            Some(l) if l.dm_mv >= dcp::VDAT_REF_MIN_MV => Some(LineFault::DmHigh),
            Some(_) => None,
        }
    }

    /// Start the *whole* handshake, releasing any divider pull-down.
    pub(crate) fn enter(&mut self, now_ms: u64) -> Handshake {
        self.set(Some(Level::Mid), None);
        Handshake::start(now_ms)
    }

    /// Hold D+ at `dp` and drive D− as the digital data line: low or high,
    /// or released (`None`) for the charger's replies.
    pub(crate) fn wire(&mut self, dp: WireDp, high: Option<bool>) {
        let dm = high.map(|high| if high { Level::High } else { Level::Low });
        let [dm1, dm2] = dm.map_or([None; 2], |level| encode(level).map(Some));
        let [dp1, dp2] = match dp {
            WireDp::Scp => SCP_DP,
            WireDp::Mid => encode(Level::Mid),
        }
        .map(Some);
        self.pins.drive([dp1, dp2, dm1, dm2]);
    }

    /// Drive `(D+, D−)` levels.
    fn levels(&mut self, (dp, dm): (Level, Level)) {
        self.set(Some(dp), Some(dm));
    }

    /// Drive `pulse` for `PULSE_US`, then `hold`. The wait is busy, so no
    /// other thread-mode task can stretch it; an interrupt can only lengthen
    /// it by its own run time, still far inside the 20 ms a pulse must stay
    /// under (`PULSE_US`).
    fn pulse(&mut self, pulse: (Level, Level), hold: (Level, Level)) {
        self.levels(pulse);
        embassy_time::block_for(Duration::from_micros(u64::from(PULSE_US)));
        self.levels(hold);
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Drive(levels) => self.levels(levels),
            Action::Pulse { pulse, hold } => self.pulse(pulse, hold),
            Action::Finish(_) => {}
        }
    }
}

/// Trigger progress; the handshake must complete before any request.
enum State {
    Off,
    Releasing(u64),
    Divider(u64),
    /// Local Full Scan: only D+ is driven, until D− follows it low.
    LocalDivider(u64),
    /// SCP, FCP or AFC, for this attempt.
    Wire(u8, single_wire_drive::Trigger),
    Entering(Handshake),
    Local(ScanEntry),
    Failed(Failure, QcTarget),
    Active {
        session: Session,
        target: QcTarget,
        check: FixedCheck,
    },
    /// 5 V requested at `since_ms` before `target`: the way into continuous
    /// mode from a known output, and out of it (a charger was seen to ignore
    /// a fixed request sent straight from it).
    Resetting {
        session: Session,
        target: QcTarget,
        since_ms: u64,
    },
    /// Continuous mode requested at `since_ms`; steps wait for the charger
    /// to take it.
    Stepping {
        session: Session,
        continuous: Continuous,
        since_ms: u64,
    },
    Detecting(Probe),
    Detected(Session, Report),
}

/// The Quick Charge trigger, stepped with each line scan.
pub struct Trigger {
    drive: DataDrive,
    state: State,
}

impl Trigger {
    /// Select GPIO with high drive on the four pins, outputs disabled so the
    /// lines stay undriven.
    ///
    /// # Safety
    /// Call once, after JTAG is released (PB3/PB4 are JTAG pins at reset,
    /// RM 9.3.1, 9.3.2). The caller gives these four pins to this owner.
    pub unsafe fn new() -> Self {
        Self {
            // SAFETY: forwarded from this function's contract.
            drive: unsafe { DataDrive::new() },
            state: State::Off,
        }
    }

    /// SCP, FCP or AFC shutdown keeps measuring VBUS even after its request
    /// is cleared.
    pub fn single_wire_active(&self) -> bool {
        matches!(self.state, State::Wire(..))
    }

    pub fn checking_divider(&self) -> bool {
        matches!(self.state, State::LocalDivider(_))
    }

    /// Check for a divider handoff or advance a single-wire transaction.
    pub fn fast_poll(&self) -> bool {
        match &self.state {
            State::LocalDivider(_) => true,
            State::Wire(_, trigger) => trigger.busy(),
            _ => false,
        }
    }

    /// Move toward `target`; `None` releases D+/D−. `lines` and `vbus_mv`
    /// are the latest measurements, `None` after a failed read. Only local
    /// full scans supply a phase. On Err, leave the pins alone, record that
    /// phase, then poll again with fresh inputs before changing the lines.
    pub fn update(
        &mut self,
        now_ms: u64,
        target: Option<QcTarget>,
        lines: Option<LineVoltages>,
        vbus_mv: Option<u16>,
        adc: &mut crate::line_adc::LineAdc,
        phase: Option<QcPhase>,
    ) -> Result<Status, QcPhase> {
        let wire = match target {
            Some(QcTarget::Scp(attempt) | QcTarget::Recover(Recovery::Scp(attempt))) => {
                Some((Protocol::Scp, attempt, None))
            }
            Some(QcTarget::ScpOutput { attempt, mv, ma }) => {
                Some((Protocol::Scp, attempt, Some((mv, ma))))
            }
            Some(QcTarget::Fcp(attempt) | QcTarget::Recover(Recovery::Fcp(attempt))) => {
                Some((Protocol::Fcp, attempt, None))
            }
            Some(QcTarget::FcpOutput { attempt, mv }) => {
                Some((Protocol::Fcp, attempt, Some((mv, 0))))
            }
            Some(
                QcTarget::Afc(attempt) | QcTarget::AfcScan(attempt) | QcTarget::AfcCancel(attempt),
            ) => Some((Protocol::Afc, attempt, None)),
            Some(QcTarget::AfcOutput { attempt, mv }) => {
                Some((Protocol::Afc, attempt, Some((mv, 0))))
            }
            _ => None,
        };
        // A stopping run finishes before the same attempt can start again.
        if let State::Wire(attempt, trigger) = &mut self.state
            && (trigger.stopping()
                || wire.is_none_or(|(protocol, current, _)| {
                    protocol != trigger.protocol()
                        || current != *attempt
                        || trigger.recovering() != matches!(target, Some(QcTarget::Recover(_)))
                }))
        {
            let status = trigger.stop(now_ms, &mut self.drive, adc, vbus_mv);
            if status != single_wire_drive::Status::Stopped {
                return Ok(Status::wire(trigger.protocol(), *attempt, status));
            }
            self.state = State::Releasing(now_ms);
        }
        if let Some((protocol, attempt, request)) = wire {
            if !matches!(&self.state, State::Wire(current, trigger)
                if *current == attempt && trigger.protocol() == protocol)
            {
                let trigger = match target {
                    Some(QcTarget::Recover(_)) => {
                        single_wire_drive::Trigger::recover(protocol, now_ms, &mut self.drive)
                    }
                    Some(QcTarget::AfcScan(_) | QcTarget::AfcCancel(_)) => {
                        single_wire_drive::Trigger::start_afc_scan(now_ms, &mut self.drive)
                    }
                    _ => single_wire_drive::Trigger::start(protocol, now_ms, &mut self.drive),
                };
                self.state = State::Wire(attempt, trigger);
            }
            if let State::Wire(_, trigger) = &mut self.state {
                if matches!(target, Some(QcTarget::AfcCancel(_))) {
                    trigger.cancel_afc_scan();
                }
                return Ok(Status::wire(
                    protocol,
                    attempt,
                    trigger.update(&mut self.drive, adc, now_ms, lines, vbus_mv, request),
                ));
            }
        }
        let dm_mv = lines.map(|lines| lines.dm_mv);
        let at_default = vbus_mv.is_some_and(|mv| single_wire_drive::DEFAULT_VBUS_MV.contains(&mv));
        // A local scan may replace a raised output. Let the old VBUS
        // average clear before taking a new passive signature.
        let release_ms = if phase.is_some() {
            DEFAULT_SETTLE_MS
        } else {
            single_wire_drive::RELEASE_MS
        };
        let state = core::mem::replace(&mut self.state, State::Off);
        self.state = match (state, target) {
            (State::Off, None) => State::Off,
            // Releasing D+ lets it fall below VDAT(REF), which returns the
            // charger to 5 V (CHY100).
            (_, None) => {
                self.drive.set(None, None);
                State::Off
            }
            (State::Releasing(since), Some(_)) if now_ms.saturating_sub(since) < release_ms => {
                State::Releasing(since)
            }
            // A bounded single-wire stop releases ownership even if reset
            // failed. That timeout is not evidence of 5 V: never start QC
            // on a still-raised or unmeasured output.
            (State::Off | State::Releasing(_) | State::Wire(..), Some(_)) if !at_default => {
                self.drive.set(None, None);
                State::Releasing(now_ms)
            }
            (State::Off | State::Releasing(_) | State::Wire(..), Some(target)) => {
                let next = if target == QcTarget::Detect && DataDrive::divider(lines) {
                    QcPhase::Divider
                } else {
                    QcPhase::Handshake
                };
                match phase {
                    Some(QcPhase::Start) => return Err(next),
                    // Don't switch sequences or loop on flash writes if
                    // the passive signature changes during the save.
                    Some(saved) if saved != next || lines.is_none() => {
                        State::Failed(Failure::NotDcp, target)
                    }
                    Some(QcPhase::Divider) => {
                        self.drive.set(Some(Level::Low), None);
                        State::LocalDivider(now_ms)
                    }
                    None if next == QcPhase::Divider => {
                        self.drive.stage_divider();
                        State::Divider(now_ms)
                    }
                    _ => self.enter_qc(now_ms, phase),
                }
            }
            // A local scan started from a manual QC output must not reuse
            // that session or probe it before saving the entry checkpoint.
            (_, Some(QcTarget::Detect)) if phase == Some(QcPhase::Start) => {
                self.drive.set(None, None);
                State::Releasing(now_ms)
            }
            // Don't hold a divider port low through an entire VBUS average
            // or a flash write. Keep the old settling budget as a deadline
            // for undriven D−, not a minimum pulse width.
            (State::LocalDivider(since), Some(target)) => {
                let valid = at_default && phase == Some(QcPhase::Divider);
                let elapsed = now_ms.saturating_sub(since);
                match DataDrive::divider_fault(lines) {
                    None if valid && elapsed <= DEFAULT_SETTLE_MS => self.enter_qc(now_ms, phase),
                    Some(LineFault::DmHigh) if valid && elapsed < DEFAULT_SETTLE_MS => {
                        State::LocalDivider(since)
                    }
                    _ => {
                        self.drive.set(None, None);
                        State::Failed(Failure::NotDcp, target)
                    }
                }
            }
            (State::Divider(since), Some(target)) => {
                if !at_default || DataDrive::divider_fault(lines).is_some() {
                    self.drive.set(None, None);
                    State::Failed(Failure::NotDcp, target)
                } else if now_ms.saturating_sub(since) < DEFAULT_SETTLE_MS {
                    State::Divider(since)
                } else {
                    self.enter_qc(now_ms, phase)
                }
            }
            // A different request cannot inherit a local scan's entry.
            (State::Local(_), Some(_)) if phase.is_none() => {
                self.drive.set(None, None);
                State::Releasing(now_ms)
            }
            (State::Local(entry), Some(target)) => match entry.poll(now_ms, lines, vbus_mv) {
                // Save only after two matching samples, never between them.
                // The handshake still has to verify sustained D− release.
                Ok(next @ ScanEntry::Entering(_)) if phase == Some(QcPhase::Divider) => {
                    self.state = State::Local(next);
                    return Err(QcPhase::Handshake);
                }
                Ok(ready @ ScanEntry::Ready(_)) if phase == Some(QcPhase::Handshake) => {
                    self.state = State::Local(ready);
                    return Err(QcPhase::Requests);
                }
                Ok(ScanEntry::Ready(session)) if phase == Some(QcPhase::Requests) => {
                    self.begin(session, target, now_ms, vbus_mv)
                }
                Ok(next) => State::Local(next),
                Err(failure) => {
                    self.drive.set(None, None);
                    State::Failed(failure, target)
                }
            },
            (State::Entering(handshake), Some(target)) => match dm_mv {
                // A failed scan waits for the next one.
                None => State::Entering(handshake),
                Some(dm_mv) => match handshake.poll(now_ms, dm_mv) {
                    Progress::Waiting(handshake) => State::Entering(handshake),
                    Progress::Ready(session) => self.begin(session, target, now_ms, vbus_mv),
                    Progress::Failed(failure) => {
                        self.drive.set(None, None);
                        State::Failed(failure, target)
                    }
                },
            },
            (State::Failed(_, last), Some(next @ QcTarget::Volts { .. })) if next != last => {
                State::Releasing(now_ms)
            }
            (failed @ State::Failed(..), Some(_)) => failed,
            (active @ State::Active { target, .. }, Some(requested))
                if requested == target && matches!(target, QcTarget::Volts { .. }) =>
            {
                active
            }
            (State::Active { session, .. }, Some(target)) => {
                self.begin(session, target, now_ms, vbus_mv)
            }
            (
                State::Resetting {
                    session, since_ms, ..
                },
                Some(target),
            ) if now_ms.saturating_sub(since_ms) < REQUEST_SETTLE_MS => State::Resetting {
                session,
                target,
                since_ms,
            },
            (State::Resetting { session, .. }, Some(QcTarget::Steps(_))) => {
                let (continuous, levels) = Continuous::request(&session, Voltage::V5);
                self.drive.levels(levels);
                State::Stepping {
                    session,
                    continuous,
                    since_ms: now_ms,
                }
            }
            (State::Resetting { session, .. }, Some(target)) => {
                self.begin(session, target, now_ms, vbus_mv)
            }
            (
                State::Stepping {
                    session,
                    mut continuous,
                    since_ms,
                },
                Some(QcTarget::Steps(target_mv)),
            ) => {
                // One step per scan, once the charger took the mode.
                if now_ms.saturating_sub(since_ms) >= REQUEST_SETTLE_MS
                    && let Some(pulse) = continuous.step_toward(target_mv)
                {
                    self.drive.pulse(pulse, continuous.hold());
                }
                State::Stepping {
                    session,
                    continuous,
                    since_ms,
                }
            }
            (State::Stepping { session, .. }, Some(target)) => self.reset(session, target, now_ms),
            (State::Detecting(mut probe), Some(QcTarget::Detect)) => {
                match vbus_mv.and_then(|mv| probe.poll(now_ms, mv)) {
                    Some(Action::Finish(report)) => {
                        let session = probe.into_session();
                        self.drive.levels(session.request(Voltage::V5));
                        State::Detected(session, report)
                    }
                    Some(action) => {
                        self.drive.apply(action);
                        State::Detecting(probe)
                    }
                    None => State::Detecting(probe),
                }
            }
            (State::Detecting(probe), Some(target)) => {
                self.begin(probe.into_session(), target, now_ms, vbus_mv)
            }
            (State::Detected(session, report), Some(QcTarget::Detect)) => {
                State::Detected(session, report)
            }
            (State::Detected(session, _), Some(target)) => {
                self.begin(session, target, now_ms, vbus_mv)
            }
        };
        Ok(match &mut self.state {
            State::Off => Status::Off,
            State::Divider(_)
            | State::LocalDivider(_)
            | State::Entering(_)
            | State::Releasing(_)
            | State::Local(_) => Status::Entering,
            State::Wire(attempt, trigger) => Status::wire(
                trigger.protocol(),
                *attempt,
                single_wire_drive::Status::Entering,
            ),
            State::Failed(failure, _) => Status::Failed(*failure),
            State::Active { check, .. } => check.status(now_ms, vbus_mv),
            State::Resetting {
                target: QcTarget::Steps(_),
                ..
            } => Status::Stepping(Voltage::V5.millivolts()),
            State::Resetting { .. } => Status::Active(Voltage::V5, Some(Outcome::Waiting)),
            State::Stepping { continuous, .. } => Status::Stepping(continuous.set_mv()),
            State::Detecting(probe) => Status::Detecting(probe.stage()),
            State::Detected(_, report) => Status::Detected(*report),
        })
    }

    fn enter_qc(&mut self, now_ms: u64, phase: Option<QcPhase>) -> State {
        if phase.is_some() {
            self.drive.set(Some(Level::Mid), None);
            State::Local(ScanEntry::AwaitShort(now_ms))
        } else {
            State::Entering(self.drive.enter(now_ms))
        }
    }

    /// Ask the charger for `target` in an entered session. A probe needs an
    /// output measurement to start from; without one 5 V is requested and the
    /// next scan tries again.
    fn begin(
        &mut self,
        session: Session,
        target: QcTarget,
        now_ms: u64,
        vbus_mv: Option<u16>,
    ) -> State {
        let voltage = match (target, vbus_mv) {
            (QcTarget::Steps(_), _) => return self.reset(session, target, now_ms),
            (QcTarget::Detect, Some(mv)) => {
                let (probe, action) = Probe::start(session, now_ms, mv);
                self.drive.apply(action);
                return State::Detecting(probe);
            }
            (QcTarget::Detect, None) => Voltage::V5,
            (QcTarget::Volts { voltage, .. }, _) => voltage,
            // SCP, FCP and AFC are dispatched before the QC state machine is
            // entered.
            (
                QcTarget::Recover(_)
                | QcTarget::Scp(_)
                | QcTarget::ScpOutput { .. }
                | QcTarget::Fcp(_)
                | QcTarget::FcpOutput { .. }
                | QcTarget::Afc(_)
                | QcTarget::AfcScan(_)
                | QcTarget::AfcCancel(_)
                | QcTarget::AfcOutput { .. },
                _,
            ) => return State::Off,
        };
        self.drive.levels(session.request(voltage));
        State::Active {
            session,
            target,
            check: FixedCheck::start(now_ms, voltage, vbus_mv),
        }
    }

    /// Request 5 V, then `target` once the charger took it.
    fn reset(&mut self, session: Session, target: QcTarget, now_ms: u64) -> State {
        self.drive.levels(session.request(Voltage::V5));
        State::Resetting {
            session,
            target,
            since_ms: now_ms,
        }
    }
}
