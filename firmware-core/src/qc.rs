//! Quick Charge and legacy-trigger status shared between the trigger driver,
//! protocol identification and the page renderer.

use qc_protocol::detect::{Outcome, Report, Stage};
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
    Failed(Failure),
    /// This voltage is requested; whether the output followed, `None`
    /// without an output measurement to judge from.
    Active(Voltage, Option<Outcome>),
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
