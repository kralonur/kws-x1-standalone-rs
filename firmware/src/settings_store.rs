//! Saved settings: 8-byte records appended to one claimed sector of the
//! original settings area through `crate::flash` (never erased). The newest
//! valid record wins; a full sector moves to the next blank one. The
//! calibration and SCP ratings have a record per field; FCP, AFC and timer
//! mode have one each. A newly claimed sector starts with all of them, so it
//! never depends on older ones. Older builds skip records they do not know.

use firmware_core::calibration::{FIELDS, Found};
use firmware_core::settings::{
    AfcFindings, FcpFindings, NextBoot, ScpFindings, Settings, TimerMode,
};
use single_wire_protocols::scp::Capabilities;

use crate::flash::{BLANK, ENERGY_SECTORS, SECTOR, SECTORS, blank, read, write};

/// First word of a sector claimed for settings ("KWST"). The diagnostic log
/// claims its own sectors with a different word and never takes this one.
const CLAIM: u32 = 0x4b57_5354;
/// Record: the encoded settings word, then its complement.
const RECORD: usize = 8;
/// First record, after the claim word, keeping records 8-byte aligned.
const FIRST: usize = 8;
/// Fills a sector too short for the next records: a word whose check is
/// not its complement, which every scan, older builds' too, skips.
const FILLER: u32 = 0;
/// SCP rating record: tag in bits 31..24, field index in 23..16, and
/// the reported u16 value in 15..0 (zero for an absent optional rating).
const SCP_TAG: u32 = 0x53;
/// A reserved field index invalidates the rating group.
const SCP_CLEAR: usize = 0xff;
/// Four range bounds, two steps, and rated power.
const SCP_FIELDS: usize = 7;

pub use firmware_core::settings::SaveStatus as Status;

/// Single-word records written for `Settings`, in write order: the settings
/// word, each calibration field, FCP findings, AFC findings, and timer mode.
const SINGLES: usize = 4 + FIELDS;

/// Encode every single-word record for `settings` in write order.
fn single_records(settings: Settings) -> [u32; SINGLES] {
    let mut records = [0; SINGLES];
    records[0] = settings.encode();
    records[1..=FIELDS].copy_from_slice(&settings.calibration.records());
    records[1 + FIELDS] = FcpFindings::record(settings.fcp_findings);
    records[2 + FIELDS] = AfcFindings::record(settings.afc_findings);
    records[3 + FIELDS] = TimerMode::record(settings.timer_mode);
    records
}

/// Where the next record goes, and what was last attempted versus verified.
pub struct Store {
    /// Sector base and the next free record, `None` when no claimed sector has room.
    next: Option<(usize, usize)>,
    attempted: Settings,
    /// Last verified single-word records on flash, matching [`single_records`].
    saved_records: [u32; SINGLES],
    saved_scp_ratings: Option<Capabilities>,
    status: Status,
}

/// The newest settings word and its companion records.
#[derive(Clone, Copy, Default)]
struct Records {
    settings: Option<Settings>,
    calibration: Found,
    scp_ratings: Option<Capabilities>,
    fcp: Option<Option<FcpFindings>>,
    afc: Option<Option<AfcFindings>>,
    timer: Option<TimerMode>,
}

/// Read a claimed sector's valid records into `found`, later ones winning,
/// and return its first free record.
fn scan(base: usize, found: &mut Records) -> Option<usize> {
    let mut slot = base + FIRST;
    let mut ratings = [0; SCP_FIELDS];
    let mut next_rating = 0;
    while slot + RECORD <= base + SECTOR {
        let (word, check) = (read(slot), read(slot + 4));
        if word == BLANK && check == BLANK {
            return Some(slot);
        }
        if word >> 24 == SCP_TAG {
            let field = (word >> 16 & 0xff) as usize;
            if field == 0 || field == SCP_CLEAR {
                found.scp_ratings = None;
                next_rating = 0;
            }
            // Only a complete, consecutive group can supply ratings.
            if check == !word && field == next_rating && field < SCP_FIELDS {
                ratings[field] = word as u16;
                next_rating += 1;
                if next_rating == SCP_FIELDS {
                    let [min_mv, max_mv, min_ma, max_ma, vstep, istep, power] = ratings;
                    found.scp_ratings = Some(Capabilities {
                        min_mv,
                        max_mv,
                        min_ma,
                        max_ma,
                        vstep_mv: (vstep != 0).then_some(vstep),
                        istep_ma: (istep != 0).then_some(istep),
                        max_power_dw: (power != 0).then_some(power),
                    });
                }
            } else {
                next_rating = 0;
            }
        } else {
            next_rating = 0;
            // A record interrupted mid-write fails the check and is skipped.
            if check == !word && !found.calibration.read(word) {
                if let Some(fcp) = FcpFindings::read(word) {
                    found.fcp = Some(fcp);
                } else if let Some(afc) = AfcFindings::read(word) {
                    found.afc = Some(afc);
                } else if let Some(timer) = TimerMode::read(word) {
                    found.timer = Some(timer);
                } else if let Some(settings) = Settings::decode(word) {
                    if settings.scp_findings != Some(ScpFindings::Confirmed) {
                        found.scp_ratings = None;
                    }
                    found.settings = Some(settings);
                }
            }
        }
        slot += RECORD;
    }
    None
}

/// Settings sectors are claimed from the opposite end of `SECTORS` to the
/// diagnostic log.
fn candidates() -> impl Iterator<Item = usize> {
    SECTORS.iter().rev().copied()
}

/// Only claim sectors after the newest claim in boot scan order. An earlier
/// blank sector would be shadowed by the records that follow it.
fn next_sector() -> Option<usize> {
    let end = SECTORS
        .iter()
        .position(|&base| read(base) == CLAIM)
        .unwrap_or(SECTORS.len());
    SECTORS[..end]
        .iter()
        .rev()
        .copied()
        .filter(|base| !ENERGY_SECTORS.contains(base))
        .find(|&base| blank(base))
}

impl Store {
    /// Find the saved settings. Sectors are claimed in `candidates` order, so
    /// reading them in that order leaves the newest records, and only the last
    /// claimed sector may accept new appends; an older sector left with blank
    /// slots after a failed rollover or torn claim must never receive writes
    /// that a newer sector would shadow on the next boot.
    pub fn open() -> (Self, Option<Settings>) {
        let mut next = None;
        let mut found = Records::default();
        for base in candidates().filter(|&base| read(base) == CLAIM) {
            next = scan(base, &mut found).map(|slot| (base, slot));
        }
        let loaded = (found.settings.is_some()
            || found.calibration.any()
            || found.fcp.is_some()
            || found.afc.is_some()
            || found.timer.is_some())
        .then(|| Settings {
            calibration: found.calibration.calibration(),
            scp_ratings: found.scp_ratings,
            fcp_findings: found.fcp.flatten(),
            afc_findings: found.afc.flatten(),
            timer_mode: found.timer.unwrap_or_default(),
            ..found.settings.unwrap_or_default()
        });
        let attempted = loaded.unwrap_or_default();
        let store = Self {
            next,
            attempted,
            saved_records: single_records(attempted),
            saved_scp_ratings: attempted.scp_ratings,
            status: Status::Saved,
        };
        (store, loaded)
    }

    /// A silent request left by older firmware cannot be consumed on a full
    /// journal. Start normally without discarding any user settings. Keep the
    /// actual record in the store so the failed clear remains visible.
    pub fn open_for_boot() -> (Self, Settings) {
        let (store, saved) = Self::open();
        let mut settings = saved.unwrap_or_default();
        if settings.next_boot.silent() && !store.has_space(1) {
            settings.set_next_boot(NextBoot::Normal, None);
        }
        (store, settings)
    }

    fn has_space(&self, records: usize) -> bool {
        self.next
            .is_some_and(|(base, slot)| slot + RECORD * records <= base + SECTOR)
            || next_sector().is_some()
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// Save the recording switch without committing settings still being edited.
    pub fn save_log_enabled(&mut self, enabled: bool) {
        self.save(Settings {
            log_enabled: enabled,
            ..self.attempted
        });
    }

    /// Append changed records. Polling the same settings never retries a
    /// failure, but the next change retries any uncommitted records.
    pub fn save(&mut self, settings: Settings) -> bool {
        if settings == self.attempted {
            return self.status == Status::Saved;
        }
        let singles = single_records(settings);
        let mut all = [0; SINGLES + SCP_FIELDS];
        let mut all_count = 0;
        let mut changed = [0; SINGLES + SCP_FIELDS];
        let mut changed_count = 0;
        let mut push = |entry: u32, dirty: bool| {
            all[all_count] = entry;
            all_count += 1;
            if dirty {
                changed[changed_count] = entry;
                changed_count += 1;
            }
        };
        for (index, &record) in singles.iter().enumerate() {
            push(record, record != self.saved_records[index]);
        }
        let word_clears_scp = singles[0] != self.saved_records[0]
            && settings.scp_findings != Some(ScpFindings::Confirmed);
        let scp_dirty = settings.scp_ratings != self.saved_scp_ratings
            || (word_clears_scp && settings.scp_ratings.is_some());
        if let Some(cap) = settings.scp_ratings {
            let ratings = [
                cap.min_mv,
                cap.max_mv,
                cap.min_ma,
                cap.max_ma,
                cap.vstep_mv.unwrap_or(0),
                cap.istep_ma.unwrap_or(0),
                cap.max_power_dw.unwrap_or(0),
            ];
            for (field, value) in ratings.into_iter().enumerate() {
                push(
                    SCP_TAG << 24 | (field as u32) << 16 | u32::from(value),
                    scp_dirty,
                );
            }
        } else {
            push(SCP_TAG << 24 | (SCP_CLEAR as u32) << 16, scp_dirty);
        }
        let all = &all[..all_count];
        let changed = &changed[..changed_count];
        self.attempted = settings;
        // Reserve a settings record to leave silent mode, even if the
        // requested mode already matches a stale record on flash.
        if settings.next_boot.silent() && !self.has_space(changed.len() + 1) {
            self.status = Status::NoSpace;
            return false;
        }
        if changed.is_empty() {
            self.status = Status::Saved;
            return true;
        }
        self.status = Status::NoSpace;
        let (base, mut slot, entries) = match self.next {
            Some((base, slot)) if slot + RECORD * changed.len() <= base + SECTOR => {
                (base, slot, changed)
            }
            // A new sector starts with everything.
            next => {
                // Fill leftover slots before claiming a new sector so older
                // builds (which stop at the first claimed sector with space)
                // also append to the newest sector.
                if let Some((base, mut slot)) = next {
                    while slot + RECORD <= base + SECTOR {
                        write(base, slot, &[FILLER, FILLER]);
                        slot += RECORD;
                    }
                    self.next = None;
                }
                let claimed = next_sector().and_then(|base| {
                    self.status = Status::WriteFailed;
                    write(base, base, &[CLAIM]).then_some(base)
                });
                let Some(base) = claimed else {
                    self.next = None;
                    return false;
                };
                (base, base + FIRST, all)
            }
        };
        for &record in entries {
            if !write(base, slot, &[record, !record]) {
                // Even a failed write may have committed both words. Use the
                // boot reader for complete, torn and blank records alike.
                // Keep the failed attempt sticky until settings change.
                *self = Self::open().0;
                self.attempted = settings;
                self.status = Status::WriteFailed;
                return false;
            }
            slot += RECORD;
        }
        self.saved_records = singles;
        self.saved_scp_ratings = settings.scp_ratings;
        self.status = Status::Saved;
        self.next = (slot + RECORD <= base + SECTOR).then_some((base, slot));
        true
    }
}
