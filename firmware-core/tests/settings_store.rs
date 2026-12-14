//! Exercise the firmware's public settings store against a fake flash boundary.
//! A failed save must never become a successful repeat: restart-mode clearing
//! relies on the result, and failed brightness saves must remain visible.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};

mod flash {
    use super::*;

    pub const BLANK: u32 = u32::MAX;
    pub const SECTOR: usize = 8192;
    pub const SECTORS: [usize; 6] = [0, SECTOR, 2 * SECTOR, 3 * SECTOR, 4 * SECTOR, 5 * SECTOR];
    pub const ENERGY_SECTORS: [usize; 2] = [2 * SECTOR, 3 * SECTOR];
    static WORDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    pub static WRITES: AtomicUsize = AtomicUsize::new(0);
    static FAIL_AT: AtomicUsize = AtomicUsize::new(usize::MAX);
    pub static ERROR_AFTER_PROGRAM: AtomicBool = AtomicBool::new(false);
    static TEAR_NEXT_WRITE: AtomicBool = AtomicBool::new(false);

    pub fn reset(fill: u32, fail_at: usize) {
        *WORDS.lock().unwrap() = vec![fill; SECTOR / 4 * SECTORS.len()];
        WRITES.store(0, Ordering::Relaxed);
        fail_at_write(fail_at);
        ERROR_AFTER_PROGRAM.store(false, Ordering::Relaxed);
        TEAR_NEXT_WRITE.store(false, Ordering::Relaxed);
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

    // Even blank sectors cannot hold a clear if the boot reader visits
    // them before the full sector. Never report such a write as saved.
    let full: Vec<_> = (0..flash::SECTOR).step_by(4).map(flash::read).collect();
    flash::reset(flash::BLANK, usize::MAX);
    assert!(flash::write(0, 0, &full));
    let (mut store, boot) = Store::open_for_boot();
    assert_eq!(boot, settings);
    assert!(!store.save(boot));
    assert_eq!(store.status(), Status::NoSpace);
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
    store.save_log_enabled(true);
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

    store.save_log_enabled(false);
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
        store.save_log_enabled(true);
        let mut settings = Store::open().1.unwrap();
        assert!(settings.log_enabled);

        if torn {
            flash::tear_next_write();
        } else {
            flash::fail_at_write(flash::WRITES.load(Ordering::Relaxed));
        }
        store.save_log_enabled(false);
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

// The timer mode has no bit in the settings word, so it rides in a record of
// its own: it must survive reopening and a sector rollover, and a sector an
// older build claimed, which has no such record, must keep the default.
#[test]
fn timer_mode_survives_reopening_and_a_new_sector() {
    use firmware_core::settings::{Settings, TimerMode};
    use settings_store::Store;

    // The first word of a sector claimed for settings ("KWST").
    const CLAIM: u32 = 0x4b57_5354;
    let _turn = flash_turn();
    flash::reset(flash::BLANK, usize::MAX);
    let (mut store, _) = Store::open();
    let mut settings = Settings {
        timer_mode: TimerMode::Active,
        ..Settings::default()
    };
    assert!(store.save(settings));
    assert_eq!(Store::open().1, Some(settings));
    // Only the settings word changes from here, enough saves to fill the
    // first sector: the next one must start with the timer record.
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
    // timer record beside it.
    flash::reset(flash::BLANK, usize::MAX);
    assert!(flash::write(0, 0, &[CLAIM]));
    let word = Settings::default().encode();
    assert!(flash::write(0, 8, &[word, !word]));
    assert_eq!(Store::open().1, Some(Settings::default()));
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
        vstep_mv: Some(20),
        istep_ma: None,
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
    use firmware_core::settings::{AfcFindings, FcpFindings, Settings, TimerMode};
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
        vstep_mv: Some(20),
        istep_ma: None,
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

// If filling the trailing slots of an almost-full sector fails during
// rollover, a later save claims the next sector while the older sector still
// has blank slots. Reopening must keep appending to the newer sector, never
// writing behind it into the older sector.
#[test]
fn failed_rollover_filler_does_not_redirect_later_writes_to_older_sector() {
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

    // Two-record save triggers rollover; fail the filler write so the old
    // sector retains its blank trailing slot.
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

// If writing a sector's claim word fails after programming CLAIM, the next
// save skips that sector and claims the following one. Reopening must append
// to the newest claimed sector rather than the earlier empty claimed sector.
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
