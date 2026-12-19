//! Quick Charge and legacy-trigger status shared between the trigger driver,
//! protocol identification and the page renderer.

use qc_protocol::detect::{Follow, Outcome, Report, Stage};
use qc_protocol::qc2::{Failure, Voltage};

use crate::single_wire;

/// What the Quick Charge / legacy line trigger is doing, for the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// D+ and D− undriven.
    #[default]
    Off,
    /// D+ held at 0.6 V, waiting for the charger to release D−.
    Entering,
    /// Full scan only: lines released, seconds left before another handshake.
    RetryIn(u8),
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
                let outcome = check.poll(now_ms, mv);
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
