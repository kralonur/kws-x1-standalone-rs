//! Quick Charge and legacy-trigger status shared between the trigger driver,
//! protocol identification and the page renderer.

use qc_protocol::detect::{self, Action, Follow, Outcome, Report, Stage};
use qc_protocol::qc2::{Failure, Handshake, Progress, REQUEST_SETTLE_MS, Session, Voltage};

use crate::{dcp, lines::LineVoltages, single_wire};

/// What the Quick Charge / legacy line trigger is doing, for the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// D+ and D− undriven.
    #[default]
    Off,
    /// Preparing a divider port or holding D+ at 0.6 V until D− is released.
    Entering,
    /// Shown instead of the handshake while the source may still be retrying PD.
    NotReady {
        /// Which of the up to [`crate::charger_scan::SILENT_STARTS`] tries this is, 0 if
        /// not counted.
        number: u8,
        /// OK skips the scan's legacy tests.
        skip: bool,
    },
    Failed(Failure),
    /// Fixed request and its transition evidence, if available.
    Active(Voltage, Option<Outcome>),
    /// VBUS matches, but there was no observable transition to confirm.
    AtTarget(Voltage),
    /// Quick Charge 3.0 continuous mode; the output the steps sent so far
    /// set, in mV.
    Stepping(u16),
    Detecting(Stage),
    /// The probe's findings; 5 V is requested again.
    Detected(Report),
    Scp(u8, single_wire::Status),
    Fcp(u8, single_wire::Status),
    Afc(u8, single_wire::Status),
}

/// Maximum age in ms of the oldest sample in a VBUS reading. The INA226
/// updates after 64 bus/shunt pairs; allow the current group and the next
/// at 1.21 ms per conversion (INA electrical characteristics, CT = 100).
const AVERAGE_LAG_MS: u64 = 310;
/// Supply transition budget in ms used by the protocol probe (USB PD
/// Table 7.10, SPR maximum). QC does not publish a corresponding bound.
const PS_TRANSITION_MS: u64 = 550;
/// Wait for the request filter, supply transition and a fresh average, in ms.
const FIXED_WAIT_MS: u64 = REQUEST_SETTLE_MS + PS_TRANSITION_MS + AVERAGE_LAG_MS;

/// BC1.2 VDP_SRC in mV (USB Battery Charging 1.2, Table 5-2).
pub const VDP_SRC_MV: core::ops::RangeInclusive<u16> = 500..=700;

/// Local scan budget for an automatic port to present the BC1.2 short, in ms.
/// Allow one maximum CHY100 TGLITCH(BC)DONE interval for the switch. This is
/// an application timeout, not time credited toward the handshake.
const SHORT_WAIT_MS: u64 = 1_500;

/// In a local full scan, first verify that undriven D− follows the 0.6 V
/// drive, then qualify entry at 5 V before and after the checkpoint save.
pub enum ScanEntry {
    AwaitShort(u64),
    ConfirmShort(Handshake),
    Entering(Handshake),
    Settling(Session, u64),
    Ready(Session),
}

impl ScanEntry {
    pub fn poll(
        self,
        now_ms: u64,
        lines: Option<LineVoltages>,
        vbus_mv: Option<u16>,
    ) -> Result<Self, Failure> {
        let lines = lines.ok_or(Failure::NotDcp)?;
        if !vbus_mv.is_some_and(|mv| single_wire::DEFAULT_VBUS_MV.contains(&mv))
            || !VDP_SRC_MV.contains(&lines.dp_mv)
        {
            return Err(Failure::NotDcp);
        }
        // A 1.2 V intermediate bias on automatic ports also falls inside
        // the QC comparator's broad "mid" band. It isn't following D+.
        let follows = VDP_SRC_MV.contains(&lines.dm_mv);
        let low = lines.dm_mv < dcp::VDAT_REF_MIN_MV;
        match self {
            Self::AwaitShort(since) if now_ms.saturating_sub(since) > SHORT_WAIT_MS => {
                Err(Failure::NotDcp)
            }
            // Keep the first pair's timestamp but don't checkpoint it:
            // a flash rollover could hide the second sample.
            Self::AwaitShort(_) if follows => Ok(Self::ConfirmShort(Handshake::start(now_ms))),
            Self::AwaitShort(_) => Ok(self),
            Self::ConfirmShort(_) if !follows => Err(Failure::NotDcp),
            Self::ConfirmShort(handshake) | Self::Entering(handshake) if follows || low => {
                match handshake.poll(now_ms, lines.dm_mv) {
                    Progress::Waiting(next) => Ok(Self::Entering(next)),
                    Progress::Ready(session) => Ok(Self::Settling(session, now_ms)),
                    Progress::Failed(reason) => Err(reason),
                }
            }
            // Don't start continuous mode on an average from before release.
            Self::Settling(session, since)
                if low && now_ms.saturating_sub(since) >= AVERAGE_LAG_MS =>
            {
                Ok(Self::Ready(session))
            }
            Self::Settling(..) | Self::Ready(_) if low => Ok(self),
            _ => Err(Failure::NotDcp),
        }
    }
}

/// Qualify the protocol probe's fixed-voltage results for the trigger menu.
/// A partial rise can cross the midpoint without ever reaching the setpoint.
pub struct Probe {
    inner: detect::Probe,
    since_ms: u64,
    before_mv: u16,
    verified: Report,
}

impl Probe {
    pub fn start(session: Session, now_ms: u64, mv: u16) -> (Self, Action) {
        let (inner, action) = detect::Probe::start(session, now_ms, mv);
        let probe = Self {
            inner,
            since_ms: now_ms,
            before_mv: mv,
            verified: Report::default(),
        };
        (probe, action)
    }

    pub fn stage(&self) -> Stage {
        self.inner.stage()
    }

    #[inline(never)]
    pub fn poll(&mut self, now_ms: u64, mv: u16) -> Option<Action> {
        if let Stage::Fixed(voltage) = self.stage() {
            let target = voltage.millivolts();
            let matched = single_wire::followed(target, mv);
            // Polling the inner probe can advance the lines immediately.
            // Don't attribute a delayed average to the next, higher request.
            if !matched && now_ms.saturating_sub(self.since_ms) < FIXED_WAIT_MS {
                return None;
            }
            let raised = matched
                && self.before_mv < target
                && !single_wire::followed(target, self.before_mv);
            match voltage {
                Voltage::V9 => self.verified.v9 = raised,
                Voltage::V12 => self.verified.v12 = raised,
                Voltage::V20 => self.verified.v20 = raised,
                Voltage::V5 => {}
            }
        }
        let mut action = self.inner.poll(now_ms, mv)?;
        self.since_ms = now_ms;
        self.before_mv = mv;
        if let Action::Finish(report) = &mut action {
            report.v9 &= self.verified.v9;
            report.v12 &= self.verified.v12;
            report.v20 &= self.verified.v20;
        }
        Some(action)
    }

    pub fn into_session(self) -> Session {
        self.inner.into_session()
    }
}

/// Only a request starting outside the setpoint tolerance can show a
/// transition. In particular, the probe already returns the output to 5 V.
pub struct FixedCheck {
    voltage: Voltage,
    transition: Option<Follow>,
    decided: Option<Outcome>,
}

impl FixedCheck {
    pub fn start(now_ms: u64, voltage: Voltage, before_mv: Option<u16>) -> Self {
        let target = voltage.millivolts();
        let transition = before_mv
            .filter(|&mv| !single_wire::followed(target, mv))
            .map(|mv| Follow::start(now_ms, mv, target));
        Self {
            voltage,
            transition,
            decided: None,
        }
    }

    pub fn status(&mut self, now_ms: u64, vbus_mv: Option<u16>) -> Status {
        // Keep a transition verdict until the next explicit request. A later
        // change on the bus is not evidence for a timed-out request.
        if let Some(outcome) = self.decided {
            return Status::Active(self.voltage, Some(outcome));
        }
        match (self.transition, vbus_mv) {
            (Some(check), Some(mv)) => {
                // A move is visible immediately, but an unchanged average
                // only rules out movement up to its oldest possible sample.
                let outcome = check.poll(now_ms.saturating_sub(AVERAGE_LAG_MS), mv);
                if outcome != Outcome::Waiting {
                    self.decided = Some(outcome);
                }
                Status::Active(self.voltage, Some(outcome))
            }
            (None, Some(mv)) if single_wire::followed(self.voltage.millivolts(), mv) => {
                Status::AtTarget(self.voltage)
            }
            _ => Status::Active(self.voltage, None),
        }
    }
}

impl Status {
    /// `protocol`'s status for this attempt.
    pub fn wire(protocol: single_wire::Protocol, attempt: u8, status: single_wire::Status) -> Self {
        match protocol {
            single_wire::Protocol::Scp => Self::Scp(attempt, status),
            single_wire::Protocol::Fcp => Self::Fcp(attempt, status),
            single_wire::Protocol::Afc => Self::Afc(attempt, status),
        }
    }
}
