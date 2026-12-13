//! Measured USB data and CC line voltages shared between the firmware ADC
//! task, protocol identification and the page renderer.

/// The four line voltages in mV, scaled by the measured reference
/// ([`REFERENCE_MV`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineVoltages {
    pub dp_mv: u16,
    pub dm_mv: u16,
    pub cc1_mv: u16,
    pub cc2_mv: u16,
}

/// Internal reference in mV. The manual gives about 1100 mV (RM 16.3.2),
/// with no tolerance and no per-chip calibration value. The stock firmware
/// uses 1083 mV, which a multimeter check on one unit matched: D+ and D−
/// driven at 0.55-3.23 V fit a gain-only scale (no offset) of 1083.7 mV,
/// every point then within 5 mV. Other units' references may differ by a
/// few percent.
pub const REFERENCE_MV: u16 = 1083;
