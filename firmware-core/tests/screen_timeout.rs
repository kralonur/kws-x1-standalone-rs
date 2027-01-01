use firmware_core::buttons::{DEFAULT_THRESHOLD, OK, ScreenIdle};
use firmware_core::settings::ScreenTimeout;

/// A wake key that leaks through could request a voltage from a dark screen.
#[test]
fn the_key_that_lights_the_screen_does_nothing_else() {
    let timeout = ScreenTimeout::Seconds30;
    let mut idle = ScreenIdle::default();
    // A key in use restarts the delay and passes through.
    assert_eq!(idle.update(OK, 20_000, timeout), OK);
    assert_eq!(idle.update(0, 49_999, timeout), 0);
    assert!(!idle.is_off());
    idle.update(0, 50_000, timeout);
    assert!(idle.is_off());

    // Lit at once, but swallowed however long it is held, and through the
    // contact bounce of its release.
    for now in [60_000, 61_000, 62_000] {
        assert_eq!(idle.update(OK, now, timeout), 0);
        assert!(!idle.is_off());
    }
    idle.update(0, 62_010, timeout);
    assert_eq!(idle.update(OK, 62_020, timeout), 0);
    for sample in 0..u64::from(DEFAULT_THRESHOLD) {
        assert_eq!(idle.update(0, 62_030 + sample * 10, timeout), 0);
    }
    assert_eq!(idle.update(OK, 62_100, timeout), OK);

    let mut idle = ScreenIdle::default();
    idle.update(0, u64::MAX, ScreenTimeout::Never);
    assert!(!idle.is_off());
}
