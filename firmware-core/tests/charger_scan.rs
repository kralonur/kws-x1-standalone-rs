//! Regression: a Charger-page test on a non-PD source must return to Charger
//! info on success or failure, not open the QC trigger's voltage selector.
use firmware_core::afc::{ScanReport, VoltageCheck};
use firmware_core::buttons::{
    BACK, DEFAULT_THRESHOLD, Detail, Input, LEFT, Navigation, OK, Open, POLL_MS, Page, PdCommand,
    QcPage, QcTarget, RIGHT, Tab,
};
use firmware_core::charger_scan::SILENT_STARTS;
use firmware_core::qc::Status;
use firmware_core::settings::{
    AfcFindings, FcpFindings, NextBoot, QcFindings, ScpFindings, Screen, Settings,
};
use firmware_core::single_wire::{Failure as WireFailure, Status as Wire};
use qc_protocol::detect::Report;
use qc_protocol::qc2::Failure;

const CHARGER: Page = Page::Tabs(Tab::detail(Detail::Charger));
/// Long enough to pass the 500 ms OK hold and debounce, in milliseconds.
const HOLD_MS: u32 = 600;
const REPORT: Report = Report {
    v9: true,
    v12: true,
    v20: false,
    steps: false,
};

fn hold_ok(nav: &mut Navigation) -> (Input, Option<PdCommand>) {
    // The public UI's long-press gesture, including debounce and release.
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

// If the divider transition cuts power while OK is still down, the next
// boot must veto recovery. Don't drive or arm a checkpoint until release.
#[test]
fn local_scan_waits_for_a_clean_release_before_qc() {
    let mut nav = Navigation::new(CHARGER, Settings::default());
    for _ in 0..HOLD_MS / POLL_MS {
        let (input, command) = nav.update_with_vbus(OK, None, || Some(5100));
        assert_eq!(command, None);
        assert_eq!(input.qc_request(), None);
        assert_eq!(input.settings.next_boot, NextBoot::Normal);
    }
    for key in [BACK, OK | RIGHT] {
        let mut mixed = nav;
        for raw in [key, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                assert_eq!(mixed.update(raw).0.qc_request(), None);
            }
        }
    }
    let mut cancelled = nav;
    cancelled.set_selectable(true);
    cancelled.set_selectable(false);
    for _ in 0..DEFAULT_THRESHOLD {
        assert_eq!(cancelled.update(0).0.qc_request(), None);
    }
    // A bounce restarts the same three-sample debounce as an ordinary tap.
    let short_release = |nav: &mut Navigation| {
        for _ in 1..DEFAULT_THRESHOLD {
            assert_eq!(nav.update(0).0.qc_request(), None);
        }
    };
    short_release(&mut nav);
    assert_eq!(nav.update(OK).0.qc_request(), None);
    short_release(&mut nav);
    let started = nav.update_with_vbus(0, None, || Some(5100)).0;
    assert_eq!(started.qc_request(), Some(QcTarget::Detect));
    assert_eq!(started.settings.next_boot, NextBoot::LocalProbe);
    assert!(started.settings.scan_checkpoint.is_some());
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
    let start = nav.update_with_vbus(0, None, || Some(5000)).0;
    assert!(start.settings.scan_checkpoint.is_some());
    for _ in 0..DEFAULT_THRESHOLD {
        let (_, command) = nav.update(BACK);
        assert_eq!(command, None);
    }
    let (input, command) = nav.update(0);
    assert_eq!(command, None);
    assert_eq!(input.page, CHARGER);
    assert_eq!(input.qc_request(), None);
    assert_eq!(input.settings.next_boot, NextBoot::Normal);
    assert_eq!(input.settings.resume, None);
    assert_eq!(input.settings.scan_checkpoint, None);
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

/// Deliver a line status as the firmware's button task does.
fn deliver(nav: &mut Navigation, status: Status) -> Input {
    if !nav.wait_for_pd_end(status) {
        match status {
            Status::Failed(failure) => {
                nav.fail_probe();
                nav.finish_scan(QcFindings::Failed(failure));
            }
            Status::Detected(report) => {
                nav.finish_probe(report);
                nav.finish_scan(QcFindings::Detected(report));
            }
            Status::Scp(attempt, Wire::Failed(failure)) => {
                nav.fail_scp_output(attempt);
                nav.finish_scp(attempt, ScpFindings::failed(failure));
            }
            Status::Fcp(attempt, Wire::Failed(failure)) => {
                nav.fail_fcp_output(attempt);
                nav.finish_fcp(attempt, FcpFindings::failed(failure), None);
            }
            Status::Afc(attempt, Wire::Failed(_)) => {
                nav.fail_afc_output(attempt);
                nav.finish_afc(attempt, AfcFindings::Absent);
            }
            _ => {}
        }
    }
    nav.update(0).0
}

/// D− stays high in the probe that `target` runs.
fn miss(target: QcTarget) -> Status {
    let failed = Wire::Failed(WireFailure::NoRelease);
    match target {
        QcTarget::Detect => Status::Failed(Failure::NoEntry),
        QcTarget::Scp(attempt) => Status::Scp(attempt, failed),
        QcTarget::Fcp(attempt) => Status::Fcp(attempt, failed),
        QcTarget::Afc(attempt) | QcTarget::AfcScan(attempt) => Status::Afc(attempt, failed),
        other => panic!("{other:?} is no probe"),
    }
}

fn entering(target: QcTarget) -> Status {
    match miss(target) {
        Status::Scp(attempt, _) => Status::Scp(attempt, Wire::Entering),
        Status::Fcp(attempt, _) => Status::Fcp(attempt, Wire::Entering),
        Status::Afc(attempt, _) => Status::Afc(attempt, Wire::Entering),
        _ => Status::Entering,
    }
}

fn boot(saved: Settings) -> Navigation {
    let silent = saved.next_boot.silent();
    let page = saved
        .resume
        .map_or(Page::default(), |screen| Page::resume(screen, silent));
    let mut nav = Navigation::new(page, saved);
    // The PD task has not reported its mode yet.
    nav.set_silent(false, false);
    nav.set_silent(silent, false);
    nav
}

fn after_power_loss(nav: &mut Navigation) -> Navigation {
    let input = nav.update(0).0;
    // Settings are saved only outside of an editor.
    assert!(!input.page.editing());
    let saved = input.settings.persistent();
    boot(Settings {
        // These have flash records of their own.
        scp_findings: saved.scp_findings,
        fcp_findings: saved.fcp_findings,
        afc_findings: saved.afc_findings,
        ..Settings::decode(saved.encode()).unwrap()
    })
}

fn silent_boot(next_boot: NextBoot, screen: Screen) -> Navigation {
    let mut settings = Settings::default();
    settings.set_next_boot(next_boot, Some(screen));
    boot(settings)
}

const SCAN: NextBoot = NextBoot::ScanQuickCharge {
    then_cable_test: false,
};

// While the source can still be offering PD, D− staying high says nothing about the
// protocol. The probe then runs again, once, when those offers are over.
#[test]
fn an_early_entry_miss_releases_the_lines_before_one_retry() {
    for (next_boot, screen) in [
        (SCAN, Screen::Qc2),
        (SCAN, Screen::Scp),
        (SCAN, Screen::Fcp),
        (SCAN, Screen::Afc),
        (NextBoot::QuickCharge, Screen::Qc2),
        (NextBoot::QuickCharge, Screen::Qc3),
        (NextBoot::QuickCharge, Screen::Scp),
        (NextBoot::QuickCharge, Screen::Fcp),
        (NextBoot::QuickCharge, Screen::Afc),
    ] {
        let mut nav = silent_boot(next_boot, screen);
        let first = nav.update(0).0;
        let target = first.qc_request().unwrap();
        let missed = miss(target);
        // The failure stays readable until the driver is idle, before the wait is over
        // and after it. Neither that nor an early release starts the probe.
        for (settled, status) in [(false, missed), (false, Status::Off), (true, missed)] {
            nav.set_silent(true, settled);
            let waiting = deliver(&mut nav, status);
            assert!(waiting.waiting);
            assert_eq!(waiting.qc_request(), None);
            assert_eq!(waiting.page, first.page);
        }
        let mut cancelled = nav;
        for _ in 0..DEFAULT_THRESHOLD {
            cancelled.update(BACK);
        }
        let stopped = deliver(&mut cancelled, Status::Off);
        assert_eq!(stopped.settings.next_boot, NextBoot::Normal);
        // Only AFC in the scan still has to see 5 V first.
        assert_eq!(
            stopped.qc_request().is_some(),
            next_boot == SCAN && screen == Screen::Afc
        );

        assert_eq!(deliver(&mut nav, Status::Off).qc_request(), Some(target));
        let failed = deliver(&mut nav, missed);
        assert!(!failed.waiting);
        if (next_boot, screen) == (SCAN, Screen::Qc2) {
            // The other stages start with the same handshake.
            assert_goes_on_with_pd(failed, true);
        } else {
            assert!(failed.page != first.page || matches!(target, QcTarget::Detect));
        }
    }
}

// Whoever knows that the charger has no legacy protocol need not wait for its retries.
#[test]
fn ok_skips_the_legacy_stages_while_the_charger_is_not_ready() {
    fn ok(nav: &mut Navigation) -> (Input, Option<PdCommand>) {
        for _ in 0..DEFAULT_THRESHOLD {
            nav.update(OK);
        }
        let mut commands = (0..DEFAULT_THRESHOLD).filter_map(|_| nav.update(0).1);
        let command = commands.next();
        (nav.update(0).0, command)
    }

    // In the first handshake OK does nothing.
    let mut nav = silent_boot(SCAN, Screen::Qc2);
    deliver(&mut nav, Status::Entering);
    let (input, command) = ok(&mut nav);
    assert_eq!(
        (input.qc_request(), command),
        (Some(QcTarget::Detect), None)
    );

    let mut waiting = nav;
    deliver(&mut waiting, Status::Failed(Failure::NoEntry));
    let mut restarted = after_power_loss(&mut nav);
    deliver(&mut restarted, Status::Entering);
    let mut last = silent_boot(SCAN, Screen::Qc2);
    for _ in 1..SILENT_STARTS {
        last = after_power_loss(&mut last);
    }
    deliver(&mut last, Status::Entering);
    for mut nav in [waiting, restarted, last] {
        let (input, command) = ok(&mut nav);
        assert_eq!(command, Some(PdCommand::Restart));
        assert_goes_on_with_pd(input, false);
        // A cached failure changes nothing.
        assert_goes_on_with_pd(deliver(&mut nav, Status::Failed(Failure::NoEntry)), false);
    }

    // A standalone probe has nothing to skip to.
    let mut nav = silent_boot(NextBoot::QuickCharge, Screen::Qc2);
    assert!(deliver(&mut nav, Status::Failed(Failure::NoEntry)).waiting);
    let (input, command) = ok(&mut nav);
    assert!(input.waiting && command.is_none());
}

/// The scan's legacy part is over, with a `missed` handshake as the result of each stage
/// or with none.
fn assert_goes_on_with_pd(input: Input, missed: bool) {
    let settings = input.settings;
    assert_eq!(settings.next_boot, NextBoot::ScanPd);
    assert_eq!(settings.resume, Some(Screen::Charger));
    let qc = missed.then_some(QcFindings::Failed(Failure::NoEntry));
    assert_eq!(settings.qc_findings, qc);
    let failure = WireFailure::NoRelease;
    let scp = missed.then_some(ScpFindings::failed(failure));
    assert_eq!(settings.scp_findings, scp);
    let fcp = missed.then_some(FcpFindings::failed(failure));
    assert_eq!(settings.fcp_findings, fcp);
    let afc = missed.then_some(AfcFindings::Absent);
    assert_eq!(settings.afc_findings, afc);
    assert_eq!(input.qc_request(), None);
}

// PD-only chargers do not short D+ and D−. They must not slow a scan down.
#[test]
fn a_port_without_the_short_is_not_waited_for() {
    let mut nav = silent_boot(SCAN, Screen::Qc2);
    let input = deliver(&mut nav, Status::Failed(Failure::NotDcp));
    assert!(matches!(input.qc_request(), Some(QcTarget::Scp(_))));
    let input = deliver(
        &mut nav,
        Status::Scp(input.scp_attempt, Wire::Failed(WireFailure::NoShort)),
    );
    assert!(matches!(input.qc_request(), Some(QcTarget::Fcp(_))));
}

// A source that gets no answer to its PD offers cuts VBUS several times before it takes
// legacy requests. That must not use up a probe, nor trap the meter in it.
#[test]
fn power_losses_repeat_a_probe_a_limited_number_of_times() {
    for (next_boot, screen) in [
        (SCAN, Screen::Qc2),
        (NextBoot::QuickCharge, Screen::Qc2),
        (NextBoot::QuickCharge, Screen::Qc3),
        (NextBoot::QuickCharge, Screen::Scp),
        (NextBoot::QuickCharge, Screen::Fcp),
        (NextBoot::QuickCharge, Screen::Afc),
    ] {
        let mut nav = silent_boot(next_boot, screen);
        let target = nav.update(0).0.qc_request().unwrap();
        for start in 1..=SILENT_STARTS {
            // The first handshake looks like any other, later ones show the number.
            let number = Some(start).filter(|start| *start > 1);
            for (status, number) in [
                (Status::Off, number),
                (entering(target), number),
                (Status::Detecting(qc_protocol::detect::Stage::Back), None),
            ] {
                let input = deliver(&mut nav, status);
                assert_eq!(input.qc_request(), Some(target));
                assert_eq!(input.not_ready, number);
            }
            // The source is ready now.
            if target == QcTarget::Detect {
                let input = deliver(&mut nav.clone(), Status::Detected(REPORT));
                assert_ne!(input.settings.next_boot, NextBoot::QuickCharge);
                assert_eq!(input.settings.qc_findings.is_some(), next_boot == SCAN);
                if next_boot == SCAN {
                    // The other stages follow, also in the last start.
                    assert_eq!(input.settings.next_boot, SCAN);
                    assert_eq!(input.settings.resume, Some(Screen::Scp));
                }
            }
            // It is not: VBUS goes away in the probe, or in the wait after it.
            if start % 2 == 0 {
                let input = deliver(&mut nav, miss(target));
                assert!(input.waiting);
                assert_eq!(input.not_ready, Some(start));
                // PD is over: this handshake decides.
                let mut last = nav;
                last.set_silent(true, true);
                assert_eq!(deliver(&mut last, Status::Off).not_ready, None);
            }
            nav = after_power_loss(&mut nav);
        }
        let input = nav.update(0).0;
        if next_boot == SCAN {
            assert_goes_on_with_pd(input, true);
        } else {
            // PD again, on the tab that asked for the probe.
            assert_eq!(input.settings.next_boot, NextBoot::Normal);
            assert_eq!(input.qc_request(), None);
            assert_eq!(input.page, Page::resume(screen, false));
        }
    }
}

// Whatever cuts VBUS, and wherever: the scan reaches its PD part.
#[test]
fn every_scan_ends_despite_power_losses() {
    for screen in [Screen::Qc2, Screen::Scp, Screen::Fcp, Screen::Afc] {
        for misses in [false, true] {
            let mut nav = silent_boot(SCAN, screen);
            let mut starts = 1;
            while let Some(target) = nav.update(0).0.qc_request() {
                assert!(starts < 15, "{screen:?} never ends");
                if misses {
                    // Only the Quick Charge stage counts its starts.
                    let number = deliver(&mut nav, miss(target)).not_ready;
                    assert_eq!(number == Some(0), target != QcTarget::Detect);
                }
                nav = after_power_loss(&mut nav);
                starts += 1;
            }
            let settings = nav.update(0).0.settings;
            assert_eq!(settings.next_boot, NextBoot::ScanPd);
            assert_eq!(settings.resume, Some(Screen::Charger));
        }
    }
}

// An output is never requested again by itself.
#[test]
fn a_failed_output_does_not_wait() {
    let mut nav = silent_boot(NextBoot::QuickCharge, Screen::Overview);
    let failed = Status::Scp(0, Wire::Failed(WireFailure::NoRelease));
    assert!(!nav.wait_for_pd_end(failed));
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

// A failed reset can leave neither a contract nor silent mode to exclude
// local probes. The saved boot is then the only way to finish the scan.
#[test]
fn stalled_full_scan_restarts_keep_their_boot_and_findings() {
    fn tap(nav: &mut Navigation, button: u8) -> Input {
        for raw in [button, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                assert_eq!(nav.update(raw).1, None);
            }
        }
        nav.update(0).0
    }

    let mut before = Navigation::new(CHARGER, Settings::default());
    before.set_selectable(true);
    assert_eq!(hold_ok(&mut before).1, Some(PdCommand::Restart));
    for (mut nav, next) in [
        (before, SCAN),
        (silent_boot(SCAN, Screen::Afc), NextBoot::ScanPd),
        (
            silent_boot(
                NextBoot::ScanQuickCharge {
                    then_cable_test: true,
                },
                Screen::Afc,
            ),
            NextBoot::CableTest,
        ),
    ] {
        if next != SCAN {
            let input = nav.update(0).0;
            assert!(!input.scan_restart_pending());
            assert_eq!(
                nav.finish_afc(input.afc_attempt, AfcFindings::Detected),
                Some(PdCommand::Restart)
            );
        }
        nav.set_selectable(false);
        nav.set_silent(false, true);
        let saved = nav.update(0).0.settings;
        assert_eq!(saved.next_boot, next);
        let (input, command) = hold_ok(&mut nav);
        assert_eq!(
            (input.page, input.qc_request(), command),
            (CHARGER, None, None)
        );
        assert_eq!(input.settings, saved);
        assert!(matches!(
            tap(&mut nav, OK).page,
            Page::Open(Open::Detail { .. })
        ));
        assert_eq!(tap(&mut nav, OK).page, CHARGER);
        tap(&mut nav, BACK);
        tap(&mut nav, LEFT);
        let mut page = tap(&mut nav, OK).page;
        // The trigger group remembers AFC if this boot ran the last stage.
        if page == Page::Tabs(Tab::Afc) {
            page = tap(&mut nav, RIGHT).page;
        }
        assert_eq!(page, Page::Tabs(Tab::Fixed));
        tap(&mut nav, RIGHT);
        tap(&mut nav, RIGHT);
        for tab in [Tab::Qc2, Tab::Qc3, Tab::Scp, Tab::Fcp, Tab::Afc] {
            assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(tab));
            assert_eq!(tap(&mut nav, OK).page, Page::Tabs(tab));
            let (input, command) = hold_ok(&mut nav);
            assert_eq!(
                (input.page, input.qc_request(), command),
                (Page::Tabs(tab), None, None)
            );
            assert_eq!(input.settings, saved);
        }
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
// Quick Charge boot. An interrupted local scan must return to Charger
// for confirmation, even when it lost power during the read-only stages.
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
    let pending = local.update(0).0.settings.persistent();
    assert_eq!(pending.next_boot, NextBoot::LocalProbe);
    assert_eq!(pending.resume, Some(Screen::Charger));
    let mut restarted = after_power_loss(&mut local);
    restarted.retry_probe(None);
    let idle = restarted.update(0).0;
    assert_eq!(idle.page, CHARGER);
    assert_eq!(idle.qc_request(), None);
    assert_eq!(
        hold_ok(&mut restarted).0.qc_request(),
        Some(QcTarget::Detect)
    );
    local.finish_probe(REPORT);
    local.finish_scan(QcFindings::Detected(REPORT));
    let scp = local.update(0).0;
    assert_eq!(scp.page, Page::Open(Open::Scp));
    assert_eq!(scp.settings.persistent(), pending);
    local.finish_scp(scp.scp_attempt, ScpFindings::Absent);
    let fcp = local.update(0).0;
    assert_eq!(fcp.page, Page::Open(Open::Fcp));
    assert_eq!(fcp.settings.persistent(), pending);
    local.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None);
    let afc = local.update(0).0;
    assert_eq!(afc.page, Page::Open(Open::Afc));
    assert_eq!(afc.settings.persistent(), pending);
}

// Recovery must neither re-arm itself on another power cut nor fall
// through from FCP to the full scan's AFC voltage checks.
#[test]
fn interrupted_entry_only_reads_scp_and_fcp_once() {
    use firmware_core::charger_scan::Recovery;
    use firmware_core::settings::QcPhase;

    let mut saved = local_scan()
        .update_with_vbus(0, Some(QcPhase::Divider), || Some(5100))
        .0
        .settings
        .persistent();
    let checkpoint = saved.scan_checkpoint;
    saved.finish_boot();
    let mut nav = Navigation::new(CHARGER, saved);
    nav.retry_probe(checkpoint);
    let scp = nav.update(0).0;
    assert_eq!(
        scp.qc_request(),
        Some(QcTarget::Recover(Recovery::Scp(scp.scp_attempt)))
    );
    assert_eq!(scp.settings.persistent(), saved);

    let mut failed = nav;
    failed.finish_scp(scp.scp_attempt, ScpFindings::Failed(WireFailure::Vbus));
    assert_eq!(failed.update(0).0.page, CHARGER);
    assert_eq!(failed.update(0).0.qc_request(), None);

    nav.finish_scp(scp.scp_attempt, ScpFindings::Confirmed);
    let fcp = nav.update(0).0;
    assert_eq!(
        fcp.qc_request(),
        Some(QcTarget::Recover(Recovery::Fcp(fcp.fcp_attempt)))
    );
    assert_eq!(fcp.settings.persistent(), saved);
    let mut cancelled = nav;
    assert!(cancelled.cancel_recovery());
    cancelled.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None);
    assert_eq!(cancelled.update(0).0.settings.fcp_findings, None);
    assert_eq!(cancelled.update(0).0.qc_request(), None);

    assert_eq!(
        nav.finish_fcp(fcp.fcp_attempt, FcpFindings::Absent, None),
        None
    );
    let done = nav.update(0).0;
    assert_eq!(done.page, CHARGER);
    assert_eq!(done.qc_request(), None);
    assert_eq!(done.settings.scp_findings, Some(ScpFindings::Confirmed));
    assert_eq!(done.settings.fcp_findings, Some(FcpFindings::Absent));
    assert_eq!(done.settings.persistent(), saved);
    assert_eq!(hold_ok(&mut nav).0.qc_request(), Some(QcTarget::Detect));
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
    assert_eq!(cancelling.settings.next_boot, NextBoot::Normal);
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
    assert_eq!(after.settings.next_boot, NextBoot::Normal);
    assert_eq!(after.page, Page::Tabs(Tab::Scp));
}
