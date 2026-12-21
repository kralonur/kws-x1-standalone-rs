#![cfg(not(feature = "charging-logs"))]
use firmware_core::{
    buttons::*,
    dips::Detector,
    power_history::*,
    ripple::{SAMPLE_COUNT, Timebase},
    settings::Settings,
    spectrum::{Average, Filter, Options, Spectrum},
};
type Nav = Navigation<false>;
fn press(n: &mut Nav, button: u8, ms: u32) -> Input {
    let mut result = Input::default();
    for (bits, ticks) in [
        (button, (ms / POLL_MS).max(DEFAULT_THRESHOLD.into())),
        (0, DEFAULT_THRESHOLD.into()),
    ] {
        for _ in 0..ticks {
            let (input, command) = n.update(bits);
            assert_eq!(command, None);
            result = input;
        }
    }
    result
}
#[test]
fn cursors_preserve_the_reset_counter_and_never_request_power() {
    for pass in [true, false] {
        let mut nav = Nav::for_build(Page::Tabs(Tab::Graph), Settings::default());
        nav.set_passthrough(pass);
        press(&mut nav, OK, 0);
        press(&mut nav, RIGHT, 0);
        assert!(press(&mut nav, RIGHT, 0).voltage_zoom);
        press(&mut nav, OK, 0);
        let a = press(&mut nav, OK, 2200);
        assert_eq!(a.page, Page::Open(Open::Graph(GraphFocus::CursorA)));
        assert_eq!(a.graph_reset, 0);
        assert_eq!(press(&mut nav, LEFT, 0).cursors.a, 1);
        assert!(press(&mut nav, LEFT, 1200).cursors.a > 2);
        let b = press(&mut nav, OK, 0);
        assert_eq!(b.page, Page::Open(Open::Graph(GraphFocus::CursorB)));
        assert_eq!(b.cursors.a, b.cursors.b);
        let next = press(&mut nav, RIGHT, 0);
        assert_eq!(next.cursors.a, next.cursors.b + 1);
        assert_eq!(press(&mut nav, OK, 2200).graph_reset, 0);
        assert_eq!(press(&mut nav, OK, 0).page, Page::Tabs(Tab::Graph));
        press(&mut nav, OK, 0);
        press(&mut nav, OK, 650);
        assert_eq!(press(&mut nav, BACK, 0).page, Page::Tabs(Tab::Graph));
        assert_eq!(press(&mut nav, OK, 2200).graph_reset, 1);
    }
}
#[test]
fn all_windows_freeze_without_stalling_history_or_filling_gaps() {
    let mut h = History::default();
    for i in 0..=108000 {
        h.sample(
            i * 100,
            if i % 900 > 500 {
                None
            } else {
                Some(Sample {
                    mv: 5000,
                    ma: 800,
                    mw: 4000,
                })
            },
        );
    }
    let mut f = Frozen::default();
    let mut p = Cursors::default();
    for window in GraphWindow::ALL {
        p.start();
        f.update(&h, window, GraphTrace::Power, Some(p), 10800000);
        for (i, s) in h.recent(window).enumerate() {
            assert_eq!(f.value(window.points() - i - 1), s.map(|r| r.mw));
        }
        for _ in 0..700 {
            p.move_by(window, false, false, true);
        }
        assert_eq!(usize::from(p.a), window.points() - 1);
        assert_eq!(f.value(window.points()), None);
    }
    assert_eq!(f.value(0), None);
    h.sample(
        10860000,
        Some(Sample {
            mv: 9000,
            ma: 1000,
            mw: 9000,
        }),
    );
    h.sample(10861000, None);
    f.update(&h, GraphWindow::Hour3, GraphTrace::Power, Some(p), 10861000);
    assert_eq!(f.value(0), None);
    p.start();
    f.update(&h, GraphWindow::Hour3, GraphTrace::Power, Some(p), 10861000);
    assert_eq!(f.value(0), Some(9000));
}
#[test]
fn zoom_covers_real_extremes() {
    for min in (0..=65535).step_by(101) {
        for max in [min, (min + 81).min(65535), 65535] {
            let (low, high) = voltage_range(min, max);
            assert!(low <= min && high >= max && high - low >= 200);
            assert_eq!((high - low) % 5, 0);
        }
    }
}
#[test]
fn dips_require_a_stable_reference_recover_with_hysteresis_and_rearm() {
    let mut d = Detector::default();
    for i in 0..=10 {
        d.sample(i * 100, Some(5000));
    }
    assert_eq!(d.reference(), Some(5000));
    for (i, v) in [4510, 4500, 4321, 4650, 4750].into_iter().enumerate() {
        d.sample(1100 + i as u64 * 100, Some(v));
    }
    assert!(!d.active());
    assert_eq!(d.count, 1);
    let e = d.last.unwrap();
    assert_eq!((e.minimum, e.span_ms, e.truncated), (4321, 200, false));
    for i in 16..=40 {
        d.sample(i * 100, Some(4000));
    }
    assert_eq!(d.count, 2);
    assert_eq!(d.reference(), Some(4000));
    assert!(d.last.unwrap().truncated);
    d.sample(4100, None);
    d.sample(4200, Some(3000));
    assert_eq!(d.count, 2);
    assert_eq!(d.reference(), None);
}
#[test]
fn discontinuities_do_not_turn_into_dips() {
    let mut d = Detector::default();
    for i in 0..=12 {
        d.sample(i * 100, Some(20000));
    }
    d.sample(2300, Some(5000));
    assert_eq!(d.count, 0);
    for i in 24..=34 {
        d.sample(i * 100, Some(5000));
    }
    d.sample(3500, Some(4000));
    d.sample(3600, None);
    assert_eq!(d.count, 1);
    assert_eq!(d.last.unwrap().span_ms, 0);
    assert!(d.last.unwrap().truncated);
    assert!(!d.active());
}
#[test]
fn controls_cycle_and_separate_resets() {
    let mut n = Nav::for_build(Page::Tabs(Tab::Spectrum), Settings::default());
    assert_eq!(press(&mut n, OK, 0).page.tab(), Some(Tab::Spectrum));
    for value in [4, 8, 16, 1] {
        assert_eq!(press(&mut n, RIGHT, 0).fft.average.frames(), value);
    }
    press(&mut n, OK, 0);
    assert!(press(&mut n, RIGHT, 1000).fft.hold);
    assert_eq!(press(&mut n, OK, 650).fft.generation, 1);
    assert_eq!(press(&mut n, OK, 0).page, Page::Tabs(Tab::Spectrum));
    let mut n = Nav::for_build(Page::Tabs(Tab::Stats), Settings::default());
    assert_eq!(press(&mut n, OK, 0).page, Page::Open(Open::Dips));
    let reset = press(&mut n, OK, 650);
    assert_eq!((reset.dips_reset, reset.graph_reset), (1, 0));
    assert_eq!(press(&mut n, OK, 0).page, Page::Tabs(Tab::Stats));
}
#[test]
fn fft_uses_common_gain_and_discards_old_peaks_after_reset_or_retime() {
    let tone = |bin: f32, amp: f32| {
        std::array::from_fn(|i| {
            (2000. + amp * (std::f32::consts::TAU * i as f32 * bin / SAMPLE_COUNT as f32).sin())
                .round() as u16
        })
    };
    let loud = tone(40., 900.);
    let quiet = tone(200., 300.);
    let mut scratch = [0.; SAMPLE_COUNT];
    let mut filter = Filter::default();
    let mut options = Options::default();
    let t = Timebase::Us20;
    assert_eq!(
        filter.capture(&loud, &mut scratch, t, options),
        Spectrum::new(&loud, &mut scratch)
    );
    options.hold = true;
    filter.capture(&loud, &mut scratch, t, options);
    let s = filter.capture(&quiet, &mut scratch, t, options);
    assert_eq!(s.envelope.iter().max(), Some(&255));
    assert!((84..=86).contains(s.bars.iter().max().unwrap()));
    options.generation += 1;
    let s = filter.capture(&quiet, &mut scratch, t, options);
    assert_eq!(s.bars, s.envelope);
    options.average = Average::Four;
    filter.capture(&loud, &mut scratch, t, options);
    let blended = filter.capture(&quiet, &mut scratch, t, options);
    assert_eq!(blended.peaks[0], Some(40 * 16));
    let reset = filter.capture(&quiet, &mut scratch, Timebase::Us30, options);
    assert_eq!(reset.peaks[0], Some(200 * 16));
    assert_eq!(reset.bars, reset.envelope);
}

#[test]
fn graph_header_uses_fresh_values_and_clears_on_missing_input() {
    let mut d = GraphReadout::default();
    let mut h = History::default();
    let a = Some(Sample {
        mv: 9000,
        ma: 3000,
        mw: 27000,
    });
    let b = Some(Sample {
        mv: 5000,
        ma: 1000,
        mw: 5000,
    });
    h.sample(10, a);
    assert!(d.update(10, h.live(), GraphTrace::Voltage));
    h.sample(120, b);
    assert_eq!(h.live(), b);
    assert_eq!(h.recent(GraphWindow::Sec10).last().flatten(), a);
    assert!(!d.update(120, h.live(), GraphTrace::Voltage));
    assert_eq!(d.sample, a);
    assert!(d.update(250, h.live(), GraphTrace::Voltage));
    assert_eq!(d.sample, b);
    assert!(d.update(280, None, GraphTrace::Voltage));
    assert_eq!(d.sample, None);
    assert!(d.update(300, b, GraphTrace::Voltage));
    let c = Some(Sample {
        mv: 5000,
        ma: 2000,
        mw: 10000,
    });
    assert!(!d.update(500, c, GraphTrace::Voltage));
    assert_eq!(d.sample, c);
    assert!(d.update(750, b, GraphTrace::Current));
    assert!(d.update(1000, a, GraphTrace::Power));
}
