//! SCP, FCP and AFC detection and output status, also used by the host
//! renderer.

use core::ops::RangeInclusive;

/// VBUS window in mV that counts as the default 5 V output: vSafe5V's
/// 5.5 V maximum (USB PD), with the minimum widened to 4.5 V for cable
/// drop. Application policy: read-only detection must never raise VBUS, and
/// adapter evidence is only shown at this output.
pub const DEFAULT_VBUS_MV: RangeInclusive<u16> = 4_500..=5_500;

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
    AfcScanned(firmware_core::afc::ScanReport),
}
