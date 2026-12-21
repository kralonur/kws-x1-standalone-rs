//! Shared host and WebAssembly engine for reading meter charging logs and
//! redrawing page snapshots using the firmware's own rendering code.

use std::sync::atomic::AtomicU32;

/// The firmware's page code, compiled on host/WASM with shared `firmware_core`
/// domain types and the shared `meter_ui` renderer crate.
#[path = "../../firmware/src"]
#[allow(dead_code, unused_imports, clippy::new_without_default)]
pub mod firmware {
    pub use meter_ui as ui;
    pub mod pd;
    pub mod protocol;
    pub mod render;
}

#[allow(unused_imports)]
use firmware::{pd, render, ui};

// Shared domain modules expected at the crate root by `firmware/src/{pd,protocol,render}.rs`.
pub use firmware_core::energy_store;
pub use firmware_core::lines as line_adc;
pub use firmware_core::qc as qc_drive;
pub use firmware_core::single_wire as single_wire_drive;

pub mod settings_store {
    pub use firmware_core::settings::SaveStatus as Status;
}

// The viewer must continue to support snapshots from full firmware.
const CHARGING_LOGS: bool = true;

/// Timing peak globals read by `firmware/src/render.rs`.
pub static FRAME_MS: AtomicU32 = AtomicU32::new(0);
pub static BUTTON_GAP_MS: AtomicU32 = AtomicU32::new(0);

pub mod redraw;
pub mod storage;
