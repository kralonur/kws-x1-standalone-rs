//! Shared application envelope and measured-voltage checks for the
//! single-wire output protocols: SCP, FCP and AFC.

/// Application power-path envelope: 4–30 V input; negotiated current is
/// limited to 5 A, as on the existing PD trigger. Adapter ratings can only
/// narrow this envelope, never expand it.
pub const MIN_MV: u16 = 4_000;
pub const MAX_MV: u16 = 30_000;
pub const MAX_MA: u16 = 5_000;

/// Application VBUS acceptance tolerance, ±5% of the requested voltage.
/// Used for SCP, FCP and AFC outputs and to qualify fixed QC probe results.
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

/// Failed line check. The discriminants are stored in snapshots and scan results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineFault {
    Unreadable = 0,
    DpLow = 1,
    DpHigh = 2,
    DmHigh = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Older snapshots did not distinguish the two entry failures.
    Entry,
    NoShort,
    NoRelease,
    /// Older scans used one reason for all line checks.
    DriveLevel,
    /// No register reply yet.
    Line(LineFault),
    /// A previous register read completed before the lines failed a check.
    LineAfterReply(LineFault),
    Vbus,
    Clock,
    /// The first exchange timed out. Older scans include silent discovery here.
    Silent,
    /// No SCP/FCP discovery ping saw D− high in the response window.
    NoPing,
    /// Discovery succeeded but a fresh opening ping for a register did not.
    RegisterPing,
    /// First exhausted register read, before any communication reset.
    Read {
        register: u8,
        error: single_wire_protocols::Error<core::convert::Infallible>,
    },
    Wire(single_wire_protocols::Error<core::convert::Infallible>),
    Control(single_wire_protocols::control::ControlError<core::convert::Infallible>),
}

impl Failure {
    /// A missed entry or first register read is not a negative register
    /// response. AFC tests a ping sequence rather than reading registers.
    pub fn absent(self, protocol: Protocol) -> bool {
        use single_wire_protocols::Error;
        matches!(
            (protocol, self),
            (Protocol::Scp, Self::Wire(Error::NotScp))
                | (Protocol::Fcp, Self::Wire(Error::NotFcp))
                | (
                    Protocol::Afc,
                    Self::Entry | Self::NoShort | Self::NoRelease | Self::Silent
                )
        )
    }

    /// Only a failed exchange gets an address, not a negative answer.
    /// Zero is reserved for older records and faults outside identification.
    pub fn at_register(self, register: u8) -> Self {
        use single_wire_protocols::Error;
        match self {
            Self::Wire(Error::NotScp | Error::NotFcp | Error::Nack) => self,
            Self::Wire(error) if register != 0 => Self::Read { register, error },
            _ => self,
        }
    }

    /// Flash reserves zero for older scans without a failure reason. Keep
    /// the reason in the low byte, and the optional address above it.
    pub fn saved_code(self) -> u32 {
        let register = match self {
            Self::Read { register, .. } => register,
            _ => 0,
        };
        u32::from(u16::from_be_bytes([register, self.code()])) + 1
    }

    pub fn from_saved_code(word: u16) -> Option<Self> {
        let [register, code] = word.to_be_bytes();
        Some(Self::from_code(code.checked_sub(1)?)?.at_register(register))
    }

    /// A single-wire failure: its kind in the high nibble, details in the
    /// low one. Request errors all read the same on screen.
    pub fn code(self) -> u8 {
        use single_wire_protocols::control::ControlError;
        match self {
            Failure::Entry => 0,
            Failure::DriveLevel => 1,
            // Line faults before (4) or after (5) a register reply.
            Failure::Line(fault) => 0x40 | fault as u8,
            Failure::LineAfterReply(fault) => 0x50 | fault as u8,
            Failure::Vbus => 2,
            Failure::Clock => 3,
            Failure::Silent => 4,
            Failure::NoShort => 5,
            Failure::NoRelease => 6,
            Failure::NoPing => 7,
            Failure::RegisterPing => 8,
            Failure::Wire(error) | Failure::Read { error, .. } => 0x10 | error_code(error),
            Failure::Control(ControlError::Wire(error)) => 0x20 | error_code(error),
            Failure::Control(ControlError::Request(_)) => 0x30,
            Failure::Control(ControlError::Readback) => 0x31,
            Failure::Control(ControlError::Protection) => 0x32,
        }
    }

    /// Decode a snapshot or saved scan failure. Code zero is the old
    /// undifferentiated entry failure.
    pub fn from_code(code: u8) -> Option<Self> {
        use single_wire_protocols::control::{ControlError, RequestError};
        Some(match (code >> 4, code & 0xf) {
            (0, kind) => *[
                Self::Entry,
                Self::DriveLevel,
                Self::Vbus,
                Self::Clock,
                Self::Silent,
                Self::NoShort,
                Self::NoRelease,
                Self::NoPing,
                Self::RegisterPing,
            ]
            .get(usize::from(kind))?,
            (1, error) => Self::Wire(wire_error(error)?),
            (2, error) => Self::Control(ControlError::Wire(wire_error(error)?)),
            (3, 0) => Self::Control(ControlError::Request(RequestError::Range)),
            (3, 1) => Self::Control(ControlError::Readback),
            (3, 2) => Self::Control(ControlError::Protection),
            (4, fault) => Self::Line(line_fault(fault)?),
            (5, fault) => Self::LineAfterReply(line_fault(fault)?),
            _ => return None,
        })
    }
}

fn line_fault(code: u8) -> Option<LineFault> {
    [
        LineFault::Unreadable,
        LineFault::DpLow,
        LineFault::DpHigh,
        LineFault::DmHigh,
    ]
    .get(usize::from(code))
    .copied()
}

fn error_code(error: single_wire_protocols::Error<core::convert::Infallible>) -> u8 {
    use single_wire_protocols::Error;
    match error {
        Error::Transport(never) => match never {},
        Error::Timing => 0,
        Error::Timeout => 1,
        Error::Framing => 2,
        Error::Parity => 3,
        Error::Crc => 4,
        Error::Nack => 5,
        Error::Ack => 6,
        Error::NotScp => 7,
        Error::NotFcp => 8,
        Error::ReplyPingTimeout => 9,
        Error::DataTimeout => 10,
        Error::FinalPingTimeout => 11,
        Error::SlowSample => 12,
        Error::LateSample => 13,
        Error::LongSync => 14,
        Error::LongPulse => 15,
    }
}

fn wire_error(code: u8) -> Option<single_wire_protocols::Error<core::convert::Infallible>> {
    use single_wire_protocols::Error;
    [
        Error::Timing,
        Error::Timeout,
        Error::Framing,
        Error::Parity,
        Error::Crc,
        Error::Nack,
        Error::Ack,
        Error::NotScp,
        Error::NotFcp,
        Error::ReplyPingTimeout,
        Error::DataTimeout,
        Error::FinalPingTimeout,
        Error::SlowSample,
        Error::LateSample,
        Error::LongSync,
        Error::LongPulse,
    ]
    .get(usize::from(code))
    .copied()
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
