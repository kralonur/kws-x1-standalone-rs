//! Exercise the firmware's public settings store against a fake flash boundary.
//! A failed save must never become a successful repeat: restart-mode clearing
//! relies on the result, and failed brightness saves must remain visible.

use single_wire_protocols::scp::Step;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};

mod flash {
    use super::*;

    pub const BLANK: u32 = u32::MAX;
    // Normal firmware may migrate a retired diagnostic sector ("KWLG").
    pub const RECLAIM_LOG: bool = true;
    pub const LOG_CLAIM: u32 = 0x4b57_4c47;
    pub const SECTOR: usize = 8192;
    pub const SECTORS: [usize; 6] = [0, SECTOR, 2 * SECTOR, 3 * SECTOR, 4 * SECTOR, 5 * SECTOR];
    pub const ENERGY_SECTORS: [usize; 2] = [SECTOR, 2 * SECTOR];
    static WORDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    pub static WRITES: AtomicUsize = AtomicUsize::new(0);
    static FAIL_AT: AtomicUsize = AtomicUsize::new(usize::MAX);
    pub static ERROR_AFTER_PROGRAM: AtomicBool = AtomicBool::new(false);
    static TEAR_NEXT_WRITE: AtomicBool = AtomicBool::new(false);
    pub static TEAR_ERASE: AtomicBool = AtomicBool::new(false);

    pub fn reset(fill: u32, fail_at: usize) {
        *WORDS.lock().unwrap() = vec![fill; SECTOR / 4 * SECTORS.len()];
        WRITES.store(0, Ordering::Relaxed);
        fail_at_write(fail_at);
        ERROR_AFTER_PROGRAM.store(false, Ordering::Relaxed);
        TEAR_NEXT_WRITE.store(false, Ordering::Relaxed);
        TEAR_ERASE.store(false, Ordering::Relaxed);
    }

    pub fn fail_at_write(attempt: usize) {
        FAIL_AT.store(attempt, Ordering::Relaxed);
    }

    pub fn tear_next_write() {
        TEAR_NEXT_WRITE.store(true, Ordering::Relaxed);
    }

    pub fn read(address: usize) -> u32 {
        WORDS.lock().unwrap()[address / 4]
    }

    pub fn blank(base: usize) -> bool {
        (0..SECTOR)
            .step_by(4)
            .all(|offset| read(base + offset) == BLANK)
    }

    pub fn erase_journal_sector(base: usize) -> bool {
        assert!(SECTORS.contains(&base) && !ENERGY_SECTORS.contains(&base));
        let torn = TEAR_ERASE.swap(false, Ordering::Relaxed);
        let bytes = if torn { SECTOR / 2 } else { SECTOR };
        WORDS.lock().unwrap()[base / 4..(base + bytes) / 4].fill(BLANK);
        !torn
    }

    pub fn write(base: usize, address: usize, words: &[u32]) -> bool {
        let attempt = WRITES.fetch_add(1, Ordering::Relaxed);
        if attempt >= FAIL_AT.load(Ordering::Relaxed) {
            return false;
        }
        assert!(SECTORS.contains(&base));
        assert!(address >= base && address + words.len() * 4 <= base + SECTOR);
        let mut flash = WORDS.lock().unwrap();
        if TEAR_NEXT_WRITE.swap(false, Ordering::Relaxed) {
            flash[address / 4] = words[0];
            return false;
        }
        for (index, word) in words.iter().enumerate() {
            let slot = &mut flash[address / 4 + index];
            assert_eq!(*slot, BLANK);
            *slot = *word;
        }
        !ERROR_AFTER_PROGRAM.swap(false, Ordering::Relaxed)
    }
}

#[path = "../../firmware/src/settings_store.rs"]
mod settings_store;

/// The fake flash is one global: tests take turns with it.
static FLASH_TURN: Mutex<()> = Mutex::new(());

fn flash_turn() -> std::sync::MutexGuard<'static, ()> {
    FLASH_TURN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// A controller error can arrive after both words have reached flash.
// Reverting the requested boot must then append a compensating record.
#[test]
fn revert_boot_after_programming_error() {
    use firmware_core::settings::{NextBoot, Screen, Settings};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let base = Settings {
        brightness: 3,
        ..Settings::default()
    };
    assert!(store.save(base));
    let mut scan = base;
    scan.set_next_boot(
        NextBoot::ScanQuickCharge {
            then_cable_test: false,
        },
        Some(Screen::Qc2),
    );
    flash::ERROR_AFTER_PROGRAM.store(true, Ordering::Relaxed);
    assert!(!store.save(scan));
    assert_eq!(store.status(), Status::WriteFailed);
    assert!(!store.save(scan));
    assert!(store.save(base));
    assert_eq!(Store::open().1, Some(base));
}

#[test]
fn failed_claim_failed_record_and_full_storage_never_report_saved() {
    use firmware_core::settings::{EnergyMemory, Settings};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    let changed = Settings {
        brightness: 3,
        energy_memory: EnergyMemory::Seconds5,
        ..Settings::default()
    };
    for fail_at in [0, 1] {
        flash::reset(flash::BLANK, fail_at);
        let (mut store, _) = Store::open();
        assert!(!store.save(changed));
        assert_eq!(store.status(), Status::WriteFailed);
        let attempts = flash::WRITES.load(Ordering::Relaxed);
        assert!(!store.save(changed));
        assert_eq!(store.status(), Status::WriteFailed);
        assert_eq!(flash::WRITES.load(Ordering::Relaxed), attempts);
        assert_eq!(Store::open().1, None);
    }
    flash::reset(0, usize::MAX);
    let (mut full, _) = Store::open();
    assert!(!full.save(changed));
    assert_eq!(full.status(), Status::NoSpace);
    assert!(!full.save(changed));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), 0);

    flash::reset(flash::BLANK, usize::MAX);
    let (mut writable, _) = Store::open();
    assert!(writable.save(changed));
    assert_eq!(writable.status(), Status::Saved);
    let attempts = flash::WRITES.load(Ordering::Relaxed);
    assert!(writable.save(changed));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), attempts);
    assert_eq!(Store::open().1, Some(changed));
}

// A silent restart must leave room to clear itself. Older firmware could
// put a probe in the final slot, replaying it on every attachment.
#[test]
fn full_settings_cannot_trap_a_meter_in_scp() {
    use firmware_core::settings::{NextBoot, Screen, Settings};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    // Start with a single usable sector and fill all but its final record.
    flash::reset(flash::BLANK, usize::MAX);
    for &base in &flash::SECTORS[1..] {
        assert!(flash::write(base, base, &[0]));
    }
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        brightness: 3,
        ..Settings::default()
    };
    assert!(store.save(settings));
    // Stop when the second-to-last 8-byte record has been written.
    while flash::read(flash::SECTOR - 16) == flash::BLANK {
        settings.brightness ^= 1;
        assert!(store.save(settings));
    }
    let mut probe = settings;
    probe.set_next_boot(NextBoot::QuickCharge, Some(Screen::Scp));
    assert!(!store.save(probe));
    assert_eq!(store.status(), Status::NoSpace);
    assert_eq!(Store::open().1, Some(settings));

    // Reproduce a legacy request already committed in that slot.
    let word = probe.encode();
    assert!(flash::write(0, flash::SECTOR - 8, &[word, !word]));
    let (mut store, boot) = Store::open_for_boot();
    assert_eq!(boot, settings);
    assert!(!store.save(boot));
    assert_eq!(store.status(), Status::NoSpace);
    assert!(!store.save(probe));
    assert_eq!(Store::open_for_boot().1, settings);

    // The new generation must win even when the only spare precedes the
    // full sector in the old address-based boot order.
    let full: Vec<_> = (0..flash::SECTOR).step_by(4).map(flash::read).collect();
    flash::reset(flash::BLANK, usize::MAX);
    assert!(flash::write(0, 0, &full));
    let (mut store, boot) = Store::open_for_boot();
    assert_eq!(boot, settings);
    assert!(store.may_erase(boot));
    assert!(store.save(boot));
    assert_eq!(Store::open().1, Some(settings));
}

// Simulate the field layout: one full settings sector ending in SCP, one
// retired diagnostic sector, two energy sectors and two foreign sectors.
// Interrupt every write in the move, and the actual erase, then power up.
#[test]
fn interrupted_migration_keeps_the_last_copy_and_recovers_space() {
    use firmware_core::calibration::Calibration;
    use firmware_core::settings::{NextBoot, Screen, Settings, TimerMode};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    let settings = Settings {
        brightness: 3,
        calibration: Calibration {
            zero_ua: -800,
            current_ppm: 200,
            voltage_ppm: -300,
        },
        timer_mode: TimerMode::Active,
        log_enabled: true,
        ..Settings::default()
    };
    let mut probe = settings;
    probe.set_next_boot(NextBoot::QuickCharge, Some(Screen::Scp));
    let [log, _, _, active, _, _] = flash::SECTORS;
    let mut completed = false;
    // Simulate an interrupted erase, a torn first ownership word, then
    // fail before each write up to the final claim.
    for cut in 0..flash::SECTOR / 8 {
        flash::reset(flash::BLANK, usize::MAX);
        for base in flash::SECTORS {
            if base != active && base != log {
                assert!(flash::write(base, base, &[0]));
            }
        }
        assert!(flash::write(log, log, &[flash::LOG_CLAIM]));
        assert!(flash::write(log, log + flash::SECTOR - 4, &[0]));
        let (mut store, _) = Store::open();
        assert!(store.save(settings));
        // Populate the unused records as older firmware would have done.
        for slot in (active + 8..active + flash::SECTOR).step_by(8) {
            if flash::read(slot) == flash::BLANK {
                let word = probe.encode();
                assert!(flash::write(active, slot, &[word, !word]));
            }
        }
        let (mut store, boot) = Store::open_for_boot();
        assert_eq!(boot, settings);
        match cut {
            0 => flash::TEAR_ERASE.store(true, Ordering::Relaxed),
            1 => {
                // Only the low byte of the migration word reached flash.
                assert!(flash::write(active, active + 4, &[0xffff_ff00]));
                store = Store::open().0;
                // Lose power again after the seal and first copied record.
                flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 2);
            }
            _ => flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + cut - 2),
        }
        completed = store.save(boot);
        flash::fail_at_write(usize::MAX);
        if !completed {
            assert_eq!(store.status(), Status::WriteFailed);
            assert_eq!(Store::open().1, Some(probe));
            let (mut recovered, boot) = Store::open_for_boot();
            assert_eq!(boot, settings);
            assert!(recovered.save(boot));
        }
        let (mut store, loaded) = Store::open();
        assert_eq!(loaded, Some(settings));
        assert!(!store.may_erase(probe));
        assert!(store.save(probe));
        assert_eq!(Store::open_for_boot().1, probe);
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
        for base in flash::SECTORS {
            if base != active && base != log {
                assert_eq!(flash::read(base), 0);
            }
        }
        if completed {
            assert!(cut > 1);
            break;
        }
    }
    assert!(completed);
}

// A lone legacy source inside the energy pair can't hold migration intent.
// A power cut during the final claim must not strand the only writable sector.
#[test]
fn read_only_legacy_source_recovers_a_torn_destination_claim() {
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    let [spare, source, ..] = flash::SECTORS;
    flash::reset(flash::BLANK, usize::MAX);
    for &base in &flash::SECTORS[2..] {
        assert!(flash::write(base, base, &[0]));
    }
    let mut settings = Settings {
        brightness: 3,
        ..Default::default()
    };
    let word = settings.encode();
    // Legacy KWST and one complete record.
    let claim = 0x4b57_5354;
    assert!(flash::write(source, source, &[claim]));
    assert!(flash::write(source, source + 8, &[word, !word]));
    let (mut store, saved) = Store::open();
    assert_eq!(saved, Some(settings));
    settings.brightness = 4;
    // Destination seal, seven single records and the empty ratings group.
    flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 9);
    assert!(!store.save(settings));
    flash::fail_at_write(usize::MAX);
    assert!(flash::write(spare, spare, &[claim | 0xffff_0000]));
    let (mut store, recovered) = Store::open();
    assert_eq!(recovered, saved);
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
    assert_eq!(flash::read(source + 4), flash::BLANK);
    assert_eq!(flash::read(source + 8), word);
}

// All usable sectors are legacy settings. Even if the latest migration
// word tears, another surviving header can reserve the obsolete sector.
#[test]
fn torn_seal_can_still_recycle_only_legacy_claims() {
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    let [active, _, _, foreign, middle, oldest] = flash::SECTORS;
    for extra_claim in [false, true] {
        flash::reset(flash::BLANK, usize::MAX);
        for base in [foreign, middle, oldest] {
            assert!(flash::write(base, base, &[0]));
        }
        let (mut store, _) = Store::open();
        let mut settings = Settings {
            brightness: 3,
            ..Default::default()
        };
        assert!(store.save(settings));
        // Keep a valid full snapshot, including every companion record.
        let word = settings.encode();
        assert!(flash::write(
            active,
            active + flash::SECTOR - 8,
            &[word, !word]
        ));
        let full: Vec<_> = (0..flash::SECTOR).step_by(4).map(flash::read).collect();
        flash::reset(flash::BLANK, usize::MAX);
        assert!(flash::write(foreign, foreign, &[0]));
        assert!(flash::write(active, active, &full));
        assert!(flash::write(active, active + 4, &[0xffff_ff00]));
        assert!(flash::write(oldest, oldest, &full));
        let header: &[u32] = if extra_claim { &full } else { &[0] };
        assert!(flash::write(middle, middle, header));
        let (mut store, saved) = Store::open();
        assert_eq!(saved, Some(settings));
        settings.brightness = 4;
        if extra_claim {
            flash::TEAR_ERASE.store(true, Ordering::Relaxed);
            assert!(!store.save(settings));
            assert_eq!(Store::open().1, saved);
            store = Store::open().0;
        }
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
        assert_eq!(flash::read(foreign), 0);
    }
}

// A wrapped generation must still win in either address order. Reopening
// after each rotation also catches a writer that depends on RAM state.
#[test]
fn two_sectors_recycle_across_generation_wrap() {
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let mut settings = Settings {
        brightness: 3,
        ..Settings::default()
    };
    let (mut store, _) = Store::open();
    assert!(store.save(settings));
    for generation in 0..=u8::MAX {
        let active = flash::SECTORS
            .into_iter()
            .find(|&base| {
                !flash::blank(base) && flash::read(base + flash::SECTOR - 8) == flash::BLANK
            })
            .unwrap();
        // A hole must not let a stale record shadow a later save.
        let word = settings.encode();
        assert!(flash::write(
            active,
            active + flash::SECTOR - 8,
            &[word, !word]
        ));
        let (mut store, saved) = Store::open();
        assert_eq!(saved, Some(settings));
        settings.brightness ^= 1;
        if generation == 1 {
            // The first reuse of the old settings sector loses power.
            flash::TEAR_ERASE.store(true, Ordering::Relaxed);
            assert!(!store.save(settings));
            let (reopened, recovered) = Store::open();
            assert_eq!(recovered, saved);
            store = reopened;
        }
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
    }
    assert_eq!(
        flash::SECTORS
            .into_iter()
            .filter(|&base| !flash::blank(base))
            .count(),
        2
    );
}

// A full legacy claim can depend on calibration in an earlier sector.
// Neither that calibration nor the energy reservation may be sacrificed.
#[test]
fn legacy_migration_preserves_inherited_calibration_and_skips_energy() {
    use firmware_core::calibration::Calibration;
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    let [active, energy, _, _, _, older] = flash::SECTORS;
    for base in [active, energy] {
        flash::reset(flash::BLANK, usize::MAX);
        let (mut store, _) = Store::open();
        let mut settings = Settings {
            calibration: Calibration {
                zero_ua: -800,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(store.save(settings));
        let claim = flash::read(older);
        assert!(flash::write(base, base, &[claim]));
        settings.brightness = 3;
        let word = settings.encode();
        assert!(flash::write(base, base + flash::SECTOR - 8, &[word, !word]));
        let (mut store, saved) = Store::open();
        assert_eq!(saved, Some(settings));
        settings.brightness = 4;
        if base == active {
            // Lose power after authorizing the move but before committing.
            flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 2);
            assert!(!store.save(settings));
            assert_eq!(Store::open().1, saved);
            flash::fail_at_write(usize::MAX);
            store = Store::open().0;
        }
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
        assert_eq!(flash::read(older), claim);
        if base == energy {
            assert_eq!(flash::read(base + 4), flash::BLANK);
            // The migrated journal must rotate again without using energy.
            for _ in 0..flash::SECTOR / 8 {
                settings.brightness = if settings.brightness == 4 { 3 } else { 4 };
                assert!(store.save(settings));
            }
            assert_eq!(flash::read(base), claim);
            assert_eq!(Store::open().1, Some(settings));
        }
    }
}

#[test]
fn silent_scan_reserves_every_record_needed_to_cancel() {
    use firmware_core::settings::{FcpFindings, NextBoot, Screen, Settings};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    for slots in [3, 4] {
        flash::reset(flash::BLANK, usize::MAX);
        for &base in &flash::SECTORS[1..] {
            assert!(flash::write(base, base, &[0]));
        }
        let normal = Settings {
            brightness: 3,
            ..Default::default()
        };
        let (mut store, _) = Store::open();
        assert!(store.save(normal));
        let word = normal.encode();
        assert!(flash::write(
            0,
            flash::SECTOR - 8 * (slots + 1),
            &[word, !word]
        ));
        let (mut store, _) = Store::open();
        let mut scan = normal;
        scan.set_next_boot(
            NextBoot::ScanQuickCharge {
                then_cable_test: false,
            },
            Some(Screen::Afc),
        );
        scan.fcp_findings = Some(FcpFindings::Absent);
        // Two records to start/resume the scan, two to clear it.
        if slots == 3 {
            assert!(!store.save(scan));
            assert_eq!(store.status(), Status::NoSpace);
        } else {
            assert!(store.save(scan));
            let (mut store, boot) = Store::open_for_boot();
            assert_eq!(boot, scan);
            assert!(store.save(normal));
        }
        assert_eq!(Store::open().1, Some(normal));
    }
}

#[test]
fn standalone_results_do_not_consume_flash_records() {
    use firmware_core::charger_scan::ChargerScan;
    use firmware_core::settings::{
        AfcFindings, FcpFindings, NextBoot, ScpFindings, Screen, Settings,
    };
    use settings_store::Store;
    use single_wire_protocols::scp::Capabilities;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut current = Settings {
        scp_findings: Some(ScpFindings::Confirmed),
        scp_ratings: Some(Capabilities {
            min_mv: 5_500,
            max_mv: 11_000,
            min_ma: 300,
            max_ma: 3_200,
            vstep_mv: Step::Decoded(20),
            istep_ma: Step::Decoded(0),
            max_power_dw: Some(350),
        }),
        fcp_findings: Some(FcpFindings::Absent),
        afc_findings: Some(AfcFindings::Detected),
        ..Settings::default()
    };
    assert!(store.save(current));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), 0);
    current.brightness = 3;
    assert!(store.save(current));
    assert_eq!(
        Store::open().1,
        Some(Settings {
            brightness: 3,
            ..Settings::default()
        })
    );

    let writes = flash::WRITES.load(Ordering::Relaxed);
    current.set_next_boot(NextBoot::QuickCharge, Some(Screen::Scp));
    assert!(store.save(current));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), writes + 1);
    assert_eq!(Store::open().1, Some(current.persistent()));

    // The new scan starts at QC, with no results from the standalone probe.
    ChargerScan::schedule_persisted(&mut current, false);
    assert!(store.save(current));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), writes + 2);
    assert_eq!(Store::open().1, Some(current));
}

// The checkpoint shares the findings bits. A stage change must append just
// one word; a changing voltage must neither wear flash nor invent findings.
#[test]
fn local_scan_checkpoints_only_stage_starts() {
    use firmware_core::buttons::{
        DEFAULT_THRESHOLD, Detail, Navigation, OK, POLL_MS, Page, QcTarget, Tab,
    };
    use firmware_core::charger_scan::Recovery;
    use firmware_core::settings::{
        AfcFindings, CheckpointStage::*, FcpFindings, NextBoot, QcFindings, QcPhase, ScpFindings,
        Screen, Settings,
    };
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let baseline = Settings {
        log_enabled: true,
        ..Settings::default()
    };
    assert!(store.save(baseline));
    let mut marker = baseline;
    marker.set_next_boot(NextBoot::LocalProbe, Some(Screen::Charger));
    // A pre-checkpoint marker still decodes without inventing a QC stage.
    assert_eq!(Settings::decode(marker.encode()), Some(marker));
    let mut nav = Navigation::new(Page::Tabs(Tab::detail(Detail::Charger)), baseline);
    for _ in 0..600 / POLL_MS {
        nav.update_with_vbus(OK, None, || Some(5049));
    }
    for _ in 0..DEFAULT_THRESHOLD {
        nav.update_with_vbus(0, None, || Some(5049));
    }
    for (stage, sample, expected) in [
        (Qc(QcPhase::Start), Some(5049), Some(5000)),
        (Qc(QcPhase::Divider), None, None),
        (Qc(QcPhase::Handshake), Some(5100), Some(5100)),
        (Qc(QcPhase::Requests), Some(5090), Some(5100)),
        (Scp, Some(5150), Some(5200)),
        (Fcp, None, None),
        (Afc, Some(9000), None),
    ] {
        let phase = match stage {
            Qc(QcPhase::Start) => None,
            Qc(phase) => Some(phase),
            _ => None,
        };
        let input = nav.update_with_vbus(0, phase, || sample).0;
        let writes = flash::WRITES.load(Ordering::Relaxed);
        assert!(store.save(input.settings));
        assert!(store.save(nav.update_with_vbus(0, None, || Some(4700)).0.settings));
        assert_eq!(flash::WRITES.load(Ordering::Relaxed), writes + 1);
        let (_, mut saved) = Store::open_for_boot();
        let checkpoint = saved.scan_checkpoint.unwrap();
        assert_eq!((checkpoint.stage, checkpoint.vbus_mv()), (stage, expected));
        marker.scan_checkpoint = Some(checkpoint);
        assert_eq!(saved, marker);
        let page = Page::resume(Screen::Charger, saved.next_boot.silent());
        saved.finish_boot();
        assert_eq!(saved, baseline);
        // No checkpoint can turn a power cut into a voltage request.
        let mut after_reset = Navigation::new(page, saved);
        after_reset.retry_probe(Some(checkpoint));
        let after = after_reset.update(0).0;
        let eligible = matches!(stage, Qc(QcPhase::Divider | QcPhase::Handshake));
        assert_eq!(
            after.qc_request(),
            eligible.then_some(QcTarget::Recover(Recovery::Scp(after.scp_attempt)))
        );
        assert_eq!(after.settings.persistent(), baseline);
        match stage {
            Qc(QcPhase::Requests) => nav.finish_scan(QcFindings::Detected(Default::default())),
            Qc(_) => continue,
            Scp => nav.finish_scp(input.scp_attempt, ScpFindings::Confirmed),
            Fcp => nav.finish_fcp(input.fcp_attempt, FcpFindings::Absent, None),
            Afc => nav.finish_afc(input.afc_attempt, AfcFindings::Absent),
        };
    }
    assert!(store.save(nav.update_with_vbus(0, None, || None).0.settings));
    assert_eq!(Store::open_for_boot().1, baseline);
}

// A second power loss, even before the first reply, must not loop a
// probe. Only the two read-only protocols may run without a fresh OK.
#[test]
fn local_probe_is_consumed_before_a_single_read_only_retry() {
    use firmware_core::buttons::{DEFAULT_THRESHOLD, Navigation, OK, Page, QcTarget, Tab};
    use firmware_core::settings::{NextBoot, Screen, Settings};
    use settings_store::Store;

    let _turn = flash_turn();
    for tab in [Tab::Scp, Tab::Fcp, Tab::Qc2, Tab::Qc3, Tab::Afc] {
        flash::reset(flash::BLANK, usize::MAX);
        let mut nav = Navigation::new(Page::Tabs(tab), Settings::default());
        for key in [OK, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                nav.update(key);
            }
        }
        let pending = nav.update(0).0;
        assert!(pending.qc_request().is_some());
        assert!(Store::open().0.save(pending.settings));

        let (mut store, mut saved) = Store::open_for_boot();
        assert_eq!(saved.next_boot, NextBoot::LocalProbe);
        assert_eq!(saved.resume, Some(Screen::from(tab)));
        let page = Page::resume(saved.resume.unwrap(), saved.next_boot.silent());
        saved.finish_boot();
        assert!(store.save(saved));
        let mut nav = Navigation::new(page, saved);
        assert_eq!(nav.update(0).0.qc_request(), None);
        nav.retry_probe(None);
        let retry = nav.update(0).0;
        let expected = match tab {
            Tab::Scp => Some(QcTarget::Scp(retry.scp_attempt)),
            Tab::Fcp => Some(QcTarget::Fcp(retry.fcp_attempt)),
            _ => None,
        };
        assert_eq!(retry.qc_request(), expected);
        assert_eq!(retry.trigger, None);
        assert!(store.save(retry.settings));
        assert_eq!(Store::open_for_boot().1, Settings::default());
    }
}

#[test]
fn wire_probe_survives_pd_restarts_but_not_unplug_after_entry() {
    use firmware_core::buttons::{Navigation, Page};
    use firmware_core::settings::{NextBoot, Screen};
    use settings_store::Store;

    let _turn = flash_turn();
    for screen in [Screen::Scp, Screen::Fcp, Screen::Afc] {
        flash::reset(flash::BLANK, usize::MAX);
        let (mut store, saved) = Store::open();
        let mut settings = saved.unwrap_or_default();
        settings.set_next_boot(NextBoot::QuickCharge, Some(screen));
        assert!(store.save(settings));

        // The charger cycles power once before it accepts the handshake.
        for settled in [false, true] {
            let (mut store, saved) = Store::open();
            let mut settings = saved.unwrap();
            assert_eq!(settings.next_boot, NextBoot::QuickCharge);
            assert_eq!(settings.resume, Some(screen));
            settings.finish_boot();
            assert!(store.save(settings));
            let mut nav = Navigation::new(Page::resume(screen, true), settings);
            nav.set_silent(true, settled);
            let input = nav.update(0).0;
            assert!(input.qc_request().is_some());
            assert!(store.save(input.settings));
        }

        // Unplug during identification, before the result is saved.
        let reconnected = Store::open().1.unwrap();
        assert_eq!(reconnected.next_boot, NextBoot::Normal);
        assert_eq!(reconnected.resume, None);
    }
}

#[test]
fn recording_stays_enabled_after_boot_until_stopped() {
    use firmware_core::settings::NextBoot;
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, saved) = Store::open();
    assert!(!saved.unwrap_or_default().log_enabled);
    store.save(store.with_log_enabled(true));
    let writes = flash::WRITES.load(Ordering::Relaxed);
    let (mut store, saved) = Store::open();
    let mut saved = saved.unwrap();
    saved.finish_boot();
    assert!(saved.log_enabled);
    assert!(store.save(saved));
    assert_eq!(flash::WRITES.load(Ordering::Relaxed), writes);

    saved.next_boot = NextBoot::ScanPd;
    assert!(store.save(saved));
    let (mut store, saved) = Store::open();
    let mut saved = saved.unwrap();
    saved.finish_boot();
    assert_eq!(saved.next_boot, NextBoot::Normal);
    assert!(saved.log_enabled);
    assert!(store.save(saved));

    store.save(store.with_log_enabled(false));
    assert!(!Store::open().1.unwrap().log_enabled);
}

#[test]
fn later_timer_save_does_not_hide_failed_stop() {
    use firmware_core::settings::TimerMode;
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    for torn in [false, true] {
        flash::reset(flash::BLANK, usize::MAX);
        let (mut store, _) = Store::open();
        store.save(store.with_log_enabled(true));
        let mut settings = Store::open().1.unwrap();
        assert!(settings.log_enabled);

        if torn {
            flash::tear_next_write();
        } else {
            flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed));
        }
        store.save(store.with_log_enabled(false));
        assert_eq!(store.status(), Status::WriteFailed);
        assert!(Store::open().1.unwrap().log_enabled);
        flash::fail_at_write(usize::MAX);

        settings.log_enabled = false;
        settings.timer_mode = TimerMode::Active;
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
    }
}

#[test]
fn calibration_survives_reopening_and_moving_to_a_new_sector() {
    use firmware_core::calibration::Calibration;
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        calibration: Calibration {
            zero_ua: -1_500,
            current_ppm: 12_000,
            voltage_ppm: -800,
        },
        ..Settings::default()
    };
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
    // Only the settings word changes from here: enough saves to fill the
    // first sector, after which the newest sector holds no calibration
    // change of its own.
    for change in 0..flash::SECTOR / 8 {
        settings.brightness = (change % 2) as u8;
        assert!(store.save(settings));
    }
    assert_eq!(Store::open().1, Some(settings));
    // Multi-record calibration saves must roll cleanly when a sector has too
    // little room left for them; four records a round (brightness + all three
    // calibration fields) cross one more sector with two slots left.
    for change in 0..flash::SECTOR / 8 / 3 {
        settings.brightness = (change % 2) as u8;
        assert!(store.save(settings));
        settings.calibration = Calibration {
            zero_ua: -(change as i32),
            current_ppm: change as i32,
            voltage_ppm: change as i32,
        };
        assert!(store.save(settings));
        assert_eq!(Store::open().1, Some(settings));
    }
}

// The timer mode and screen timeout have no bit in the settings word, so each
// rides in a record of its own: it must survive reopening and a sector rollover, and a sector an
// older build claimed, which has no such record, must keep the default.
#[test]
fn timer_mode_and_screen_timeout_survive_reopening_and_a_new_sector() {
    use firmware_core::settings::{ScreenTimeout, Settings, TimerMode};
    use settings_store::Store;

    // The first word of a sector claimed for settings ("KWST").
    const CLAIM: u32 = 0x4b57_5354;
    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        timer_mode: TimerMode::Active,
        screen_timeout: ScreenTimeout::Minutes10,
        ..Settings::default()
    };
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
    // Only the settings word changes from here, enough saves to fill the
    // first sector: the next one must start with both records.
    for change in 0..flash::SECTOR / 8 {
        settings.brightness = (change % 2) as u8;
        assert!(store.save(settings));
    }
    assert_eq!(Store::open().1, Some(settings));
    // The saves above filled the first sector and claimed a second one.
    assert_eq!(
        flash::SECTORS
            .iter()
            .filter(|&&base| flash::read(base) == CLAIM)
            .count(),
        2
    );

    // An older build's sector: the claim word and a settings word with no
    // record of either beside it.
    flash::reset(flash::BLANK, usize::MAX);
    assert!(flash::write(0, 0, &[CLAIM]));
    let word = Settings::default().encode();
    assert!(flash::write(0, 8, &[word, !word]));
    assert_eq!(Store::open().1, Some(Settings::default()));
}

// A full scan changes stage and reboots before the user can save a Charger
// snapshot. Neither a missed handshake nor a timeout rules out support.
#[test]
fn scan_preserves_inconclusive_probe_reasons_only_for_this_attachment() {
    use firmware_core::settings::{FcpFindings, NextBoot, ScpFindings, Screen, Settings};
    use firmware_core::single_wire::{Failure, LineFault};
    use settings_store::Store;
    use single_wire_protocols::Error;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let scan = Settings {
        next_boot: NextBoot::ScanQuickCharge {
            then_cable_test: false,
        },
        resume: Some(Screen::Fcp),
        scp_findings: Some(ScpFindings::failed(Failure::NoRelease)),
        ..Default::default()
    };
    assert!(store.save(scan));
    let (mut store, mut resumed) = Store::open_for_boot();
    assert_eq!(
        resumed.scp_findings,
        Some(ScpFindings::Failed(Failure::NoRelease))
    );
    resumed.fcp_findings = Some(FcpFindings::failed(Failure::Silent));
    resumed.set_next_boot(NextBoot::ScanPd, None);
    assert!(store.save(resumed));
    let (mut store, results) = Store::open_for_boot();
    assert_eq!(results.scp_findings, scan.scp_findings);
    assert_eq!(
        results.fcp_findings,
        Some(FcpFindings::Failed(Failure::Silent))
    );
    assert_eq!(results.scp_ratings, None);

    // A silent discovery must not inherit the previous exchange timeout.
    let silent = Settings {
        scp_findings: Some(ScpFindings::failed(Failure::NoPing)),
        fcp_findings: Some(FcpFindings::failed(Failure::NoPing)),
        ..results
    };
    assert!(store.save(silent));
    assert_eq!(Store::open_for_boot().1, silent);

    // A reboot must preserve the timeout stage without turning it into
    // evidence that the adapter lacks either protocol.
    for failure in [
        Failure::RegisterPing,
        Failure::Wire(Error::ReplyPingTimeout),
        Failure::Wire(Error::DataTimeout),
        Failure::Wire(Error::FinalPingTimeout),
        Failure::Wire(Error::ReplyPingTimeout).at_register(0x7e),
        Failure::Wire(Error::Timeout).at_register(0x30),
        Failure::Wire(Error::Timing).at_register(0x21),
        Failure::Wire(Error::SlowSample).at_register(0x21),
        Failure::Wire(Error::LateSample).at_register(0x21),
        Failure::Wire(Error::LongSync).at_register(0x21),
        Failure::Wire(Error::LongPulse).at_register(0x21),
    ] {
        let timeout = Settings {
            scp_findings: Some(ScpFindings::failed(failure)),
            fcp_findings: Some(FcpFindings::failed(failure)),
            ..results
        };
        assert!(store.save(timeout));
        assert_eq!(Store::open_for_boot().1, timeout);
    }

    // An electrical stop between reads is not a failure to start discovery.
    let lines = Settings {
        scp_findings: Some(ScpFindings::failed(Failure::LineAfterReply(
            LineFault::DmHigh,
        ))),
        fcp_findings: Some(FcpFindings::failed(Failure::Line(LineFault::DpLow))),
        ..results
    };
    assert!(store.save(lines));
    assert_eq!(Store::open_for_boot().1, lines);

    assert!(store.save(Settings::default()));
    assert_eq!(Store::open().1, Some(Settings::default()));
    assert_eq!(
        ScpFindings::failed(Failure::Wire(Error::NotScp)),
        ScpFindings::Absent
    );
    assert_eq!(
        FcpFindings::failed(Failure::Wire(Error::NotFcp)),
        FcpFindings::Absent
    );
}

// A half-written ratings group must not display a mix of two chargers' limits.
#[test]
fn scp_ratings_survive_reboot_but_an_incomplete_group_is_not_reported() {
    use firmware_core::settings::{NextBoot, ScpFindings, Settings};
    use settings_store::Store;
    use single_wire_protocols::scp::Capabilities;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut ratings = Capabilities {
        min_mv: 5_500,
        max_mv: 11_000,
        min_ma: 300,
        max_ma: 3_200,
        vstep_mv: Step::Ack(0x80),
        istep_ma: Step::Nack,
        max_power_dw: Some(350),
    };
    let mut settings = Settings {
        next_boot: NextBoot::ScanPd,
        scp_findings: Some(ScpFindings::Confirmed),
        scp_ratings: Some(ratings),
        ..Default::default()
    };
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));

    flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 3);
    ratings.max_mv = 12_000;
    settings.scp_ratings = Some(ratings);
    assert!(!store.save(settings));
    let (mut store, saved) = Store::open();
    let saved = saved.unwrap();
    assert_eq!(saved.scp_findings, Some(ScpFindings::Confirmed));
    assert_eq!(saved.scp_ratings, None);

    flash::fail_at_write(usize::MAX);
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
    settings.scp_ratings = None;
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
}

// Companion records (calibration, FCP, AFC and timer mode) must compare
// against verified flash state so a later unrelated save retries any failed
// write rather than reporting Saved while leaving older values on flash.
#[test]
fn failed_companion_saves_are_retried_on_later_changes() {
    use firmware_core::calibration::Calibration;
    use firmware_core::settings::{AfcFindings, FcpFindings, NextBoot, Settings, TimerMode};
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    for torn in [false, true] {
        flash::reset(flash::BLANK, usize::MAX);
        let (mut store, _) = Store::open();
        let mut settings = Settings {
            brightness: 3,
            ..Default::default()
        };
        assert!(store.save(settings));

        if torn {
            flash::tear_next_write();
        } else {
            flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed));
        }
        settings.calibration = Calibration {
            zero_ua: -1_200,
            current_ppm: 12_000,
            voltage_ppm: -500,
        };
        settings.next_boot = NextBoot::ScanPd;
        settings.fcp_findings = Some(FcpFindings::Detected {
            max_mv: 9_000,
            max_power_mw: Some(18_000),
        });
        settings.afc_findings = Some(AfcFindings::Detected);
        settings.timer_mode = TimerMode::Active;
        assert!(!store.save(settings));
        assert_eq!(store.status(), Status::WriteFailed);
        let attempts = flash::WRITES.load(Ordering::Relaxed);
        assert!(!store.save(settings));
        assert_eq!(flash::WRITES.load(Ordering::Relaxed), attempts);

        flash::fail_at_write(usize::MAX);
        settings.brightness = 4;
        assert!(store.save(settings));
        assert_eq!(store.status(), Status::Saved);
        assert_eq!(Store::open().1, Some(settings));
    }
}

// If a calibration save commits one field before failing, a later revert must
// still overwrite that committed field rather than treating flash as unchanged.
#[test]
fn partial_calibration_write_tracks_committed_fields() {
    use firmware_core::calibration::Calibration;
    use firmware_core::settings::Settings;
    use settings_store::{Status, Store};

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let baseline = Settings {
        brightness: 3,
        ..Default::default()
    };
    assert!(store.save(baseline));

    let mut edited = baseline;
    edited.calibration = Calibration {
        zero_ua: -1_000,
        current_ppm: 8_000,
        voltage_ppm: 400,
    };
    // Allow zero_ua to commit, then fail on current_ppm.
    flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 1);
    assert!(!store.save(edited));
    assert_eq!(store.status(), Status::WriteFailed);
    assert_eq!(Store::open().1.unwrap().calibration.zero_ua, -1_000);
    assert_eq!(Store::open().1.unwrap().calibration.current_ppm, 0);

    flash::fail_at_write(usize::MAX);
    assert!(store.save(baseline));
    assert_eq!(store.status(), Status::Saved);
    assert_eq!(Store::open().1, Some(baseline));
}

// Starting a new SCP ratings group invalidates the previous group on flash
// even if the new group fails or tears on its first record; reverting back to
// the previous ratings must rewrite them.
#[test]
fn partial_scp_ratings_write_recommits_on_revert() {
    use firmware_core::settings::{NextBoot, ScpFindings, Settings};
    use settings_store::{Status, Store};
    use single_wire_protocols::scp::Capabilities;

    let _turn = flash_turn();
    let original = Capabilities {
        min_mv: 5_500,
        max_mv: 11_000,
        min_ma: 300,
        max_ma: 3_200,
        vstep_mv: Step::Ack(20),
        istep_ma: Step::Nack,
        max_power_dw: Some(350),
    };
    let updated = Capabilities {
        max_mv: 12_000,
        ..original
    };
    for tear_first in [false, true] {
        flash::reset(flash::BLANK, usize::MAX);
        let (mut store, _) = Store::open();
        let baseline = Settings {
            next_boot: NextBoot::ScanPd,
            scp_findings: Some(ScpFindings::Confirmed),
            scp_ratings: Some(original),
            ..Default::default()
        };
        assert!(store.save(baseline));
        assert_eq!(Store::open().1, Some(baseline));

        if tear_first {
            flash::tear_next_write();
        } else {
            flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed) + 2);
        }
        let next = Settings {
            scp_ratings: Some(updated),
            ..baseline
        };
        assert!(!store.save(next));
        assert_eq!(store.status(), Status::WriteFailed);
        assert_eq!(Store::open().1.unwrap().scp_ratings, None);

        flash::fail_at_write(usize::MAX);
        assert!(store.save(baseline));
        assert_eq!(store.status(), Status::Saved);
        assert_eq!(Store::open().1, Some(baseline));
    }
}

// A failed rotation can leave a blank trailing slot in the original
// sector. Retrying must not direct future saves behind the newer snapshot.
#[test]
fn failed_rollover_does_not_redirect_later_writes_to_older_sector() {
    use firmware_core::settings::{Settings, TimerMode};
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        brightness: 3,
        ..Default::default()
    };
    assert!(store.save(settings));
    // Fill until only one 8-byte record slot remains in the first sector
    // (claim word takes slot 0).
    while flash::WRITES.load(Ordering::Relaxed) < flash::SECTOR / 8 - 1 {
        settings.brightness ^= 1;
        assert!(store.save(settings));
    }

    // Two-record save triggers rollover; fail the initial ownership seal.
    flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed));
    settings.brightness = 1;
    settings.timer_mode = TimerMode::Active;
    assert!(!store.save(settings));

    // Recovery claims the next sector; after reboot, further saves must still
    // land in that newer sector and survive reopening.
    flash::fail_at_write(usize::MAX);
    settings.brightness = 2;
    assert!(store.save(settings));
    let (mut store, loaded) = Store::open();
    assert_eq!(loaded, Some(settings));

    settings.brightness = 4;
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
}

// A controller error can leave an empty claim. The next save must be
// discoverable on reopening even though the earlier save failed.
#[test]
fn torn_sector_claim_does_not_redirect_later_writes_to_older_sector() {
    use firmware_core::settings::Settings;
    use settings_store::Store;

    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        brightness: 3,
        ..Default::default()
    };

    flash::tear_next_write();
    assert!(!store.save(settings));

    settings.brightness = 1;
    assert!(store.save(settings));
    let (mut store, loaded) = Store::open();
    assert_eq!(loaded, Some(settings));

    settings.brightness = 4;
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
}
