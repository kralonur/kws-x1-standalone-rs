//! Debounced button polling, navigation state machine and settings persistence.

use core::sync::atomic::Ordering;

use embassy_time::{Instant, Timer};
use firmware_core::buttons::{self as button_logic, Detail, Page, Tab};
use firmware_core::charger_scan::{ChargerScan, RecoveryStatus};
use firmware_core::settings::{
    AfcFindings, FcpFindings, NextBoot, QcFindings, ScanCheckpoint, ScpFindings, Screen,
};
use hc32f460_hal::gpio::InputPin;

#[cfg(feature = "cable-log")]
use crate::flash_log;
use crate::panel::Orientation;
use crate::tasks::screen_orientation;
use crate::{
    BUTTON_GAP_MS, BUTTON_STATE, CABLE_ASKED, DETAIL_VIEW, METER_MEAN, ORIENTATION, PD_COMMANDS,
    QC_PHASE, QC_PHASE_HANDLED, QC_STATUS, SETTINGS_SAVE, WindowPeak, qc_drive, settings_store,
    single_wire_drive, with_observation,
};

/// Only an interrupted Charger scan can accept a fresh OK during startup.
/// Standalone probes keep their full release gate and any-key retry veto.
pub async fn startup_release(
    inputs: &[InputPin],
    requested: NextBoot,
    resume: Option<Screen>,
) -> u8 {
    if requested != NextBoot::LocalProbe {
        return 0;
    }
    if resume != Some(Screen::Charger) {
        return button_logic::DEFAULT_THRESHOLD;
    }
    for _ in 0..button_logic::DEFAULT_THRESHOLD {
        Timer::after_millis(u64::from(button_logic::POLL_MS)).await;
        if inputs.iter().any(InputPin::is_low) {
            return button_logic::DEFAULT_THRESHOLD;
        }
    }
    0
}

/// Navigation is retained even when a press and release both finish during
/// a frame. Only a potential settings rollover waits for display/I2C idle.
#[embassy_executor::task]
pub async fn button_task(
    inputs: [InputPin; 4],
    mut store: settings_store::Store,
    saved: firmware_core::settings::Settings,
    // What the previous boot asked this one to be, and the screen it opens on.
    requested: NextBoot,
    resume: Option<Screen>,
    mut interrupted_scan: Option<ScanCheckpoint>,
    mut release_keys: u8,
) {
    // `pd-boot-diagnostic`: open on the PD page so the state before a
    // source Hard Reset is on screen (docs/SAFETY.md).
    // `cable-log`: a panic/fault/hang record from the previous boot opens the
    // PD page, which shows it, so no navigation is needed after a freeze.
    #[cfg(feature = "cable-log")]
    let fatal = flash_log::LAST
        .lock(|cell| cell.get())
        .and_then(|last| last.record)
        .is_some_and(|record| record.error >= flash_log::PANIC);
    #[cfg(not(feature = "cable-log"))]
    let fatal = false;
    let diagnostic = cfg!(feature = "pd-boot-diagnostic") || fatal;
    let mut navigation = if diagnostic {
        button_logic::Navigation::new(Page::Groups(Tab::detail(Detail::Pd)), saved)
    } else if let Some(screen) = resume {
        button_logic::Navigation::new(Page::resume(screen, requested.silent()), saved)
    } else {
        button_logic::Navigation::new(Page::default(), saved)
    };
    // An interrupted full scan may still have OK held at power-up. Its
    // confirmation must be a fresh press. Any key also vetoes auto-retry.
    // RSTF0 bit 0 (power-on) must stand alone for scan recovery.
    const POWER_ON: u16 = 1;
    let mut recovery = match resume {
        _ if requested != NextBoot::LocalProbe || diagnostic => RecoveryStatus::Ineligible,
        Some(Screen::Scp | Screen::Fcp) => RecoveryStatus::WaitingForPort,
        _ if crate::reset_flags() != POWER_ON => RecoveryStatus::ResetFlags,
        None => RecoveryStatus::NotCleared,
        Some(Screen::Charger) if interrupted_scan.is_some_and(ScanCheckpoint::early_qc) => {
            if release_keys == 0 {
                RecoveryStatus::WaitingForPort
            } else {
                RecoveryStatus::BootKey
            }
        }
        _ => RecoveryStatus::Ineligible,
    };
    let input_sender = &BUTTON_STATE;
    let mut release = QC_STATUS.updates();
    let mut orientation_updates = ORIENTATION.updates();
    let mut sensed_rotation = Orientation::Normal;
    let mut rotation = saved.rotation;
    let mut screen_timeout = saved.screen_timeout;
    let mut screen_idle = button_logic::ScreenIdle::default();
    // A PD restart must not race a legacy transaction or line shutdown.
    let mut restart_pending = false;
    let mut log_enabled = saved.log_enabled;
    let mut previous = Instant::now();
    let mut gap = WindowPeak::new(&BUTTON_GAP_MS);
    loop {
        let now = Instant::now();
        gap.add(now, now.duration_since(previous).as_millis() as u32);
        previous = now;
        if let Some(tilted) = orientation_updates.next() {
            sensed_rotation = tilted;
        }
        let mut raw = inputs.iter().enumerate().fold(0u8, |mask, (index, pin)| {
            mask | (u8::from(pin.is_low()) << index)
        });
        // The arrows follow the screen: turned over, the viewer's left button
        // is the Right one.
        if screen_orientation(rotation, sensed_rotation) == Orientation::Inverted {
            raw = button_logic::swap_arrows(raw);
        }
        // Before anything acts on a key: one that lights the screen does only that.
        raw = screen_idle.update(raw, now.as_millis(), screen_timeout);
        if raw != 0 {
            if navigation.cancel_recovery() {
                // An OK that stopped identification cannot start a full scan.
                recovery = RecoveryStatus::KeyCancelled;
                release_keys = button_logic::DEFAULT_THRESHOLD;
            } else if recovery == RecoveryStatus::WaitingForPort {
                recovery = RecoveryStatus::KeyBeforeQuiet;
            }
        }
        if release_keys > 0 {
            release_keys = if raw == 0 {
                release_keys - 1
            } else {
                button_logic::DEFAULT_THRESHOLD
            };
            raw = 0;
        }
        // Selecting needs a sink session that has received the charger's offer.
        let (silent, restarting_pd, settled) = with_observation(|observation| {
            if !observation.can_retry_probe() {
                if navigation.cancel_recovery() {
                    recovery = RecoveryStatus::PortChanged;
                }
            } else if recovery == RecoveryStatus::WaitingForPort && release_keys == 0 {
                navigation.retry_probe(interrupted_scan);
                recovery = RecoveryStatus::Attempted;
            }
            navigation
                .set_selectable(observation.spr.is_some() && observation.capabilities.is_some());
            navigation.set_passthrough(observation.pc13_high == Some(true));
            navigation.set_cable_test(observation.listen.is_some(), observation.cable_test);
            (
                observation.quick_charge && observation.phase == crate::pd::Phase::Hold,
                observation.quick_charge && observation.phase == crate::pd::Phase::Negotiating,
                observation.silent_settled,
            )
        })
        .unwrap_or_default();
        let status = QC_STATUS.get();
        // Keep the request across the charger's PD retries. Once D− entry
        // succeeds, a new attachment must not repeat this standalone probe.
        let reading = matches!(
            status,
            Some(
                qc_drive::Status::Scp(_, single_wire_drive::Status::Reading)
                    | qc_drive::Status::Fcp(_, single_wire_drive::Status::Reading)
                    | qc_drive::Status::Afc(_, single_wire_drive::Status::Reading)
            )
        );
        navigation.set_silent(silent, settled || reading);
        if let Some((_, view)) = DETAIL_VIEW.get() {
            navigation.set_list_end(view.end);
        }
        navigation.set_mean(METER_MEAN.get().flatten());
        let status = status.filter(|status| !navigation.wait_for_pd_end(*status));
        // The scan's Quick Charge part ends with the probe's result.
        let scan_end = match status {
            Some(qc_drive::Status::Detected(report)) => {
                navigation.finish_probe(report);
                navigation.finish_scan(QcFindings::Detected(report))
            }
            Some(qc_drive::Status::Failed(failure)) => {
                navigation.fail_probe();
                navigation.finish_scan(QcFindings::Failed(failure))
            }
            Some(qc_drive::Status::Scp(
                attempt,
                single_wire_drive::Status::Detected(single_wire_drive::Adapter::Scp(adapter)),
            )) => {
                navigation.set_scp_adapter(attempt, adapter);
                navigation.finish_scp(attempt, ScpFindings::Confirmed)
            }
            Some(qc_drive::Status::Fcp(
                attempt,
                single_wire_drive::Status::Detected(single_wire_drive::Adapter::Fcp(adapter)),
            )) => navigation.finish_fcp(attempt, FcpFindings::detected(adapter), Some(adapter)),
            Some(qc_drive::Status::Fcp(attempt, single_wire_drive::Status::Failed(failure))) => {
                navigation.fail_fcp_output(attempt);
                navigation.finish_fcp(attempt, FcpFindings::failed(failure), None)
            }
            Some(qc_drive::Status::Afc(
                attempt,
                single_wire_drive::Status::Detected(single_wire_drive::Adapter::Afc(_)),
            )) => navigation.finish_afc(attempt, AfcFindings::Detected),
            Some(qc_drive::Status::Afc(attempt, single_wire_drive::Status::AfcScanned(report))) => {
                navigation.finish_afc(attempt, AfcFindings::Scanned(report))
            }
            Some(qc_drive::Status::Afc(attempt, single_wire_drive::Status::Failed(failure))) => {
                navigation.fail_afc_output(attempt);
                navigation.finish_afc(
                    attempt,
                    if failure.absent(single_wire_drive::Protocol::Afc) {
                        AfcFindings::Absent
                    } else {
                        AfcFindings::Unverified
                    },
                )
            }
            Some(qc_drive::Status::Scp(attempt, single_wire_drive::Status::Failed(failure))) => {
                navigation.fail_scp_output(attempt);
                navigation.finish_scp(attempt, ScpFindings::failed(failure))
            }
            _ => None,
        };
        // Once handed off, don't start another trigger during the voltage
        // checks. A failed restart leaves navigation and snapshots available.
        let raw = if restart_pending || restarting_pd {
            0
        } else {
            raw
        };
        let phase = QC_PHASE.try_take();
        let (mut input, command) = navigation.update_with_vbus(raw, phase, || {
            let (at, mv) = crate::METER_VBUS.get()?;
            // Allow one missed meter period, never a stale reading after a stall.
            mv.filter(|_| at.elapsed() <= crate::METER_READ_PERIOD * 2)
        });
        if matches!(input.scan, ChargerScan::Running { .. }) || input.scan_restart_pending() {
            interrupted_scan = None;
        }
        input.interrupted_scan = interrupted_scan;
        input.recovery = recovery;
        input.release_keys = release_keys != 0;
        input.screen_off = screen_idle.is_off();
        let command = scan_end.or(command);
        rotation = input.settings.rotation;
        screen_timeout = input.settings.screen_timeout;
        let log_changed = log_enabled != input.settings.log_enabled;
        log_enabled = input.settings.log_enabled;
        // Save once editing finishes, or before a restart. The recording
        // shortcut saves its own switch even while another value is being edited.
        let restart = command == Some(firmware_core::buttons::PdCommand::Restart);
        restart_pending |= restart;
        let save_settings = !input.page.editing() || restart_pending;
        if save_settings || log_changed {
            let settings = if save_settings {
                input.settings
            } else {
                store.with_log_enabled(log_enabled)
            };
            // Take the display first so a slow frame never holds the I2C
            // lease. Ordinary appends don't wait for either peripheral.
            let idle = if store.may_erase(settings) {
                Some((crate::panel::pause().await, crate::bus::I2C3.lock().await))
            } else {
                None
            };
            store.save(settings);
            drop(idle);
            SETTINGS_SAVE.send_changed(store.status());
        }
        input_sender.send_changed(input);
        // A cancellation or failed save must also wake the line task. A
        // failed write leaves the previous verified marker, not a retry.
        if phase.is_some() {
            QC_PHASE_HANDLED.signal(());
        }
        if restart {
            // Discard any status from before withdrawing the trigger, even
            // one sent while saving settings. A cached Off may be stale.
            release.next();
        }
        let command = if restart_pending {
            // Recheck even while waiting for line shutdown. A failed save
            // cancels the restart rather than booting into stale settings.
            if store.status() != settings_store::Status::Saved {
                restart_pending = false;
                None
            } else if release.next() != Some(qc_drive::Status::Off) {
                None
            } else {
                restart_pending = false;
                Some(firmware_core::buttons::PdCommand::Restart)
            }
        } else {
            command
        };
        // Coalesce preview steps, reserve room for Confirm/queries, and never
        // drop Restart; only mark QueryCable once the queue accepts it.
        if let Some(command) = command
            && PD_COMMANDS.send(command)
            && command == firmware_core::buttons::PdCommand::QueryCable
        {
            CABLE_ASKED.store(true, Ordering::Relaxed);
        }
        Timer::after_millis(u64::from(button_logic::POLL_MS)).await;
    }
}
