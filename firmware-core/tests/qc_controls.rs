#![cfg(not(feature = "pd-only"))]

use firmware_core::buttons::{DEFAULT_THRESHOLD, Navigation, OK, Page, Tab};
use firmware_core::qc::{FixedCheck, Status};
use firmware_core::settings::Settings;
use qc_protocol::detect::{Outcome, Report};
use qc_protocol::qc2::Voltage::{V5, V9};

#[test]
fn steady_default_vbus_is_neither_a_transition_nor_an_ignored_request() {
    // Recorded idle VBUS, sampled again well beyond the 610 ms follow timeout.
    let idle = Some(5_090);
    let mut check = FixedCheck::start(0, V5, idle);
    assert_eq!(check.status(1_000, idle), Status::AtTarget(V5));
    assert_eq!(check.status(1_000, None), Status::Active(V5, None));
    let mut raise = FixedCheck::start(0, V9, idle);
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
