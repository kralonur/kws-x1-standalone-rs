//! Shared host and WebAssembly engine for reading meter charging logs and
//! redrawing page snapshots using the firmware's own rendering code.

use std::sync::atomic::AtomicU32;

/// The firmware's page code, compiled on host/WASM with non-hardware stand-ins.
#[path = "../../firmware/src"]
#[allow(dead_code, unused_imports, clippy::new_without_default)]
pub mod firmware {
    pub mod pd;
    pub mod protocol;
    pub mod render;
    pub mod ui;
}

#[allow(unused_imports)]
use firmware::{pd, render, ui};

/// Stand-ins for firmware modules named by `firmware/src/ui.rs` and
/// `firmware/src/render.rs`, without hardware peripherals.
pub mod line_adc {
    /// Internal reference in mV, as `firmware/src/line_adc.rs` sets it.
    pub const REFERENCE_MV: u16 = 1083;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct LineVoltages {
        pub dp_mv: u16,
        pub dm_mv: u16,
        pub cc1_mv: u16,
        pub cc2_mv: u16,
    }
}

#[path = "../../firmware/src/single_wire_drive/status.rs"]
#[allow(dead_code)]
pub mod single_wire_drive;

pub mod qc_drive {
    use qc_protocol::detect::{Outcome, Report, Stage};
    use qc_protocol::qc2::{Failure, Voltage};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        #[default]
        Off,
        Entering,
        Failed(Failure),
        Active(Voltage, Option<Outcome>),
        Stepping(u16),
        Detecting(Stage),
        Detected(Report),
        Scp(u8, crate::single_wire_drive::Status),
        Fcp(u8, crate::single_wire_drive::Status),
        Afc(u8, crate::single_wire_drive::Status),
    }
}

pub mod energy_store {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        Ready,
        Occupied,
        SaveFailed,
    }
}

pub mod settings_store {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        #[default]
        Saved,
        NoSpace,
        WriteFailed,
    }
}

/// Timing peak globals read by `firmware/src/render.rs`.
pub static FRAME_MS: AtomicU32 = AtomicU32::new(0);
pub static BUTTON_GAP_MS: AtomicU32 = AtomicU32::new(0);

pub mod redraw;
pub mod storage;
