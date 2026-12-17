//! Controller configuration observations; reads only, no recovery writes.
use embedded_hal_async::i2c::I2c;
use fusb302_driver::{Address, Fusb302};

pub use fusb302_driver::{SNAPSHOT_REGISTERS as REGISTERS, SnapshotError as Failure};

/// Seven-bit address of the default FUSB302B variant (DS Table 15).
pub const ADDRESS: u8 = Address::B as u8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub values: [u8; REGISTERS.len()],
}

/// Sequential observations, not an atomic PHY-state snapshot. Fail closed on
/// first bus error, without retries, writes of register values or RX draining
/// (DS Figure 15 and Table 16).
pub async fn snapshot<B: I2c>(bus: &mut B) -> Result<Snapshot, Failure<B::Error>> {
    Fusb302::new(bus, Address::B)
        .snapshot_by_register()
        .await
        .map(|values| Snapshot { values })
}
