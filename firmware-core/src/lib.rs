//! Board policy and pure input, display and image logic for the firmware.
//! Hardware ownership stays in the application; protocol implementations are
//! supplied by the pinned dependencies and the local controller adapter.
#![no_std]

pub mod afc;
pub mod buttons;
pub mod cable_summary;
pub mod calibration;
pub mod charger_scan;
pub mod charging_log;
#[cfg(not(feature = "charging-logs"))]
pub mod csv_lite;
pub mod dcp;
#[cfg(not(feature = "charging-logs"))]
pub mod dips;
pub mod energy;
pub mod energy_store;
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
pub mod lab;
/// Application base address in flash (`0x10000`), where the bootloader enters it.
pub const APP_BASE: u32 = 0x10000;
pub mod latch;
pub mod lines;
pub mod panel;
pub mod pd_commands;
pub mod power_history;
pub mod qc;
pub mod ripple;
pub mod scp;
pub mod selective_log;
pub mod settings;
pub mod single_wire;
pub mod snapshot;
pub mod spectrum;
pub mod stack;
pub mod temperature;
// Compatibility paths for the firmware; implementations live in the shared
// crate, plus the FUSB302 FIFO and STATUS0 adapters for `pd_rx`/`pd_sniff`.
pub use fusb302_pd::{pd_rx, pd_sniff};
pub use pd_protocol::{pd_cable, pd_cable_details, pd_cable_modes, pd_partner, pd_svids};
pub mod pd_spr;
