//! Append changed 8-byte records. When full, commit a self-contained copy
//! in a second sector before reusing the old one. Legacy sectors have no
//! generation: keep their scan order until a pair is established.

use firmware_core::calibration::{FIELDS, Found};
use firmware_core::scp::{load_step, save_step};
use firmware_core::settings::{
    AfcFindings, FcpFindings, NextBoot, ScpFindings, ScreenTimeout, Settings, TimerMode,
};
use firmware_core::single_wire::Failure;
use single_wire_protocols::scp::Capabilities;

use crate::flash::{
    BLANK, ENERGY_SECTORS, LOG_CLAIM, RECLAIM_LOG, SECTOR, SECTORS, blank, erase_journal_sector,
    read, write,
};

/// First word of a sector claimed for settings ("KWST"). The diagnostic log
/// claims its own sectors with a different word and never takes this one.
const CLAIM: u32 = 0x4b57_5354;
/// Record: the encoded settings word, then its complement.
const RECORD: usize = 8;
/// First record, after the claim and seal, keeping records 8-byte aligned.
const FIRST: usize = 8;
/// The formerly unused second header word holds a 16-bit seal and its
/// complement. High byte: format tag plus the partner's SECTORS index;
/// low byte: generation. Zero reserves a migration destination while the
/// legacy scan still supplies the settings. Committed copies cycle 1..=255.
const SEAL_TAG: u8 = 0xa0;
const SEAL_OFFSET: usize = 4;
/// SCP rating record: tag in bits 31..24, field index in 23..16, and
/// the u16 rating in 15..0 (tagged step reply, zero for unknown).
const SCP_TAG: u32 = 0x53;
/// A reserved field index invalidates the rating group. Bits 15..8 hold
/// the register if known; the low byte is the failure code plus one
/// (zero for an ordinary clear).
const SCP_CLEAR: usize = 0xff;
/// Four range bounds, two steps, and rated power.
const SCP_FIELDS: usize = 7;

pub use firmware_core::settings::SaveStatus as Status;

/// Single-word records written for `Settings`, in write order: the settings
/// word, each calibration field, FCP findings, AFC findings, timer mode and
/// screen timeout.
const SINGLES: usize = 5 + FIELDS;

/// Encode every single-word record for `settings` in write order.
fn single_records(settings: Settings) -> [u32; SINGLES] {
    let mut records = [0; SINGLES];
    records[0] = settings.encode();
    records[1..=FIELDS].copy_from_slice(&settings.calibration.records());
    records[1 + FIELDS] = FcpFindings::record(settings.fcp_findings);
    records[2 + FIELDS] = AfcFindings::record(settings.afc_findings);
    records[3 + FIELDS] = TimerMode::record(settings.timer_mode);
    records[4 + FIELDS] = settings.screen_timeout.record();
    records
}

/// A failed probe has a reason instead of a ratings group.
#[inline(never)]
fn scp_evidence(settings: Settings) -> Option<Result<Capabilities, Failure>> {
    match settings.scp_findings {
        Some(ScpFindings::Failed(error)) => Some(Err(error)),
        _ => settings.scp_ratings.map(Ok),
    }
}

/// Where the next record goes, and what was last attempted versus verified.
pub struct Store {
    /// Sector base and next record (the sector end when full).
    next: Option<(usize, usize)>,
    attempted: Settings,
    /// Last verified single-word records on flash, matching [`single_records`].
    saved_records: [u32; SINGLES],
    saved_scp: Option<Result<Capabilities, Failure>>,
    status: Status,
}

/// The newest settings word and its companion records.
#[derive(Clone, Copy, Default)]
struct Records {
    settings: Option<Settings>,
    calibration: Found,
    scp_ratings: Option<Capabilities>,
    scp_failure: Option<Failure>,
    fcp: Option<Option<FcpFindings>>,
    afc: Option<Option<AfcFindings>>,
    timer: Option<TimerMode>,
    screen_timeout: Option<ScreenTimeout>,
}

impl Records {
    fn complete(self) -> bool {
        self.settings.is_some_and(|s| {
            s.scp_findings != Some(ScpFindings::Confirmed) || self.scp_ratings.is_some()
        }) && self.calibration.complete()
            && self.fcp.is_some()
            && self.afc.is_some()
            && self.timer.is_some()
            && self.screen_timeout.is_some()
    }

    fn loaded(self) -> Option<Settings> {
        (self.settings.is_some()
            || self.calibration.any()
            || self.fcp.is_some()
            || self.afc.is_some()
            || self.timer.is_some()
            || self.screen_timeout.is_some())
        .then(|| Settings {
            calibration: self.calibration.calibration(),
            scp_ratings: self.scp_ratings,
            scp_findings: match (self.settings.and_then(|s| s.scp_findings), self.scp_failure) {
                (Some(ScpFindings::Unverified), Some(error)) => Some(ScpFindings::Failed(error)),
                (findings, _) => findings,
            },
            fcp_findings: self.fcp.flatten(),
            afc_findings: self.afc.flatten(),
            timer_mode: self.timer.unwrap_or_default(),
            screen_timeout: self.screen_timeout.unwrap_or_default(),
            ..self.settings.unwrap_or_default()
        })
    }
}

/// Read a claimed sector's valid records into `found`, later ones winning.
fn scan(base: usize, found: &mut Records) -> usize {
    let mut next = base + FIRST;
    let mut ratings = [0; SCP_FIELDS];
    let mut next_rating = 0;
    for slot in (base + FIRST..base + SECTOR).step_by(RECORD) {
        let (word, check) = (read(slot), read(slot + 4));
        if word == BLANK && check == BLANK {
            next_rating = 0;
            continue;
        }
        // Never append in a hole before a later, possibly stale record.
        next = slot + RECORD;
        if word >> 24 == SCP_TAG {
            let field = (word >> 16 & 0xff) as usize;
            if field == 0 || field == SCP_CLEAR {
                found.scp_ratings = None;
                found.scp_failure = if field == SCP_CLEAR && check == !word {
                    Failure::from_saved_code(word as u16)
                } else {
                    None
                };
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
                        vstep_mv: load_step(vstep),
                        istep_ma: load_step(istep),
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
                } else if let Some(timeout) = ScreenTimeout::read(word) {
                    found.screen_timeout = Some(timeout);
                } else if let Some(settings) = Settings::decode(word) {
                    if settings.scp_findings != Some(ScpFindings::Confirmed) {
                        found.scp_ratings = None;
                    }
                    if settings.scp_findings != Some(ScpFindings::Unverified) {
                        found.scp_failure = None;
                    }
                    found.settings = Some(settings);
                }
            }
        }
    }
    next
}

fn eligible(base: usize) -> bool {
    SECTORS.contains(&base) && !ENERGY_SECTORS.contains(&base)
}

#[derive(Clone, Copy)]
pub struct Pair {
    active: usize,
    pub spare: usize,
    generation: u8,
}

impl Pair {
    fn read(active: usize) -> Option<Self> {
        Self::header(active).filter(|_| read(active) == CLAIM)
    }

    /// Before the first commit, a verified seal can be the only proof
    /// that a partly written destination belongs to this journal.
    fn staged(base: usize) -> bool {
        let claim = read(base);
        claim != CLAIM
            && claim & CLAIM == CLAIM
            && Self::header(base).is_some_and(|pair| pair.generation == 1)
    }

    fn header(active: usize) -> Option<Self> {
        if !eligible(active) {
            return None;
        }
        let word = read(active + SEAL_OFFSET);
        let [generation, tag, check_generation, check_tag] = word.to_le_bytes();
        if generation != !check_generation || tag != !check_tag {
            return None;
        }
        let spare = *SECTORS.get(tag.checked_sub(SEAL_TAG)? as usize)?;
        (spare != active).then_some(Self {
            active,
            spare,
            generation,
        })
    }

    fn seal(self) -> bool {
        let Some(index) = SECTORS.iter().position(|&base| base == self.spare) else {
            return false;
        };
        let tag = SEAL_TAG + index as u8;
        let word = u32::from_le_bytes([self.generation, tag, !self.generation, !tag]);
        write(self.active, self.active + SEAL_OFFSET, &[word])
    }

    fn successor(self) -> u8 {
        self.generation.wrapping_add(1).max(1)
    }

    pub fn newest() -> Option<Self> {
        let first = SECTORS.into_iter().find_map(Self::read)?;
        Some(match Self::read(first.spare) {
            Some(other) if other.spare == first.active && other.generation == first.successor() => {
                other
            }
            _ => first,
        })
    }
}

/// Legacy allocation order, excluding the dedicated energy pair.
fn candidates() -> impl Iterator<Item = usize> {
    SECTORS.into_iter().rev().filter(|&base| eligible(base))
}

/// Old claims were merged in address order, including any that predate
/// the energy reservation. Skip a destination once its reuse is authorized,
/// even if a power cut left part of its old header or records intact.
fn legacy(skip: Option<usize>) -> (Records, Option<(usize, usize)>) {
    let mut found = Records::default();
    let mut next = None;
    for base in SECTORS.into_iter().rev() {
        if Some(base) != skip && read(base) == CLAIM {
            next = Some((base, scan(base, &mut found)));
        }
    }
    (found, next)
}

/// Clearing a silent scan may also clear FCP, AFC and SCP ratings or failure.
/// Leave room for all those records, not just the boot-mode word.
fn clear_slots(settings: Settings) -> usize {
    if !settings.next_boot.silent() && settings.next_boot != NextBoot::LocalProbe {
        return 0;
    }
    1 + usize::from(settings.fcp_findings.is_some())
        + usize::from(settings.afc_findings.is_some())
        + usize::from(scp_evidence(settings).is_some())
}

impl Store {
    pub fn open() -> (Self, Option<Settings>) {
        let (found, next) = match Pair::newest() {
            None => legacy(None),
            Some(pair) if pair.generation == 0 => legacy(Some(pair.spare)),
            Some(pair) => {
                let mut found = Records::default();
                let slot = scan(pair.active, &mut found);
                (found, Some((pair.active, slot)))
            }
        };
        let loaded = found.loaded();
        let attempted = loaded.unwrap_or_default();
        let store = Self {
            next,
            attempted,
            saved_records: single_records(attempted),
            saved_scp: scp_evidence(attempted),
            status: Status::Saved,
        };
        (store, loaded)
    }

    /// A legacy request in the very last slot may already have run many
    /// times. Start normally even if compaction can now persist its clear.
    pub fn open_for_boot() -> (Self, Settings) {
        let (store, saved) = Self::open();
        let mut settings = saved.unwrap_or_default();
        if settings.next_boot.silent() && !store.fits(clear_slots(settings)) {
            settings.set_next_boot(NextBoot::Normal, None);
        }
        (store, settings)
    }

    fn fits(&self, records: usize) -> bool {
        self.next
            .is_some_and(|(base, slot)| eligible(base) && slot + RECORD * records <= base + SECTOR)
    }

    /// Acquire the bus and display only on the slow path. Allow for a
    /// complete ratings group and any reserved probe clear.
    pub fn may_erase(&self, settings: Settings) -> bool {
        let settings = settings.persistent();
        settings != self.attempted && !self.fits(SINGLES + SCP_FIELDS + clear_slots(settings))
    }

    /// Do not discard a sector supplying calibration or other records the
    /// latest legacy claim still depends on.
    fn obsolete(&self, base: usize) -> bool {
        let saved = legacy(Some(base)).0.loaded().unwrap_or_default();
        single_records(saved) == self.saved_records && scp_evidence(saved) == self.saved_scp
    }

    fn pair(&self, active: usize) -> Result<Pair, Status> {
        if let Some(pair) = Pair::newest() {
            return Ok(pair);
        }
        let spare = candidates()
            .find(|&base| Pair::staged(base))
            .or_else(|| candidates().find(|&base| blank(base)))
            .or_else(|| {
                candidates()
                    .find(|&base| base != active && read(base) == CLAIM && self.obsolete(base))
            })
            .or_else(|| candidates().find(|&base| RECLAIM_LOG && read(base) == LOG_CLAIM))
            .ok_or(Status::NoSpace)?;

        // Any surviving legacy claim can hold migration intent, even if
        // the latest header tore or is in the read-only energy pair.
        let owner = candidates().find(|&base| {
            base != spare && read(base) == CLAIM && read(base + SEAL_OFFSET) == BLANK
        });
        let pair = Pair {
            active: owner.unwrap_or(active),
            spare,
            generation: 0,
        };
        if owner.is_some() {
            if !pair.seal() {
                return Err(Status::WriteFailed);
            }
        } else if read(spare) == CLAIM {
            // Without an intent word, a torn erase might expose older
            // records in the spare. The source must override all of them.
            let mut found = Records::default();
            scan(active, &mut found);
            if !found.complete() {
                return Err(Status::NoSpace);
            }
        }
        Ok(pair)
    }

    /// The claim is the commit point. A torn copy has no claim, so neither
    /// generation selection nor a legacy scan can accept partial settings.
    fn rotate(&self, active: usize, records: &[u32]) -> Result<(usize, usize), Status> {
        let pair = self.pair(active)?;
        let base = pair.spare;
        // A predecessor from before the energy reservation is read-only,
        // even when referenced by a valid seal.
        if !eligible(base) {
            return Err(Status::NoSpace);
        }
        if !blank(base) && !erase_journal_sector(base) {
            return Err(Status::WriteFailed);
        }
        // An energy-resident legacy source cannot become our next spare.
        // Reserve another eligible sector if possible; otherwise keep its
        // read-only address and refuse any future erase of it above.
        let spare = if eligible(pair.active) {
            pair.active
        } else {
            candidates()
                .find(|&other| {
                    other != base
                        && (blank(other)
                            || read(other) == CLAIM
                            || (RECLAIM_LOG && read(other) == LOG_CLAIM))
                })
                .unwrap_or(active)
        };
        let next = Pair {
            active: base,
            spare,
            generation: pair.successor(),
        };
        if !next.seal() {
            return Err(Status::WriteFailed);
        }
        let slot = append(base, base + FIRST, records)?;
        if !write(base, base, &[CLAIM]) {
            return Err(Status::WriteFailed);
        }
        Ok((base, slot))
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// Change just the recording switch, without committing edits in progress.
    pub fn with_log_enabled(&self, enabled: bool) -> Settings {
        Settings {
            log_enabled: enabled,
            ..self.attempted
        }
    }

    /// Append changed records. Polling the same settings never retries a
    /// failure, but the next change retries any uncommitted records.
    pub fn save(&mut self, settings: Settings) -> bool {
        let settings = settings.persistent();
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
        let evidence = scp_evidence(settings);
        let scp_dirty =
            evidence != self.saved_scp || (word_clears_scp && settings.scp_ratings.is_some());
        if let Some(Ok(cap)) = evidence {
            let ratings = [
                cap.min_mv,
                cap.max_mv,
                cap.min_ma,
                cap.max_ma,
                save_step(cap.vstep_mv),
                save_step(cap.istep_ma),
                cap.max_power_dw.unwrap_or(0),
            ];
            for (field, value) in ratings.into_iter().enumerate() {
                push(
                    SCP_TAG << 24 | (field as u32) << 16 | u32::from(value),
                    scp_dirty,
                );
            }
        } else {
            let reason = match evidence {
                Some(Err(error)) => error.saved_code(),
                _ => 0,
            };
            push(SCP_TAG << 24 | (SCP_CLEAR as u32) << 16 | reason, scp_dirty);
        }
        let all = &all[..all_count];
        let changed = &changed[..changed_count];
        self.attempted = settings;
        // A pending probe must never consume the slot needed to clear it.
        let reserve = clear_slots(settings);
        let result = match self.next {
            Some((base, slot)) if self.fits(changed.len() + reserve) => {
                append(base, slot, changed).map(|end| (base, end))
            }
            Some((base, _)) => self.rotate(base, all),
            None => candidates()
                .find(|&base| blank(base))
                .ok_or(Status::NoSpace)
                .and_then(|base| {
                    if !write(base, base, &[CLAIM]) {
                        return Err(Status::WriteFailed);
                    }
                    append(base, base + FIRST, all).map(|end| (base, end))
                }),
        };
        match result {
            Ok(next) => self.next = Some(next),
            Err(status) => {
                // An error may arrive after programming the last word.
                if status == Status::WriteFailed {
                    *self = Self::open().0;
                    self.attempted = settings;
                }
                self.status = status;
                return false;
            }
        }
        self.saved_records = singles;
        self.saved_scp = evidence;
        self.status = Status::Saved;
        true
    }
}

fn append(base: usize, mut slot: usize, records: &[u32]) -> Result<usize, Status> {
    for &record in records {
        if !write(base, slot, &[record, !record]) {
            return Err(Status::WriteFailed);
        }
        slot += RECORD;
    }
    Ok(slot)
}
