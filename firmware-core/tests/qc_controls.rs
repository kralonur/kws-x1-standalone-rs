use firmware_core::buttons::{DEFAULT_THRESHOLD, Navigation, OK, Page, Tab};
use firmware_core::lines::LineVoltages;
use firmware_core::qc::{FixedCheck, Probe, ScanEntry, Status};
use firmware_core::settings::Settings;
use qc_protocol::detect::{Action, Outcome, Report, Stage};
use qc_protocol::qc2::Voltage::{V5, V9, V12, V20};
use qc_protocol::qc2::{Handshake, Progress, Session, Voltage};

// D− follows D+ at 0.6 V, then stays low after the entry filter.
fn entered() -> Session {
    let mut handshake = Handshake::start(0);
    for ms in [100, 1_300, 1_400] {
        match handshake.poll(ms, if ms == 100 { 600 } else { 0 }) {
            Progress::Waiting(next) => handshake = next,
            Progress::Ready(session) => return session,
            Progress::Failed(reason) => panic!("entry failed: {reason:?}"),
        }
    }
    panic!("expected QC entry")
}

// An automatic port can pass through 1.2 V, inside the QC "mid" band.
// Neither that bias nor an isolated 0.6 V sample may authorize a voltage test.
#[test]
fn local_scan_requires_a_fresh_short_and_stable_release() {
    let sample = |dm_mv| {
        Some(LineVoltages {
            dp_mv: 600,
            dm_mv,
            ..Default::default()
        })
    };
    let bias = ScanEntry::AwaitShort(0)
        .poll(100, sample(1_200), Some(5_100))
        .unwrap();
    assert!(bias.poll(1_600, sample(0), Some(5_100)).is_err());

    // An isolated pair must not trigger a checkpoint. Confirm with the
    // next sample, not one taken after a potentially slow flash write.
    let first = ScanEntry::AwaitShort(0)
        .poll(100, sample(600), Some(5_100))
        .unwrap();
    assert!(matches!(first, ScanEntry::ConfirmShort(_)));
    assert!(first.poll(200, sample(0), Some(5_100)).is_err());

    // The short appears after the normal one-second entry minimum. It
    // starts a full handshake, not an immediate failure or a fast pass.
    let mut entry = ScanEntry::AwaitShort(0);
    for (ms, dm) in [
        (100, 1_200),
        (1_100, 600),
        (1_200, 600),
        (2_100, 0),
        (2_200, 0),
        (2_509, 0),
    ] {
        entry = entry.poll(ms, sample(dm), Some(5_100)).unwrap();
        assert!(!matches!(entry, ScanEntry::Ready(_)));
        if ms == 1_200 {
            assert!(matches!(entry, ScanEntry::Entering(_)));
        }
    }
    let ready = entry.poll(2_510, sample(0), Some(5_100)).unwrap();
    assert!(matches!(ready, ScanEntry::Ready(_)));
    // A stale proof cannot survive a lost rail during the checkpoint save.
    assert!(ready.poll(2_530, sample(0), None).is_err());
}

// One line scan every 105 ms (100 ms sleep plus measurement time). The
// voltage trace starts at the 9 V request, even if the probe moves on early.
fn scan(fixed_mv: impl Fn(Voltage, u64) -> u16) -> Report {
    let (mut probe, _) = Probe::start(entered(), 0, 5_120);
    let mut start = 0;
    for now in (105..10_000).step_by(105) {
        let mv = match probe.stage() {
            Stage::Fixed(voltage) => fixed_mv(voltage, now - start),
            _ => 5_120,
        };
        match probe.poll(now, mv) {
            Some(Action::Drive(_)) if probe.stage() == Stage::Fixed(V9) => start = now,
            Some(Action::Finish(report)) => return report,
            _ => {}
        }
    }
    panic!("probe did not finish")
}

#[test]
fn a_late_average_belongs_to_9v_not_the_next_request() {
    // A 5.12 → 9 V ramp at 520–560 ms. With 64 × 2.2 ms averaging,
    // one conversion phase produces 5.265 V at 630 ms and 8.869 V at
    // 735 ms. The charger never supplies 12 or 20 V.
    let report = scan(|_, elapsed| match elapsed {
        ..630 => 5_120,
        630 => 5_265,
        735 => 8_869,
        _ => 9_000,
    });
    assert_eq!(
        report,
        Report {
            v9: true,
            ..Report::default()
        }
    );
}

#[test]
fn partial_rises_do_not_unlock_fixed_voltages_or_class_b() {
    // Both partial rises pass the protocol's midpoint but not the setpoint.
    let report = scan(|voltage, _| match voltage {
        V9 => 8_000,
        V12 => 12_000,
        V20 => 17_000,
        V5 => unreachable!(),
    });
    assert_eq!(
        report,
        Report {
            v12: true,
            ..Report::default()
        }
    );
}

#[test]
fn an_output_already_at_12v_cannot_verify_a_new_12v_request() {
    // A wrong 12 V output on the first request stays put until 20 V.
    let report = scan(|voltage, _| if voltage == V20 { 20_000 } else { 12_000 });
    assert_eq!(
        report,
        Report {
            v20: true,
            ..Report::default()
        }
    );
}

#[test]
fn steady_default_vbus_is_neither_a_transition_nor_an_ignored_request() {
    // Recorded idle VBUS, sampled again beyond the averaging allowance.
    let idle = Some(5_090);
    let mut check = FixedCheck::start(0, V5, idle);
    assert_eq!(check.status(1_000, idle), Status::AtTarget(V5));
    assert_eq!(check.status(1_000, None), Status::Active(V5, None));
    let mut raise = FixedCheck::start(0, V9, idle);
    assert_eq!(
        raise.status(630, idle),
        Status::Active(V9, Some(Outcome::Waiting))
    );
    assert_eq!(
        raise.status(1_000, idle),
        Status::Active(V9, Some(Outcome::Ignored))
    );
    assert_eq!(
        raise.status(2_000, Some(9_000)),
        Status::Active(V9, Some(Outcome::Ignored))
    );
    let mut lower = FixedCheck::start(0, V5, Some(9_000));
    assert_eq!(
        lower.status(1_000, idle),
        Status::Active(V5, Some(Outcome::Followed))
    );
}

#[test]
fn only_confirming_again_reissues_the_same_voltage() {
    let mut nav = Navigation::new(Page::Tabs(Tab::Qc2), Settings::default());
    nav.finish_probe(Report::default());
    let mut tap_ok = || {
        for mask in [OK, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                nav.update(mask);
            }
        }
        nav.update(0).0.qc_request()
    };
    assert_eq!(tap_ok(), None);
    let first = tap_ok().unwrap();
    assert_eq!(first.volts(), Some(V5));
    assert_eq!(tap_ok(), Some(first));
    let retry = tap_ok().unwrap();
    assert_eq!(retry.volts(), first.volts());
    assert_ne!(retry, first);
}
