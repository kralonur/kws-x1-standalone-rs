use firmware_core::buttons::{
    BACK, DEFAULT_THRESHOLD, LEFT, LOG_CHORD, LogFocus, Navigation, OK, POLL_MS, Page, RIGHT,
    SettingsFocus,
};
use firmware_core::settings::{Item, Settings};

#[test]
fn recording_and_erase_are_separate_and_erase_requires_a_fresh_hold() {
    let mut nav = Navigation::new(
        Page::Settings(SettingsFocus::Row(Item::ChargingLogs)),
        Settings::default(),
    );
    nav.set_passthrough(true);
    let mut sample = |mask, n| {
        let mut input = nav.update(mask).0;
        for _ in 1..n {
            input = nav.update(mask).0;
        }
        input
    };
    let tap = u32::from(DEFAULT_THRESHOLD);
    let second = 1000 / POLL_MS;

    sample(OK, tap);
    assert_eq!(
        sample(0, tap).page,
        Page::Settings(SettingsFocus::Logs(LogFocus::Recording))
    );
    sample(OK, tap);
    let started = sample(0, tap);
    assert!(started.settings.log_enabled);
    assert_eq!(started.logs_clear, 0);

    // The shortcut fires once and consumes the arrows so the selection stays put.
    sample(LOG_CHORD, second);
    sample(LEFT, tap);
    let stopped = sample(0, tap);
    assert!(!stopped.settings.log_enabled);
    assert_eq!(stopped.logs_clear, 0);
    assert_eq!(stopped.page, started.page);

    sample(RIGHT, tap);
    sample(0, tap);
    sample(OK, 3 * second);
    assert_eq!(
        sample(0, tap).page,
        Page::Settings(SettingsFocus::Logs(LogFocus::Confirm))
    );
    assert_eq!(sample(OK, second).logs_clear, 0);
    assert_eq!(sample(BACK | OK, tap).logs_clear, 0);
    sample(0, tap);

    sample(OK, tap);
    sample(0, tap);
    assert_eq!(sample(OK, second).logs_clear, 0);
    assert_eq!(sample(0, tap).logs_clear, 0);
    assert_eq!(sample(OK, second).logs_clear, 0);
    let cleared = sample(OK, 2 * second);
    assert!(!cleared.settings.log_enabled);
    assert_eq!(cleared.logs_clear, 1);
    assert_eq!(
        sample(0, tap).page,
        Page::Settings(SettingsFocus::Logs(LogFocus::Clear))
    );
}

#[test]
fn blocked_log_erase_does_not_offer_confirmation() {
    let page = Page::Settings(SettingsFocus::Logs(LogFocus::Clear));
    for (recording, passthrough) in [(true, true), (false, false)] {
        let mut nav = Navigation::new(
            page,
            Settings {
                log_enabled: recording,
                ..Settings::default()
            },
        );
        nav.set_passthrough(passthrough);
        for mask in [OK, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                assert_eq!(nav.update(mask).0.page, page);
            }
        }
    }
}

// The snapshot chord must not also act as OK (scan, scroll) or Right (next tab).
#[test]
fn snapshot_chord_counts_once_and_consumes_its_buttons() {
    use firmware_core::buttons::{Detail, SNAPSHOT_CHORD, Tab};
    let page = Page::Tabs(Tab::detail(Detail::Charger));
    let mut nav = Navigation::new(page, Settings::default());
    let mut sample = |mask, n| {
        let mut input = nav.update(mask).0;
        for _ in 1..n {
            input = nav.update(mask).0;
        }
        input
    };
    let tap = u32::from(DEFAULT_THRESHOLD);
    let second = 1000 / POLL_MS;

    // OK lands first, as fingers rarely press together.
    sample(OK, 1);
    let held = sample(SNAPSHOT_CHORD, second);
    assert_eq!(held.snapshot, 1);
    // Release one button at a time.
    sample(RIGHT, tap);
    let released = sample(0, tap);
    assert_eq!(released.snapshot, 1);
    assert_eq!(released.page, page);
    assert!(!released.settings.log_enabled);
}

#[test]
fn lite_wraps_after_calibration_and_ignores_saved_log_focus() {
    let row = |item| Page::Settings(SettingsFocus::Row(item));
    for page in [
        row(Item::ChargingLogs),
        Page::Settings(SettingsFocus::Logs(LogFocus::Confirm)),
    ] {
        let mut nav = Navigation::<false>::for_build(page, Settings::default());
        assert_eq!(nav.update(0).0.page, row(Item::Brightness));
        for (key, item) in [(LEFT, Item::Calibration), (RIGHT, Item::Brightness)] {
            for raw in [key, 0] {
                for _ in 0..DEFAULT_THRESHOLD {
                    assert!(nav.update(raw).1.is_none());
                }
            }
            assert_eq!(nav.update(0).0.page, row(item));
        }
    }
}

#[test]
fn lite_consumes_old_shortcuts_without_triggering_or_overwriting_the_preference() {
    use firmware_core::buttons::{SNAPSHOT_CHORD, Tab};
    for log_enabled in [false, true] {
        let settings = Settings {
            log_enabled,
            ..Settings::default()
        };
        for page in [
            Page::default(),
            Page::Settings(SettingsFocus::Row(Item::Calibration)),
            Page::Tabs(Tab::Pps),
        ] {
            for (chord, last) in [
                (LOG_CHORD, LEFT),
                (LOG_CHORD, RIGHT),
                (SNAPSHOT_CHORD, OK),
                (SNAPSHOT_CHORD, RIGHT),
            ] {
                let mut nav = Navigation::<false>::for_build(page, settings);
                for raw in [chord, last, 0] {
                    for _ in 0..(2000 / POLL_MS) {
                        let (input, command) = nav.update(raw);
                        assert_eq!(input.page, page);
                        assert_eq!(input.settings, settings);
                        assert_eq!(
                            (input.snapshot, input.logs_clear, input.reset_hold),
                            (0, 0, 0)
                        );
                        assert!(command.is_none());
                    }
                }
            }
        }
    }
}
