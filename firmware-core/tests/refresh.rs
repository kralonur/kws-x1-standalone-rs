#![cfg(feature = "pd-only")]
use firmware_core::buttons::{
    BACK, DEFAULT_THRESHOLD, Detail, LEFT, Navigation, OK, POLL_MS, Page, PdCommand, RIGHT, Tab,
};
use firmware_core::settings::{NextBoot, Screen, Settings};
type Nav = Navigation<false>;

fn charger(plug: bool, testing: bool) -> Nav {
    let mut nav = Nav::for_build(Page::resume(Screen::Charger, false), Settings::default());
    nav.set_selectable(true);
    nav.set_cable_test(plug, testing);
    nav.set_list_end(20);
    nav
}

fn press(nav: &mut Nav, mask: u8, ms: u32) -> Vec<PdCommand> {
    let mut commands = Vec::new();
    for (keys, count) in [(mask, ms / POLL_MS), (0, u32::from(DEFAULT_THRESHOLD) + 1)] {
        for _ in 0..count {
            let (input, command) = nav.update(keys);
            assert!(input.qc_request().is_none());
            commands.extend(command);
        }
    }
    commands
}

#[test]
fn three_refreshes_allow_navigation_with_either_input() {
    for plug in [true, false] {
        let mut nav = charger(plug, false);
        for _ in 0..3 {
            assert_eq!(press(&mut nav, OK, 850), [PdCommand::Restart]);
            let state = nav.update(0).0.settings;
            assert_eq!(state.next_boot, NextBoot::ScanPd);
            assert_eq!(state.resume, Some(Screen::Charger));
            nav = charger(plug, false);
            nav.after_charger_boot(state.next_boot);
            // The very same hold might outlast the power cycle.
            assert!(press(&mut nav, OK, 900).is_empty());
            assert!(press(&mut nav, RIGHT, 100).is_empty());
            assert_eq!(nav.update(0).0.page, Page::Tabs(Tab::detail(Detail::Cable)));
            assert!(press(&mut nav, LEFT, 100).is_empty());
            assert!(press(&mut nav, OK, 100).is_empty());
            assert!(press(&mut nav, RIGHT, 100).is_empty());
            assert!(matches!(
                nav.update(0).0.page,
                Page::Open(firmware_core::buttons::Open::Detail {
                    page: Detail::Charger,
                    top: 1
                })
            ));
        }
        assert!(press(&mut nav, BACK, 100).is_empty());
    }
}

#[test]
fn five_amp_test_requires_a_deliberate_direct_plug_chord() {
    for (plug, selectable, pass, expected) in [
        (true, true, false, true),
        (false, true, false, false),
        (true, false, false, false),
        (true, true, true, false),
    ] {
        let mut nav = charger(plug, false);
        nav.set_selectable(selectable);
        nav.set_passthrough(pass);
        nav.set_cable_test(plug, false);
        let cmd = press(&mut nav, OK | LEFT, 1150);
        let state = nav.update(0).0.settings;
        if expected {
            assert_eq!(cmd, [PdCommand::Restart]);
            assert_eq!(state.next_boot, NextBoot::CableTest);
            assert_eq!(state.resume, Some(Screen::Charger));
        } else {
            assert!(cmd.is_empty());
            assert_eq!(state.next_boot, NextBoot::Normal);
        }
    }
}

#[test]
fn test_cannot_rearm_itself_and_refresh_returns_to_normal_scan() {
    let mut nav = charger(true, true);
    nav.after_charger_boot(NextBoot::CableTest);
    assert!(press(&mut nav, OK | LEFT, 700).is_empty());
    assert!(press(&mut nav, OK | LEFT, 700).is_empty());
    assert!(press(&mut nav, RIGHT, 100).is_empty());
    assert_eq!(
        nav.update(0).0.page,
        Page::Tabs(Tab::detail(Detail::Charger))
    );
    assert_eq!(press(&mut nav, OK, 650), [PdCommand::Restart]);
    assert_eq!(nav.update(0).0.settings.next_boot, NextBoot::ScanPd);
    let mut nav = charger(true, true);
    assert_eq!(press(&mut nav, BACK, 100), [PdCommand::Restart]);
    assert_eq!(nav.update(0).0.settings.next_boot, NextBoot::Normal);
}
#[test]
fn incomplete_chord_releases_do_not_launch_a_scan_or_move_tabs() {
    for remaining in [LEFT, OK] {
        let mut nav = charger(true, false);
        for _ in 0..(220 / POLL_MS) {
            assert_eq!(nav.update(OK | LEFT).1, None);
        }
        assert!(press(&mut nav, remaining, 800).is_empty());
        assert_eq!(
            nav.update(0).0.page,
            Page::Tabs(Tab::detail(Detail::Charger))
        );
        assert_eq!(nav.update(0).0.settings.next_boot, NextBoot::Normal);
    }
}
