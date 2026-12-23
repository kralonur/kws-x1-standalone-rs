#![cfg(feature = "pd-only")]
use firmware_core::buttons::{
    DEFAULT_THRESHOLD, Detail, LEFT, Navigation, OK, POLL_MS, Page, PdCommand, RIGHT, Tab,
};
use firmware_core::settings::{NextBoot, Screen, Settings};
type Nav = Navigation<false>;

#[test]
fn legacy_boot_cannot_silence_pd_or_reopen_a_wire_page() {
    for boot in [
        NextBoot::QuickCharge,
        NextBoot::ScanQuickCharge {
            then_cable_test: true,
        },
        NextBoot::ScanQuickCharge {
            then_cable_test: false,
        },
    ] {
        let mut settings = Settings::default();
        settings.set_next_boot(boot, Some(Screen::Charger));
        settings.prepare_protocols();
        assert_eq!(settings.next_boot, NextBoot::Normal);
        assert_eq!(settings.resume, None);
    }
    for tab in [Tab::Qc2, Tab::Qc3, Tab::Scp, Tab::Fcp, Tab::Afc] {
        assert!(!tab.available(false));
        let mut nav = Nav::for_build(Page::Tabs(tab), Settings::default());
        let (input, command) = nav.update(0);
        assert_eq!(input.page, Page::default());
        assert_eq!(command, None);
        assert_eq!(input.qc_request(), None);
    }
}
#[test]
fn sink_tabs_wrap_in_both_directions_and_close_in_pass() {
    let mut nav = Nav::for_build(Page::Tabs(Tab::Fixed), Settings::default());
    nav.set_selectable(true);
    for (key, next) in [
        (RIGHT, Tab::Pps),
        (RIGHT, Tab::Avs),
        (RIGHT, Tab::Fixed),
        (LEFT, Tab::Avs),
    ] {
        for pressed in [key, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                let (input, cmd) = nav.update(pressed);
                assert_eq!(input.qc_request(), None);
                assert_eq!(cmd, None);
            }
        }
        assert_eq!(nav.update(0).0.page, Page::Tabs(next));
    }
    nav.set_passthrough(true);
    assert_eq!(nav.update(0).0.page, Page::default());
}
#[test]
fn long_ok_starts_only_the_pd_phase_and_requires_sink() {
    for (active, pass, plug, expected) in [
        (true, false, false, NextBoot::ScanPd),
        (true, false, true, NextBoot::CableTest),
        (true, true, true, NextBoot::Normal),
        (false, false, false, NextBoot::Normal),
    ] {
        let mut nav = Nav::for_build(
            Page::Tabs(Tab::detail(Detail::Charger)),
            Settings::default(),
        );
        nav.set_selectable(active);
        nav.set_passthrough(pass);
        nav.set_cable_test(plug, false);
        let mut commands = Vec::new();
        for (key, count) in [(OK, 600 / POLL_MS), (0, u32::from(DEFAULT_THRESHOLD))] {
            for _ in 0..count {
                let (input, cmd) = nav.update(key);
                assert!(!input.wire_scanning());
                assert_eq!(input.qc_request(), None);
                commands.extend(cmd);
            }
        }
        let mut settings = nav.update(0).0.settings;
        settings.prepare_protocols();
        assert_eq!(settings.next_boot, expected);
        if expected == NextBoot::Normal {
            assert!(commands.is_empty());
        } else {
            assert_eq!(commands, [PdCommand::Restart]);
            assert_eq!(settings.resume, Some(Screen::Charger));
        }
    }
}
