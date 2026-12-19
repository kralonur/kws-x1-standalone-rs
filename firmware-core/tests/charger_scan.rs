//! Regression: a Charger-page test on a non-PD source must return to Charger
//! info on success or failure, not open the QC trigger's voltage selector.
use firmware_core::afc::{ScanReport, VoltageCheck};
use firmware_core::buttons::{
    BACK, DEFAULT_THRESHOLD, Detail, Input, Navigation, OK, Open, POLL_MS, Page, PdCommand, QcPage,
    QcTarget, Tab,
};
use firmware_core::settings::{
    AfcFindings, FcpFindings, NextBoot, QcFindings, ScpFindings, Screen, Settings,
};
use qc_protocol::detect::Report;
use qc_protocol::qc2::Failure;

const CHARGER: Page = Page::Tabs(Tab::detail(Detail::Charger));
const REPORT: Report = Report {
    v9: true,
    v12: true,
    v20: false,
    steps: false,
};

fn hold_ok(nav: &mut Navigation) -> (Input, Option<PdCommand>) {
    // The public UI's long-press gesture, including debounce and release.
    const HOLD_MS: u32 = 600;
    let mut input = Input::default();
    let mut command = None;
    for (pressed, samples) in [(OK, HOLD_MS / POLL_MS), (0, u32::from(DEFAULT_THRESHOLD))] {
        for _ in 0..samples {
            let (update, next) = nav.update(pressed);
            input = update;
            command = next.or(command);
        }
    }
    (input, command)
}

fn local_scan() -> Navigation {
    let mut nav = Navigation::new(CHARGER, Settings::default());
    let (input, command) = hold_ok(&mut nav);
    assert_eq!(command, None);
    assert_eq!(input.page, Page::Open(Open::Probe(QcPage::Charger)));
    assert_eq!(input.qc_request(), Some(QcTarget::Detect));
    nav
}

#[test]
fn non_pd_success_returns_to_charger_without_a_restart_or_voltage_selection() {
    let mut nav = local_scan();
    // Match the application's result delivery order.
    nav.finish_probe(REPORT);
    assert_eq!(nav.finish_scan(QcFindings::Detected(REPORT)), None);
    let input = nav.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Scp));
    assert_eq!(
        nav.finish_scp(input.scp_attempt, ScpFindings::Confirmed),
        None
    );
    // FCP follows SCP in the same boot.
    let input = nav.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Fcp));
    assert_eq!(input.qc_request(), Some(QcTarget::Fcp(input.fcp_attempt)));
    assert_eq!(
        nav.finish_fcp(input.fcp_attempt, FcpFindings::Absent, None),
        None
    );
    // AFC is the last stage.
    let input = nav.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Afc));
    assert_eq!(
        input.qc_request(),
        Some(QcTarget::AfcScan(input.afc_attempt))
    );
    assert_eq!(nav.finish_afc(input.afc_attempt, AfcFindings::Absent), None);
    let (input, command) = nav.update(0);
    assert_eq!(command, None);
    assert_eq!(input.page, CHARGER);
    assert_eq!(input.qc_request(), None);
    assert_eq!(input.qc.report(), Some(REPORT));
    assert_eq!(input.settings.fcp_findings, Some(FcpFindings::Absent));
    assert_eq!(input.settings.afc_findings, Some(AfcFindings::Absent));
    // The next plug-in opens on the default page, not back on Charger.
    assert_eq!(input.settings.next_boot, NextBoot::Normal);
    assert_eq!(input.settings.resume, None);
}

#[test]
fn non_pd_failure_also_returns_to_charger_and_releases_the_probe() {
    for failure in [Failure::NotDcp, Failure::NoEntry] {
        let mut nav = local_scan();
        nav.fail_probe();
        assert_eq!(nav.finish_scan(QcFindings::Failed(failure)), None);
        let input = nav.update(0).0;
        assert_eq!(
            nav.finish_scp(input.scp_attempt, ScpFindings::Unverified),
            None
        );
        let input = nav.update(0).0;
        assert_eq!(
            nav.finish_fcp(input.fcp_attempt, FcpFindings::Unverified, None),
            None
        );
        let input = nav.update(0).0;
        assert_eq!(
            nav.finish_afc(input.afc_attempt, AfcFindings::Unverified),
            None
        );
        let (input, command) = nav.update(0);
        assert_eq!(command, None);
        assert_eq!(input.page, CHARGER);
        assert_eq!(input.qc_request(), None);
    }
}

#[test]
fn back_cancels_the_local_probe_on_the_charger_page() {
    let mut nav = local_scan();
    for _ in 0..DEFAULT_THRESHOLD {
        let (_, command) = nav.update(BACK);
        assert_eq!(command, None);
    }
    let (input, command) = nav.update(0);
    assert_eq!(command, None);
    assert_eq!(input.page, CHARGER);
    assert_eq!(input.qc_request(), None);
}

// Canceling a rescan before AFC runs must not restore selectable adapter
// evidence that the new scan already discarded.
#[test]
fn cancelled_rescan_discards_the_previous_afc_adapter() {
    let mut nav = local_scan();
    nav.finish_scan(QcFindings::Detected(REPORT));
    let input = nav.update(0).0;
    nav.finish_scp(input.scp_attempt, ScpFindings::Absent);
    let input = nav.update(0).0;
    nav.finish_fcp(input.fcp_attempt, FcpFindings::Absent, None);
    let input = nav.update(0).0;
    nav.finish_afc(input.afc_attempt, AfcFindings::Detected);
    assert!(nav.update(0).0.afc_adapter.is_some());

    hold_ok(&mut nav);
    nav.finish_scan(QcFindings::Detected(REPORT));
    for _ in 0..DEFAULT_THRESHOLD {
        nav.update(BACK);
    }
    let input = nav.update(0).0;
    assert_eq!(input.page, CHARGER);
    assert_eq!(input.settings.afc_findings, None);
    assert_eq!(input.afc_adapter, None);
    assert_eq!(input.qc_request(), None);
}

fn silent_scan() -> Navigation {
    let mut nav = Navigation::new(CHARGER, Settings::default());
    nav.set_selectable(true);
    nav.set_cable_test(true, false);
    let saved = hold_ok(&mut nav).0.settings;
    let mut nav = Navigation::new(Page::resume(saved.resume.unwrap(), true), saved);
    nav.set_silent(true, false);
    nav
}

// An early D− timeout must not permanently skip QC while the source can
// still be offering PD. No voltage request is authorized during the wait.
#[test]
fn early_no_entry_in_a_silent_scan_releases_the_lines_before_one_retry() {
    let mut nav = silent_scan();
    // Neither a missing initial short nor a late timeout warrants a retry.
    for (settled, failure) in [(false, Failure::NotDcp), (true, Failure::NoEntry)] {
        let mut other = nav;
        other.set_silent(true, settled);
        other.finish_scan(QcFindings::Failed(failure));
        assert!(matches!(
            other.update(0).0.qc_request(),
            Some(QcTarget::Scp(_))
        ));
    }

    let missed = QcFindings::Failed(Failure::NoEntry);
    nav.finish_scan(missed);
    let waiting = nav.update(0).0;
    assert_eq!(waiting.qc_request(), None);
    assert_eq!(waiting.page, Page::resume(Screen::Qc2, true));
    assert_eq!(waiting.settings.resume, Some(Screen::Qc2));
    assert_eq!(waiting.settings.qc_findings, Some(missed));

    // The old failed status can be sampled again. Neither it nor an
    // early Off can rearm QC or start SCP.
    nav.finish_scan(missed);
    nav.qc_released();
    assert_eq!(nav.update(0).0.qc_request(), None);
    let mut cancelled = nav;
    for _ in 0..DEFAULT_THRESHOLD {
        cancelled.update(BACK);
    }
    let stopped = cancelled.update(0).0;
    assert_eq!(stopped.settings.next_boot, NextBoot::Normal);
    assert_eq!(stopped.qc_request(), None);

    nav.set_silent(true, true);
    nav.finish_scan(missed);
    assert_eq!(nav.update(0).0.qc_request(), None);
    nav.qc_released();
    let retry = nav.update(0).0;
    assert_eq!(retry.qc_request(), Some(QcTarget::Detect));
    assert_eq!(retry.settings.resume, Some(Screen::Scp));
    nav.finish_probe(REPORT);
    nav.finish_scan(QcFindings::Detected(REPORT));
    let scp = nav.update(0).0;
    assert_eq!(scp.settings.qc_findings, Some(QcFindings::Detected(REPORT)));
    assert!(matches!(scp.qc_request(), Some(QcTarget::Scp(_))));
}

// A source restart must not spend the retry during another PD offer.
// A second restart must not trap the meter in the countdown.
#[test]
fn power_loss_can_resume_the_qc_wait_only_once() {
    let mut nav = silent_scan();
    let missed = QcFindings::Failed(Failure::NoEntry);
    nav.finish_scan(missed);
    let waiting = nav.update(0).0;
    let saved = Settings::decode(waiting.settings.persistent().encode()).unwrap();
    let mut rebooted = Navigation::new(Page::resume(saved.resume.unwrap(), true), saved);
    rebooted.set_silent(true, false);
    rebooted.qc_released();
    let resumed = rebooted.update(0).0;
    assert_eq!(resumed.qc_request(), None);
    assert_eq!(resumed.page, waiting.page);
    assert_eq!(resumed.settings.resume, Some(Screen::Scp));
    let mut interrupted = Navigation::new(Page::resume(Screen::Scp, true), resumed.settings);
    assert!(matches!(
        interrupted.update(0).0.qc_request(),
        Some(QcTarget::Scp(_))
    ));

    rebooted.set_silent(true, true);
    rebooted.qc_released();
    assert_eq!(rebooted.update(0).0.qc_request(), Some(QcTarget::Detect));
    rebooted.finish_scan(missed);
    let failed = rebooted.update(0).0;
    assert_eq!(failed.settings.qc_findings, Some(missed));
    assert!(matches!(failed.qc_request(), Some(QcTarget::Scp(_))));
}

#[test]
fn pd_full_scan_still_restarts_into_its_pd_stage() {
    let mut nav = Navigation::new(CHARGER, Settings::default());
    nav.set_selectable(true);
    let (input, command) = hold_ok(&mut nav);
    assert_eq!(command, Some(PdCommand::Restart));
    assert_eq!(
        input.settings.next_boot,
        NextBoot::ScanQuickCharge {
            then_cable_test: false
        }
    );
    // If the reset stalls, QC must wait for the saved PD-silent boot.
    assert_eq!(input.page, CHARGER);
    assert_eq!(input.qc_request(), None);
    let page = Page::resume(
        input.settings.resume.unwrap(),
        input.settings.next_boot.silent(),
    );
    let mut resumed = Navigation::new(page, input.settings);
    resumed.set_silent(true, false);
    assert_eq!(resumed.update(0).0.qc_request(), Some(QcTarget::Detect));
    resumed.finish_probe(REPORT);
    assert_eq!(resumed.finish_scan(QcFindings::Detected(REPORT)), None);
    let input = resumed.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Scp));
    assert_eq!(
        resumed.finish_scp(input.scp_attempt, ScpFindings::Confirmed),
        None
    );
    let input = resumed.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Fcp));
    // A source restart during the FCP stage resumes it.
    assert_eq!(input.settings.resume, Some(Screen::Fcp));
    let found = FcpFindings::Detected {
        max_mv: 12_000,
        max_power_mw: Some(18_000),
    };
    assert_eq!(resumed.finish_fcp(input.fcp_attempt, found, None), None);
    let input = resumed.update(0).0;
    assert_eq!(input.page, Page::Open(Open::Afc));
    // A source restart during the AFC stage resumes it.
    assert_eq!(input.settings.resume, Some(Screen::Afc));
    assert_eq!(
        input.qc_request(),
        Some(QcTarget::AfcScan(input.afc_attempt))
    );

    // Keep partial evidence, but never start the PD phase if AFC shutdown
    // could not confirm that the rail returned to 5 V.
    for (report, command, next_boot, resume) in [
        (
            ScanReport {
                v9: VoltageCheck::NotVerified,
                v12: VoltageCheck::Verified,
                restore_failed: false,
            },
            Some(PdCommand::Restart),
            NextBoot::ScanPd,
            Some(Screen::Charger),
        ),
        (
            ScanReport {
                v9: VoltageCheck::Verified,
                v12: VoltageCheck::NotTested,
                restore_failed: true,
            },
            None,
            NextBoot::Normal,
            None,
        ),
    ] {
        let mut resumed = resumed;
        let afc = AfcFindings::Scanned(report);
        assert_eq!(resumed.finish_afc(input.afc_attempt, afc), command);
        let (input, _) = resumed.update(0);
        assert_eq!(input.page, CHARGER);
        assert_eq!(input.qc_request(), None);
        assert_eq!(input.settings.fcp_findings, Some(found));
        assert_eq!(input.settings.afc_findings, Some(afc));
        assert_eq!(input.afc_adapter.is_some(), !report.restore_failed);
        assert_eq!(input.settings.next_boot, next_boot);
        assert_eq!(input.settings.resume, resume);
        assert_eq!(
            input.settings.qc_findings,
            Some(QcFindings::Detected(REPORT))
        );
    }
}

// Back must wait for fresh VBUS evidence, even if cancellation races AFC entry.
#[test]
fn cancelling_afc_waits_for_recovery_before_restarting_pd() {
    let settings = Settings {
        next_boot: NextBoot::ScanQuickCharge {
            then_cable_test: true,
        },
        resume: Some(Screen::Afc),
        ..Settings::default()
    };
    let mut nav = Navigation::new(Page::Open(Open::Afc), settings);
    nav.set_silent(true, true);
    for _ in 0..DEFAULT_THRESHOLD {
        assert_eq!(nav.update(BACK).1, None);
    }
    let (input, command) = nav.update(0);
    assert_eq!(command, None);
    assert_eq!(input.settings.next_boot, NextBoot::Normal);
    assert_eq!(input.settings.resume, None);
    assert_eq!(
        input.qc_request(),
        Some(QcTarget::AfcCancel(input.afc_attempt))
    );
    assert_eq!(nav.finish_afc(input.afc_attempt, AfcFindings::Absent), None);
    assert_eq!(nav.update(0).0.qc_request(), input.qc_request());
    for restore_failed in [false, true] {
        let mut nav = nav;
        let findings = AfcFindings::Scanned(ScanReport {
            restore_failed,
            ..ScanReport::default()
        });
        assert_eq!(
            nav.finish_afc(input.afc_attempt, findings),
            (!restore_failed).then_some(PdCommand::Restart)
        );
        let input = nav.update(0).0;
        assert_eq!(input.page, CHARGER);
        assert_eq!(
            input.settings.afc_findings,
            restore_failed.then_some(findings)
        );
        assert_eq!(input.afc_adapter, None);
        assert_eq!(input.qc_request(), None);
    }
}

#[test]
fn a_manual_qc_probe_still_opens_its_trigger_controls() {
    let mut nav = Navigation::new(Page::Open(Open::Probe(QcPage::Qc2)), Settings::default());
    nav.finish_probe(REPORT);
    let (input, _) = nav.update(0);
    assert!(matches!(input.page, Page::Open(Open::Qc2(_))));
}

// Regression: booting in passthrough must clear any saved Quick Charge or
// full-scan restart so switching back to sink mode later never auto-runs a
// voltage-raising QC probe.
#[test]
fn passthrough_clears_pending_qc_and_scan_boots() {
    for (next_boot, screen) in [
        (NextBoot::QuickCharge, Screen::Qc2),
        (
            NextBoot::ScanQuickCharge {
                then_cable_test: false,
            },
            Screen::Qc2,
        ),
        (
            NextBoot::ScanQuickCharge {
                then_cable_test: true,
            },
            Screen::Scp,
        ),
    ] {
        let saved = Settings {
            next_boot,
            resume: Some(screen),
            qc_findings: Some(QcFindings::Detected(REPORT)),
            ..Settings::default()
        };
        let mut nav = Navigation::new(Page::resume(screen, next_boot.silent()), saved);
        nav.set_passthrough(true);
        let (input, command) = nav.update(0);
        assert_eq!(command, None);
        assert_eq!(input.page, Page::default());
        assert_eq!(input.qc_request(), None);
        assert_eq!(input.settings.next_boot, NextBoot::Normal);
        assert_eq!(input.settings.resume, None);
        assert!(!input.page.editing());
        if matches!(next_boot, NextBoot::ScanQuickCharge { .. }) {
            assert_eq!(input.settings.qc_findings, None);
        }
    }
}

// Regression: once a PD-silent QC probe finishes, the persisted Quick Charge
// boot must clear immediately and must not be blocked from saving by the
// open QC voltage selector screen.
#[test]
fn finished_qc_probe_clears_persisted_boot_and_allows_saving() {
    for screen in [Screen::Qc2, Screen::Qc3] {
        let saved = Settings {
            next_boot: NextBoot::QuickCharge,
            resume: Some(screen),
            ..Settings::default()
        };
        let mut nav = Navigation::new(Page::resume(screen, true), saved);
        nav.set_silent(true, false);
        nav.finish_probe(REPORT);
        let (input, command) = nav.update(0);
        assert_eq!(command, None);
        assert_eq!(input.settings.next_boot, NextBoot::Normal);
        assert_eq!(input.settings.resume, None);
        assert!(!input.page.editing());
    }
}

// Regression: cancelling a silent QC probe with Back clears the persisted
// Quick Charge boot, and a local non-PD Charger scan never persists
// ScanQuickCharge to flash.
#[test]
fn back_and_local_charger_scan_do_not_leak_persisted_qc_boots() {
    let saved = Settings {
        next_boot: NextBoot::QuickCharge,
        resume: Some(Screen::Qc2),
        ..Settings::default()
    };
    let mut nav = Navigation::new(Page::resume(Screen::Qc2, true), saved);
    nav.set_silent(true, false);
    for _ in 0..DEFAULT_THRESHOLD {
        nav.update(BACK);
    }
    let input = nav.update(0).0;
    assert_eq!(input.page, Page::Tabs(Tab::Qc2));
    assert_eq!(input.settings.next_boot, NextBoot::Normal);
    assert_eq!(input.settings.resume, None);
    assert_eq!(input.qc_request(), None);

    let mut local = local_scan();
    local.finish_probe(REPORT);
    local.finish_scan(QcFindings::Detected(REPORT));
    let scp = local.update(0).0;
    assert_eq!(scp.page, Page::Open(Open::Scp));
    assert_eq!(scp.settings.next_boot, NextBoot::Normal);
    assert_eq!(scp.settings.resume, None);
    local.finish_scp(scp.scp_attempt, ScpFindings::Absent);
    let fcp = local.update(0).0;
    assert_eq!(fcp.page, Page::Open(Open::Fcp));
    assert_eq!(fcp.settings.next_boot, NextBoot::Normal);
    assert_eq!(fcp.settings.resume, None);
    local.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None);
    let afc = local.update(0).0;
    assert_eq!(afc.page, Page::Open(Open::Afc));
    assert_eq!(afc.settings.next_boot, NextBoot::Normal);
    assert_eq!(afc.settings.resume, None);
}

// Regression: stale attempt IDs must never advance an active scan stage or
// overwrite findings from the current stage.
#[test]
fn stale_stage_results_do_not_advance_charger_scan() {
    let mut nav = local_scan();
    nav.finish_scan(QcFindings::Detected(REPORT));
    let scp = nav.update(0).0;
    let stale_scp = scp.scp_attempt.wrapping_sub(1);
    assert_eq!(nav.finish_scp(stale_scp, ScpFindings::Confirmed), None);
    assert_eq!(nav.update(0).0.page, Page::Open(Open::Scp));

    assert_eq!(nav.finish_scp(scp.scp_attempt, ScpFindings::Absent), None);
    let fcp = nav.update(0).0;
    assert_eq!(fcp.page, Page::Open(Open::Fcp));
    let stale_fcp = fcp.fcp_attempt.wrapping_sub(1);
    assert_eq!(nav.finish_fcp(stale_fcp, FcpFindings::Absent, None), None);
    assert_eq!(nav.update(0).0.page, Page::Open(Open::Fcp));

    assert_eq!(
        nav.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None),
        None
    );
    let afc = nav.update(0).0;
    assert_eq!(afc.page, Page::Open(Open::Afc));
    let stale_afc = afc.afc_attempt.wrapping_sub(1);
    assert_eq!(nav.finish_afc(stale_afc, AfcFindings::Detected), None);
    assert_eq!(nav.update(0).0.page, Page::Open(Open::Afc));
    assert_eq!(nav.update(0).0.afc_adapter, None);
}

// Regression: cancelling a local (non-PD) scan during AFC must still wait for
// safe 5 V confirmation without ever restarting into PD, and must surface
// restore_failed if VBUS did not return to 5 V.
#[test]
fn cancelling_local_afc_waits_for_safe_vbus_without_restarting_pd() {
    let mut nav = local_scan();
    nav.finish_scan(QcFindings::Detected(REPORT));
    let scp = nav.update(0).0;
    nav.finish_scp(scp.scp_attempt, ScpFindings::Absent);
    let fcp = nav.update(0).0;
    nav.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None);
    let afc = nav.update(0).0;
    assert_eq!(afc.page, Page::Open(Open::Afc));

    for _ in 0..DEFAULT_THRESHOLD {
        assert_eq!(nav.update(BACK).1, None);
    }
    let cancelling = nav.update(0).0;
    assert_eq!(
        cancelling.qc_request(),
        Some(QcTarget::AfcCancel(afc.afc_attempt))
    );
    // Pre-Back detection failure cannot end cancellation early.
    assert_eq!(nav.finish_afc(afc.afc_attempt, AfcFindings::Absent), None);
    assert_eq!(
        nav.update(0).0.qc_request(),
        Some(QcTarget::AfcCancel(afc.afc_attempt))
    );

    for restore_failed in [false, true] {
        let mut nav = nav;
        let findings = AfcFindings::Scanned(ScanReport {
            restore_failed,
            ..ScanReport::default()
        });
        assert_eq!(nav.finish_afc(afc.afc_attempt, findings), None);
        let done = nav.update(0).0;
        assert_eq!(done.page, CHARGER);
        assert_eq!(done.qc_request(), None);
        assert_eq!(done.afc_adapter, None);
        assert_eq!(
            done.settings.afc_findings,
            restore_failed.then_some(findings)
        );
        assert_eq!(done.settings.next_boot, NextBoot::Normal);
    }
}

// Regression: a live PD session taking ownership aborts an in-RAM local scan
// so its probe does not stay locked on screen or resume later.
#[test]
fn pd_becoming_active_aborts_local_scan() {
    let mut nav = local_scan();
    nav.set_selectable(true);
    assert_eq!(nav.update(0).0.page, CHARGER);
    nav.set_selectable(false);
    assert_eq!(nav.update(0).0.qc_request(), None);

    let mut nav = local_scan();
    nav.finish_scan(QcFindings::Detected(REPORT));
    assert_eq!(nav.update(0).0.page, Page::Open(Open::Scp));

    nav.set_selectable(true);
    let after = nav.update(0).0;
    assert!(!after.wire_scanning());
    assert_eq!(after.qc_request(), None);
    assert_eq!(after.page, Page::Tabs(Tab::Scp));
}
