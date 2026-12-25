#![cfg(all(feature = "instruments", not(feature = "charging-logs")))]
use firmware_core::{buttons::*, lab::*, power_history::*, ripple::*, settings::Settings};
fn load(ma: u16) -> Sample {
    Sample {
        mv: 5000,
        ma,
        mw: u32::from(ma) * 5,
    }
}
fn feed(s: &mut Session, start: u64, stop: u64, ma: u16) {
    for t in (start..=stop).step_by(100) {
        s.sample(t, Some(load(ma)), Config::default(), false);
    }
}
#[test]
fn idle_alone_never_arms() {
    let mut s = Session::default();
    feed(&mut s, 100, 90000, 22);
    assert!(!s.armed && !s.done);
    feed(&mut s, 90100, 94000, 80);
    feed(&mut s, 94100, 180000, 22);
    assert!(!s.armed && !s.done);
}
#[test]
fn only_contiguous_low_readings_can_finish() {
    let mut s = Session::default();
    feed(&mut s, 100, 5400, 500);
    assert!(s.armed);
    feed(&mut s, 5500, 61200, 22);
    s.sample(61300, None, Config::default(), false);
    feed(&mut s, 61400, 70000, 22);
    feed(&mut s, 72000, 131900, 22);
    assert!(!s.done);
    feed(&mut s, 132000, 133000, 22);
    assert!(s.done);
    assert_eq!(s.event(0).unwrap().kind, Kind::Done);
    feed(&mut s, 133100, 138100, 500);
    assert!(s.armed && !s.done);
    assert_eq!(s.event(0).unwrap().kind, Kind::Resume);
    s.sample(
        138200,
        Some(load(20)),
        Config {
            end: 0,
            ..Default::default()
        },
        false,
    );
    assert!(!s.armed && !s.done);
}
#[test]
fn energy_splits_at_minute_boundary_and_ignores_outages() {
    let mut s = Session::default();
    feed(&mut s, 100, 60200, 1200);
    assert_eq!(s.total, 6000 * 60100);
    assert_eq!(s.avg_mw(), 6000);
    assert_eq!(s.above, s.measured);
    assert_eq!(s.interval, [600000, 360000000, 0, 0]);
    feed(&mut s, 70000, 80000, 0);
    assert_eq!(s.measured, 70100);
    assert_eq!(s.active, 60100);
    assert_eq!(s.avg_mw(), 5144);
    s.sample(
        80100,
        Some(load(200)),
        Config {
            watts: 20,
            ..Default::default()
        },
        false,
    );
    assert_eq!((s.compared, s.above), (100, 0));
    feed(&mut s, 500000, 500100, 0);
    assert_eq!(s.interval, [0; 4]);
}
#[test]
fn newest_sixteen_events_and_no_jump_after_history_reset() {
    let mut s = Session::default();
    let mut h = History::default();
    for i in 1..=64 {
        let p = Some(load(30));
        s.sample(i * 100, p, Config::default(), i % 2 == 0);
        h.sample(i * 100, p);
    }
    assert_eq!(s.count, 16);
    assert_eq!(s.event(15).unwrap().ms, 3400);
    assert!(s.event(16).is_none());
    // 32 dips so far, so number 28 is the fifth newest.
    let t = s.target(28, &h);
    assert_eq!((t.newest, t.count, t.event), (32, 16, 28));
    assert_eq!(t.trace, GraphTrace::Voltage);
    assert_eq!(
        h.auto_span()
            .age_ms(usize::from(t.point.unwrap()), h.block_phase()),
        800
    );
    let mut fresh = History::default();
    fresh.sample(6500, Some(load(30)));
    assert_eq!(s.target(0, &fresh).point, None);
}
#[test]
fn a_new_event_never_replaces_the_selected_one() {
    let mut s = Session::default();
    let h = History::default();
    let mut c = Controls {
        panel: Panel::Events,
        edit: 1,
        ..Controls::default()
    };
    // One dip every 200 ms: number n starts at n * 200 ms.
    let dips = |s: &mut Session, range: core::ops::RangeInclusive<u64>| {
        for n in range {
            s.sample(n * 200 - 100, Some(load(30)), Config::default(), false);
            s.sample(n * 200, Some(load(30)), Config::default(), true);
        }
    };
    let shown = |s: &Session, c: Controls| s.event(s.position(c.event).unwrap()).unwrap().ms;
    assert_eq!(s.position(0), None);
    c.step(false, s.target(c.event, &h));
    assert_eq!(c.event, 0);

    dips(&mut s, 1..=5);
    assert_eq!(shown(&s, c), 1000);
    c.step(false, s.target(c.event, &h));
    c.step(false, s.target(c.event, &h));
    assert_eq!((c.event, shown(&s, c)), (3, 600));
    dips(&mut s, 6..=18);
    assert_eq!((s.position(c.event), shown(&s, c)), (Some(15), 600));
    // Once dropped, the oldest one kept takes its place and stays reachable.
    dips(&mut s, 19..=25);
    assert_eq!(shown(&s, c), 2000);
    c.step(false, s.target(c.event, &h));
    assert_eq!((c.event, shown(&s, c)), (10, 2000));
    c.step(true, s.target(c.event, &h));
    assert_eq!(shown(&s, c), 2200);
    for _ in 0..30 {
        c.step(true, s.target(c.event, &h));
    }
    assert_eq!((c.event, shown(&s, c)), (25, 5000));
}
#[test]
fn a_dip_keeps_its_lowest_reading() {
    let mut s = Session::default();
    let mut read = |ms, mv, dip| {
        let sample = Some(Sample { mv, ma: 30, mw: 0 });
        s.sample(ms, sample, Config::default(), dip);
    };
    for (ms, mv, dip) in [
        (100, 5000, false),
        (200, 4400, true),
        (300, 3700, true),
        (400, 4200, true),
        (500, 5000, false),
        (600, 4450, true),
        (700, 5000, false),
    ] {
        read(ms, mv, dip);
    }
    let dip = |ms, value| Event {
        ms,
        kind: Kind::Dip,
        value,
        before: 5000,
    };
    assert_eq!(s.count, 2);
    assert_eq!(s.event(0), Some(dip(600, 4450)));
    assert_eq!(s.event(1), Some(dip(300, 3700)));
}
#[test]
fn transient_and_persistent_events_are_distinct() {
    let mut s = Session::default();
    feed(&mut s, 100, 600, 22);
    feed(&mut s, 700, 800, 400);
    feed(&mut s, 900, 1200, 600);
    assert_eq!(s.count, 1);
    assert_eq!(s.event(0).unwrap().value, 600);
    for t in (1300..=1800).step_by(100) {
        s.sample(
            t,
            Some(Sample {
                mv: 9000,
                ma: 600,
                mw: 5400,
            }),
            Config::default(),
            false,
        );
    }
    assert_eq!(s.event(0).unwrap().kind, Kind::Voltage);
}
#[test]
fn single_shot_requires_real_edge_and_reference() {
    let mut samples = [1900; SAMPLE_COUNT];
    samples[512..].fill(2100);
    let run = |edge, mv, reference| {
        analyze_triggered(
            &samples,
            Timebase::Us20,
            300,
            Trigger {
                edge,
                mv,
                single: true,
                generation: 7,
            },
            reference,
        )
    };
    let r = run(Edge::Rise, 10, Some(1300));
    assert_eq!(r.shot, Some((7, Some(1300))));
    assert_eq!(r.trace[0].min, 1900);
    assert_eq!(r.trace.last().unwrap().max, 2100);
    assert!(!run(Edge::Rise, 100, Some(1300)).triggered);
    assert!(!run(Edge::Fall, 0, Some(1300)).triggered);
    assert!(!run(Edge::Rise, 0, None).triggered);
    samples.reverse();
    let r = analyze_triggered(
        &samples,
        Timebase::Us20,
        300,
        Trigger {
            edge: Edge::Fall,
            mv: -5,
            single: true,
            generation: 8,
        },
        Some(1300),
    );
    assert!(r.shot.is_some());
}
#[test]
fn dim_can_be_disabled_and_recovers_on_a_key() {
    let c = Config::default();
    assert_eq!(c.brightness(4, 119), 4);
    assert_eq!(c.brightness(4, 120), 0);
    assert_eq!(c.brightness(4, 0), 4);
    assert_eq!(Config { dim: 0, ..c }.brightness(4, 1200), 4);
}
#[test]
fn events_jump_freezes_auto_and_sends_no_pd_request() {
    let mut n = Navigation::<false>::for_build(Page::Tabs(Tab::Stats), Settings::default());
    n.event_target = Target {
        newest: 1,
        count: 1,
        event: 1,
        trace: GraphTrace::Current,
        point: Some(10),
    };
    let mut tap = |key| {
        let mut v = Input::default();
        for b in [key, 0] {
            for _ in 0..DEFAULT_THRESHOLD {
                let (input, cmd) = n.update(b);
                assert!(cmd.is_none());
                v = input;
            }
        }
        v
    };
    assert_eq!(tap(OK).lab.panel, Panel::Dips);
    assert_eq!(tap(RIGHT).lab.panel, Panel::Session);
    assert_eq!(tap(RIGHT).lab.panel, Panel::Energy);
    assert_eq!(tap(RIGHT).lab.panel, Panel::Events);
    assert_eq!(tap(OK).lab.edit, 1);
    let v = tap(OK);
    assert_eq!(v.page, Page::Open(Open::Graph(GraphFocus::CursorA)));
    assert_eq!(v.cursors.a, 10);
    assert_eq!(v.graph_trace, GraphTrace::Current);
    assert_eq!(v.graph_window, GraphWindow::Auto);
}

#[test]
fn event_stays_in_its_bin_at_every_resolution() {
    // At 28.95 s the next bucket is closer, but it contains no spike.
    let mut session = Session::default();
    let mut h = History::default();
    for ms in (50..=660_050).step_by(100) {
        let s = Some(load(if ms == 28_950 { 1200 } else { 100 }));
        session.sample(ms, s, Config::default(), false);
        h.sample(ms, s);
        if [30_050, 91_050, 660_050].contains(&ms) {
            assert_eq!(session.event(0).unwrap().ms, 28_950);
            let target = session.target(0, &h);
            assert_eq!(target.trace, GraphTrace::Current);
            let offset = usize::from(target.point.unwrap());
            let peak = h
                .recent(GraphWindow::Auto)
                .nth(GraphWindow::Auto.points() - 1 - offset)
                .flatten()
                .unwrap();
            assert_eq!(peak.ma, if ms == 30_050 { 1200 } else { 210 }, "{ms}");
        }
    }
}

#[test]
fn expired_partial_block_does_not_jump_to_a_neighbour() {
    let mut session = Session::default();
    let mut h = History::default();
    for ms in [50, 150, 28_850, 28_950, 30_050, 10_800_050, 10_801_050] {
        let s = Some(load(if ms == 28_950 { 1200 } else { 100 }));
        session.sample(ms, s, Config::default(), false);
        h.sample(ms, s);
        if ms == 10_800_050 {
            assert!(session.target(0, &h).point.is_some());
        }
    }
    // The rolling block ring has reused the block starting at zero.
    assert_eq!(session.target(0, &h).point, None);
}
