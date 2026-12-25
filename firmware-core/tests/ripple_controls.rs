//! Protect the ripple controls from changing tabs or issuing power requests
//! while changing settings, keep hold in the Ripple/FFT pair and let a long OK
//! restore the defaults.
use firmware_core::buttons::{
    BACK, DEFAULT_THRESHOLD, Input, LEFT, Navigation, OK, Open, POLL_MS, Page, RIGHT, RippleFocus,
    Tab,
};
use firmware_core::ripple::{Scale, Timebase};
use firmware_core::settings::Settings;

fn sample(nav: &mut Navigation, pressed: u8, count: u32) -> Input {
    let mut input = Input::default();
    for _ in 0..count {
        let (update, command) = nav.update(pressed);
        assert_eq!(command, None);
        input = update;
    }
    input
}

fn tap(nav: &mut Navigation, pressed: u8) -> Input {
    sample(nav, pressed, u32::from(DEFAULT_THRESHOLD));
    sample(nav, 0, u32::from(DEFAULT_THRESHOLD))
}

const TIME: Page = Page::Open(Open::Ripple(RippleFocus::Time));
const SCALE: Page = Page::Open(Open::Ripple(RippleFocus::Scale));
const CAPTURE: Page = Page::Open(Open::Ripple(RippleFocus::Capture));

#[test]
fn passthrough_can_navigate_to_ripple_and_hold_without_requesting_power() {
    // Prevent the passive monitor from disappearing behind the sink-only
    // tab filter; exercise the real navigation path rather than the allowlist.
    let mut nav = Navigation::new(Page::Tabs(Tab::Graph), Settings::default());
    nav.set_passthrough(true);
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Stats));
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Ripple));
    let focused = tap(&mut nav, OK);
    assert_eq!(focused.page, TIME);
    assert!(!focused.ripple_hold);
    tap(&mut nav, OK);
    assert_eq!(tap(&mut nav, OK).page, CAPTURE);
    assert!(tap(&mut nav, RIGHT).ripple_hold);
    assert_eq!(tap(&mut nav, BACK).page, Page::Tabs(Tab::Ripple));
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Spectrum));
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Overview));
    // Returning must not show a stale held capture from an earlier visit.
    assert_eq!(tap(&mut nav, LEFT).page, Page::Tabs(Tab::Spectrum));
    let returned = tap(&mut nav, LEFT);
    assert_eq!(returned.page, Page::Tabs(Tab::Ripple));
    assert!(!returned.ripple_hold);
}

#[test]
fn ok_moves_focus_and_arrows_change_only_the_focused_setting() {
    let mut nav = Navigation::new(Page::Tabs(Tab::Ripple), Settings::default());
    let focused = tap(&mut nav, OK);
    assert_eq!(focused.page, TIME);
    assert_eq!(focused.ripple_timebase, Timebase::Us50);
    assert_eq!(tap(&mut nav, RIGHT).ripple_timebase, Timebase::Us60);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us50);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us30);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us20);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us15);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us10);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us6);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us5);
    assert_eq!(tap(&mut nav, LEFT).ripple_timebase, Timebase::Us3);
    let wrapped = tap(&mut nav, LEFT);
    assert_eq!(wrapped.ripple_timebase, Timebase::Us500);
    assert_eq!(wrapped.ripple_scale, Scale::Auto);
    assert!(!wrapped.ripple_hold);

    assert_eq!(tap(&mut nav, OK).page, SCALE);
    let locked = tap(&mut nav, RIGHT);
    assert_eq!(locked.ripple_scale, Scale::Mv2);
    assert_eq!(locked.ripple_timebase, Timebase::Us500);
    assert_eq!(tap(&mut nav, LEFT).ripple_scale, Scale::Auto);
    assert_eq!(tap(&mut nav, LEFT).ripple_scale, Scale::Mv500);

    assert_eq!(tap(&mut nav, OK).page, CAPTURE);
    let held = tap(&mut nav, LEFT);
    assert!(held.ripple_hold);
    assert_eq!(held.ripple_scale, Scale::Mv500);
    assert!(!tap(&mut nav, RIGHT).ripple_hold);
    assert!(tap(&mut nav, RIGHT).ripple_hold);
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    {
        for focus in [RippleFocus::Edge, RippleFocus::Level, RippleFocus::Single] {
            assert_eq!(tap(&mut nav, OK).page, Page::Open(Open::Ripple(focus)));
        }
        assert!(tap(&mut nav, RIGHT).scope.single);
    }
    assert_eq!(tap(&mut nav, OK).page, TIME);
    // A held trace would carry the old timebase: a new one runs live.
    let retimed = tap(&mut nav, RIGHT);
    assert_eq!(retimed.ripple_timebase, Timebase::Us3);
    assert!(!retimed.ripple_hold);
    assert_eq!(tap(&mut nav, BACK).page, Page::Tabs(Tab::Ripple));
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Spectrum));
    assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Overview));
}

#[test]
fn long_ok_restores_defaults_and_keeps_focus() {
    let mut nav = Navigation::new(Page::Tabs(Tab::Ripple), Settings::default());
    tap(&mut nav, OK);
    tap(&mut nav, RIGHT);
    tap(&mut nav, OK);
    tap(&mut nav, RIGHT);
    tap(&mut nav, OK);
    let changed = tap(&mut nav, RIGHT);
    assert_eq!(
        (
            changed.ripple_timebase,
            changed.ripple_scale,
            changed.ripple_hold
        ),
        (Timebase::Us60, Scale::Mv2, true)
    );
    sample(&mut nav, OK, 600 / POLL_MS);
    // Releasing a long press must not also move the focus.
    let reset = sample(&mut nav, 0, u32::from(DEFAULT_THRESHOLD));
    assert_eq!(reset.page, CAPTURE);
    assert_eq!(
        (reset.ripple_timebase, reset.ripple_scale, reset.ripple_hold),
        (Timebase::Us50, Scale::Auto, false)
    );
}

#[test]
fn long_entry_press_still_just_focuses() {
    let mut nav = Navigation::new(Page::Tabs(Tab::Ripple), Settings::default());
    sample(&mut nav, OK, 600 / POLL_MS);
    let entered = sample(&mut nav, 0, u32::from(DEFAULT_THRESHOLD));
    assert_eq!(entered.page, TIME);
    assert!(!entered.ripple_hold);
}

#[test]
fn stats_preserves_graph_settings_and_cannot_clear_history() {
    for passive in [false, true] {
        let mut nav = Navigation::new(Page::Tabs(Tab::Graph), Settings::default());
        nav.set_passthrough(passive);
        tap(&mut nav, OK);
        tap(&mut nav, RIGHT);
        tap(&mut nav, OK);
        tap(&mut nav, RIGHT);
        let before = tap(&mut nav, OK);
        assert_eq!(before.page, Page::Tabs(Tab::Graph));
        assert_eq!(tap(&mut nav, RIGHT).page, Page::Tabs(Tab::Stats));
        sample(&mut nav, OK, 2000 / POLL_MS);
        let stats = sample(&mut nav, 0, u32::from(DEFAULT_THRESHOLD));
        assert_eq!(stats.page, Page::Tabs(Tab::Stats));
        assert_eq!(stats.graph_reset, before.graph_reset);
        let after = tap(&mut nav, LEFT);
        assert_eq!(after.page, before.page);
        assert_eq!(after.graph_window, before.graph_window);
        assert_eq!(after.graph_trace, before.graph_trace);
    }
}

#[test]
fn graph_seconds_are_left_of_one_minute_and_wrap_to_three_hours() {
    use firmware_core::power_history::GraphWindow::*;
    let mut nav = Navigation::new(Page::Tabs(Tab::Graph), Settings::default());
    tap(&mut nav, OK);
    assert_eq!(tap(&mut nav, OK).graph_window, Auto);
    for window in [Hour3, Hour2] {
        assert_eq!(tap(&mut nav, LEFT).graph_window, window);
    }
    assert_eq!(tap(&mut nav, RIGHT).graph_window, Hour3);
    assert_eq!(tap(&mut nav, RIGHT).graph_window, Auto);
    assert_eq!(tap(&mut nav, RIGHT).graph_window, Sec10);
    assert_eq!(tap(&mut nav, OK).page, Page::Tabs(Tab::Graph));
    assert_eq!(tap(&mut nav, RIGHT).graph_window, Sec10);
}

#[test]
fn ripple_and_spectrum_share_a_hold_only_until_leaving_both_tabs() {
    for passive in [false, true] {
        let mut nav = Navigation::new(Page::Tabs(Tab::Ripple), Settings::default());
        nav.set_passthrough(passive);
        tap(&mut nav, OK);
        tap(&mut nav, LEFT);
        tap(&mut nav, OK);
        tap(&mut nav, RIGHT);
        tap(&mut nav, OK);
        assert!(tap(&mut nav, RIGHT).ripple_hold);
        let wave = tap(&mut nav, BACK);
        let fft = tap(&mut nav, RIGHT);
        assert_eq!(fft.page, Page::Tabs(Tab::Spectrum));
        assert_eq!(fft.page.view(), wave.page.view());
        assert!(fft.ripple_hold);
        assert_eq!(tap(&mut nav, OK).page, fft.page);
        let back = tap(&mut nav, LEFT);
        assert_eq!(back.page, wave.page);
        assert!(back.ripple_hold);
        assert_eq!(back.ripple_timebase, Timebase::Us30);
        assert_eq!(back.ripple_scale, Scale::Mv2);
        let stats = tap(&mut nav, LEFT);
        assert_eq!(stats.page, Page::Tabs(Tab::Stats));
        assert!(!stats.ripple_hold);
    }
}
