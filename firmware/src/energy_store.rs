//! Hardware adapter for the portable two-sector energy journal.

use firmware_core::energy_store::{SECTOR_BYTES, Storage};

use crate::flash::{self, ENERGY_SECTORS};

const _: () = assert!(SECTOR_BYTES == flash::SECTOR);

pub use firmware_core::energy_store::Status;

pub struct Flash;
pub type Store = firmware_core::energy_store::Store<Flash>;

/// Called at boot, before I2C, display DMA or protocol tasks are active, and
/// from the meter task where it may erase. `keep_totals` is whether energy
/// memory is on: only then the stock firmware's counter makes way.
#[inline(never)]
pub fn open(keep_totals: bool) -> (Option<Store>, Status) {
    use firmware_core::energy_store::{Preparation, prepare};
    let mut flash = Flash;
    match prepare(&mut flash, keep_totals) {
        Preparation::Ready => {
            let store = Store::open(flash);
            let status = if store.is_some() {
                Status::Ready
            } else {
                Status::Occupied
            };
            (store, status)
        }
        Preparation::Occupied => (None, Status::Occupied),
        Preparation::WriteFailed => (None, Status::SaveFailed),
    }
}

impl Storage for Flash {
    fn is_legacy_log(&self, sector: usize) -> bool {
        flash::read(ENERGY_SECTORS[sector]) == flash::LOG_CLAIM
    }

    fn read(&self, sector: usize, offset: usize) -> u32 {
        flash::read(ENERGY_SECTORS[sector] + offset)
    }

    fn write(&mut self, sector: usize, offset: usize, words: &[u32]) -> bool {
        let base = ENERGY_SECTORS[sector];
        flash::write(base, base + offset, words)
    }

    fn erase(&mut self, sector: usize) -> bool {
        let base = ENERGY_SECTORS[sector];
        // Journal preparation and rotation retain ownership and the newest
        // checkpoint. At runtime meter_task owns I2C and has finished panel DMA.
        flash::erase_journal_sector(base)
    }
}
