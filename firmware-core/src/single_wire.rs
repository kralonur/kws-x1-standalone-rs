//! Shared application envelope and measured-voltage checks for the
//! single-wire output protocols: SCP, FCP and AFC.

/// Application power-path envelope: 4–30 V input; negotiated current is
/// limited to 5 A, as on the existing PD trigger. Adapter ratings can only
/// narrow this envelope, never expand it.
pub const MIN_MV: u16 = 4_000;
pub const MAX_MV: u16 = 30_000;
pub const MAX_MA: u16 = 5_000;

/// Application VBUS acceptance tolerance, ±5% of the requested voltage.
/// Unlike QC's halfway heuristic, an SCP, FCP or AFC output must reach its
/// setpoint.
const VBUS_TOLERANCE_PERCENT: u32 = 5;

pub fn followed(mv: u16, vbus_mv: u16) -> bool {
    u32::from(vbus_mv.abs_diff(mv)) * 100 <= u32::from(mv) * VBUS_TOLERANCE_PERCENT
        && vbus_mv <= MAX_MV
}

/// VBUS window in mV that counts as the default 5 V output: vSafe5V's
/// 5.5 V maximum (USB PD Table 4.9), with the minimum widened to 4.5 V for cable
/// drop. Application policy: read-only detection must never raise VBUS, and
/// adapter evidence is only shown at this output.
pub const DEFAULT_VBUS_MV: core::ops::RangeInclusive<u16> = 4_500..=5_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Entry,
    DriveLevel,
    Vbus,
    Clock,
    /// No answer to the first exchange, after its retries.
    Silent,
    Wire(single_wire_protocols::Error<core::convert::Infallible>),
    Control(single_wire_protocols::control::ControlError<core::convert::Infallible>),
}

impl Failure {
    /// The adapter showed it lacks the protocol: no BC1.2 short or no
    /// reaction to the entry handshake, no answer at all, a type that is not
    /// programmable or no FCP voltages. Other failures leave support
    /// undetermined.
    pub fn absent(self) -> bool {
        matches!(
            self,
            Self::Entry
                | Self::Silent
                | Self::Wire(
                    single_wire_protocols::Error::NotScp | single_wire_protocols::Error::NotFcp
                )
        )
    }
}

/// The single-wire protocol a trigger runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Scp,
    Fcp,
    Afc,
}

/// The adapter a protocol's detection found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    Scp(single_wire_protocols::scp::Adapter),
    Fcp(single_wire_protocols::fcp::Adapter),
    Afc(single_wire_protocols::afc::Adapter),
}

/// An output a protocol's session requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Scp(single_wire_protocols::scp::control::Output),
    Fcp(single_wire_protocols::fcp::Output),
    Afc(single_wire_protocols::afc::Voltage),
}

impl Output {
    pub const fn millivolts(self) -> u16 {
        match self {
            Self::Scp(output) => output.millivolts(),
            Self::Fcp(output) => output.millivolts(),
            Self::Afc(voltage) => voltage.millivolts(),
        }
    }

    /// The current limit in mA, which only SCP sets.
    pub const fn milliamps(self) -> Option<u16> {
        match self {
            Self::Scp(output) => Some(output.milliamps()),
            Self::Fcp(_) | Self::Afc(_) => None,
        }
    }
}

/// A trigger's progress: the adapter detection found and the output
/// requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Entering,
    Reading,
    Detected(Adapter),
    Output {
        output: Output,
        applied: bool,
    },
    Stopping,
    Stopped,
    Failed(Failure),
    /// AFC's voltage checks ended and the data lines were released.
    AfcScanned(crate::afc::ScanReport),
}
