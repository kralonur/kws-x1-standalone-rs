//! INA226 current and bus voltage monitor: registers, start-up configuration
//! and conversions.
//!
//! `INA` is the INA226 data sheet; the README defines the cited revision.

/// Target address with A1 = A0 = GND (INA Table 6-2).
pub const ADDRESS: u8 = 0x40;

/// Register pointers (INA Table 7-1).
pub const CONFIGURATION: u8 = 0x00;
pub const BUS_VOLTAGE: u8 = 0x02;
pub const CURRENT: u8 = 0x04;
pub const CALIBRATION: u8 = 0x05;
pub const MASK_ENABLE: u8 = 0x06;

/// Configuration bit 14: reserved, 1 at power-on; written unchanged (INA Table 7-2).
const CONFIG_RESERVED: u16 = 1 << 14;
/// AVG = 011: 64 averages (INA Table 7-3).
const AVG_64: u16 = 0b011 << 9;
/// VBUSCT = 100: 1.1 ms bus voltage conversion (INA Table 7-4).
const VBUSCT_1100_US: u16 = 0b100 << 6;
/// VSHCT = 100: 1.1 ms shunt voltage conversion (INA Table 7-5).
const VSHCT_1100_US: u16 = 0b100 << 3;
/// MODE = 111: shunt and bus, continuous (INA Table 7-6).
const MODE_CONTINUOUS: u16 = 0b111;
/// Mask/Enable CNVR, bit 10: Alert follows Conversion Ready (INA Table 7-12).
const CNVR: u16 = 1 << 10;
/// CAL = 0.00512 / (Current_LSB x R_shunt) (INA Equation 1): 2048 gives a
/// 0.5 mA Current_LSB with a 5 mOhm shunt
/// (`firmware_core::calibration::CURRENT_LSB_UA`).
const CALIBRATION_VALUE: u16 = 2048;

/// Wait after a line release before relying on a fresh VBUS average, in ms.
/// Allow the current conversion group to finish and a full one to follow:
/// two periods of 64 × (1.1 ms bus + 1.1 ms shunt), rounded up.
pub const DEFAULT_SETTLE_MS: u64 = 300;

/// Continuous shunt and bus conversions of 1.1 ms each, one sample per result.
const CONFIG_SINGLE: u16 = CONFIG_RESERVED | VBUSCT_1100_US | VSHCT_1100_US | MODE_CONTINUOUS;
/// The working configuration: each result averages 64 conversions (about
/// 141 ms). Startup writes it once the panel is up (or, in the log export,
/// right away), after `INIT`'s single samples gave a first reading in about
/// 2.2 ms; the result registers keep that reading until the first average.
pub const AVERAGED: u16 = CONFIG_SINGLE | AVG_64;

/// Start-up writes, in order: configuration, alert source, then calibration.
pub const INIT: [(u8, u16); 3] = [
    (CONFIGURATION, CONFIG_SINGLE),
    (MASK_ENABLE, CNVR),
    (CALIBRATION, CALIBRATION_VALUE),
];

/// Bus Voltage register to millivolts, uncalibrated: fixed 1.25 mV LSB
/// (INA Table 7-8). Shown readings go through the calibration instead.
pub fn bus_millivolts(raw: u16) -> u32 {
    firmware_core::calibration::Calibration::default().millivolts(raw)
}
