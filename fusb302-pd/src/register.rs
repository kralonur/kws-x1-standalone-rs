//! Session-specific combinations of FUSB302B registers (DS Table 16).
pub use fusb302_driver::register::{FIFOS, RESET, interrupt, interruptb, status0};
use fusb302_driver::register::{Interrupt, Readable};

pub const MEASURE: u8 = Readable::Measure as u8;
pub const STATUS0: u8 = Readable::Status0 as u8;
pub const STATUS1: u8 = Readable::Status1 as u8;

/// The read-clear interrupt registers, in the order they are acknowledged.
pub const INTERRUPTS: [Interrupt; 3] = [Interrupt::A, Interrupt::B, Interrupt::Main];

/// DS Table 18.
pub mod switches0 {
    use fusb302_driver::cc::{Cc, Termination};
    pub const PDWN1: u8 = Termination::Rd.bits(Cc::Cc1);
    pub const PDWN2: u8 = Termination::Rd.bits(Cc::Cc2);
    pub const MEAS_CC1: u8 = Cc::Cc1.measurement_bit();
    pub const MEAS_CC2: u8 = Cc::Cc2.measurement_bit();
    /// VCONN current on CC2.
    pub const VCONN_CC2: u8 = Cc::Cc2.vconn_bit();
}

/// DS Table 38.
pub mod status1 {
    pub use fusb302_driver::register::status1::*;
    /// FIFO and fault bits without the last packet's address flags.
    pub const FIFOS_AND_FAULTS: u8 = RX_EMPTY | RX_FULL | TX_EMPTY | TX_FULL | OVRTEMP | OCP;
    /// Both FIFOs empty and no fault, under [`FIFOS_AND_FAULTS`]; also the
    /// register's reset value.
    pub const IDLE: u8 = RX_EMPTY | TX_EMPTY;
}

/// DS Table 35.
pub mod interrupta {
    pub use fusb302_driver::register::interrupta::*;
    /// No transmission or toggle is permitted during passive capture.
    pub const TX_OR_TOGGLE: u8 = I_TXSENT | I_HARDSENT | I_RETRYFAIL | I_SOFTFAIL | I_TOGDONE;
}
