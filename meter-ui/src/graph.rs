use super::*;
use firmware_core::buttons::GraphFocus;
use firmware_core::power_history::{GraphTrace, GraphWindow, History, Sample};

const GRAPH_LABEL_GAP: i32 = 6;
const PLOT_TOP: i32 = 38;
const PLOT_LEFT: i32 = LEFT - 4;
const PLOT_WIDTH: u32 = 230;
const PLOT_RIGHT: i32 = PLOT_LEFT + PLOT_WIDTH as i32 - 2;
const FULL_BOTTOM: i32 = 133;
const _: () = assert!(PLOT_TOP < CONTENT_BOTTOM && FULL_BOTTOM < 135);

/// The graph's full scale is the peak plus this headroom, in percent,
/// rounded up to one of these steps (times a power of ten), so the top line
/// is a round number the trace stays below: e.g. 22 W becomes 25 W.
const GRAPH_HEADROOM_PERCENT: u64 = 10;
const GRAPH_SCALE_STEPS: [u64; 10] = [10, 12, 15, 20, 25, 30, 40, 50, 60, 80];

/// Full scale for a `peak` in milli-units, in milli-units.
fn graph_scale(peak: u32) -> u32 {
    let wanted = (u64::from(peak) * (100 + GRAPH_HEADROOM_PERCENT)).div_ceil(100);
    let mut decade = 1;
    loop {
        if let Some(step) = GRAPH_SCALE_STEPS
            .iter()
            .map(|step| step * decade)
            // Only 12 milli-units would give a fractional milli-unit per row.
            .find(|step| *step >= wanted && *step != 12)
        {
            return u32::try_from(step).unwrap_or(u32::MAX);
        }
        decade *= 10;
    }
}

/// A full scale in milli-units as its shortest exact decimal, e.g. 25000
/// is "25", 1500 is "1.5" and 250 is "0.25".
fn scale_label(milli: u32) -> Label {
    if milli < 100 {
        Label::number(milli, 0).push(b"m")
    } else if milli.is_multiple_of(1000) {
        Label::number(milli / 1000, 0)
    } else if milli.is_multiple_of(100) {
        Label::number(milli / 100, 1)
    } else {
        Label::number(milli / 10, 2)
    }
}

// Ten time divisions and five amplitude divisions. Draw over the tint
// and under the trace so even a horizontal plateau stays legible.
const ROWS: u32 = 5;
const COLS: u32 = 10;

fn grid<D: Target>(target: &mut D, bottom: i32) {
    let height = (bottom - PLOT_TOP) as u32;
    for i in 0..=COLS {
        let x = PLOT_LEFT + (i * PLOT_WIDTH / COLS).min(PLOT_WIDTH - 1) as i32;
        let color = if i == COLS / 2 {
            Rgb565::new(9, 20, 11)
        } else {
            RULE
        };
        fill(
            target,
            Rectangle::new(Point::new(x, PLOT_TOP), Size::new(1, height + 1)),
            color,
        );
    }
    for i in 0..=ROWS {
        let y = bottom - (i * height / ROWS) as i32;
        fill(
            target,
            Rectangle::new(Point::new(PLOT_LEFT, y), Size::new(PLOT_WIDTH, 1)),
            RULE,
        );
    }
}

fn axis_label(scale: u32, trace: GraphTrace, full: bool) -> Label {
    let unit = trace.unit().as_bytes();
    let top = scale_label(scale).push(unit);
    if !full {
        return top;
    }
    let step = scale / ROWS;
    let value = if step < 1000 {
        Label::number(step, 0).push(b"m")
    } else {
        scale_label(step)
    };
    top.push(b" ")
        .push(value.as_str().as_bytes())
        .push(unit)
        .push(b"/div")
}

/// Time per grid column, on the 3 h view only, where 18 minutes does not
/// follow at a glance from the window. "min", not "m", which reads as milli.
fn column_label(window: GraphWindow) -> Option<&'static str> {
    // Fixed text costs less flash than formatting; this keeps it true.
    const _: () = assert!(GraphWindow::Hour3.seconds() == 18 * 60 * COLS as usize);
    (window == GraphWindow::Hour3).then_some("18min/div")
}

/// Separate read-only tab. Use exactly the same history and time window as Graph.
#[inline(never)]
pub fn draw_stats<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    history: &History,
    window: GraphWindow,
) {
    draw_header(target, header);
    for (x, label, color) in [
        (58, "NOW", WHITE),
        (120, window.label(), CYAN),
        (182, "MAX", MAGENTA),
    ] {
        text(
            target,
            &BOLD,
            label,
            Point::new(x, 35),
            HorizontalAlignment::Center,
            color,
        );
    }
    rule(target, 39);
    for (x, sample) in [(99, history.now(window)), (217, history.max(window))] {
        let values = match sample {
            Some(Sample { mv, ma, mw }) => [
                Label::new().hundredths(mv.into()),
                Label::new().hundredths(ma.into()),
                Label::new().watts(mw),
            ],
            None => core::array::from_fn(|_| Label::starting(b"--.--")),
        };
        for (value, (y, unit, color)) in
            values
                .iter()
                .zip([(62, "V", VOLTS), (89, "A", AMPS), (116, "W", WATTS)])
        {
            text(
                target,
                &READING,
                value.as_str(),
                Point::new(x, y),
                HorizontalAlignment::Right,
                color,
            );
            text(
                target,
                &BOLD,
                unit,
                Point::new(x + UNIT_GAP, y),
                HorizontalAlignment::Left,
                color,
            );
        }
    }
    #[cfg(feature = "charging-logs")]
    hint(target, header, "< GRAPH     RIPPLE >");
    #[cfg(not(feature = "charging-logs"))]
    hint(target, header, "< GRAPH   OK dips   RIPPLE >");
}

/// Screen columns crossed by the clock. Redraw only on a new pixel or new data.
pub fn graph_pixel(window: GraphWindow, now_ms: u64) -> u64 {
    now_ms * u64::from(PLOT_WIDTH) / (window.seconds() as u64 * 1000)
}

/// What the graph page shows, and the state of its controls.
#[derive(Clone, Copy, Debug)]
pub struct GraphView {
    /// The quantity plotted.
    pub trace: GraphTrace,
    /// How far back the graph reaches.
    pub window: GraphWindow,
    /// What Left/Right change, once opened.
    pub focus: Option<GraphFocus>,
    /// The reset hold's progress, out of [`RESET_STEPS`].
    pub reset_hold: u8,
}

#[cfg(not(feature = "charging-logs"))]
#[derive(Default)]
pub struct GraphTools<'a> {
    pub live: Option<Sample>,
    pub zoom: bool,
    pub cursors: Option<(
        &'a firmware_core::power_history::Frozen,
        firmware_core::power_history::Cursors,
    )>,
}

#[cfg(not(feature = "charging-logs"))]
fn age(slot: u16, window: GraphWindow) -> Label {
    let ms = u32::from(slot) * (window.seconds() as u32 * 1000 / window.points() as u32);
    if window.fast() {
        return Label::number(ms / 100, 1).push(b"s");
    }
    let seconds = ms / 1000;
    if seconds < 60 {
        return Label::number(seconds, 0).push(b"s");
    }
    let label = if seconds >= 3600 {
        Label::number(seconds / 3600, 0).push(b"h")
    } else {
        Label::new()
    };
    label
        .fixed(seconds / 60 % 60, 0)
        .push(b"m")
        .fixed(seconds % 60, 0)
        .push(b"s")
}

#[cfg(not(feature = "charging-logs"))]
fn values<D: Target>(target: &mut D, view: GraphView, tools: &GraphTools<'_>) {
    let Some((data, pos)) = tools.cursors else {
        return;
    };
    let unit = view.trace.unit().as_bytes();
    let second = view.focus == Some(GraphFocus::CursorB);
    for (name, slot, x, align, color) in [
        (b"A", pos.a, LEFT, HorizontalAlignment::Left, WHITE),
        (b"B", pos.b, RIGHT, HorizontalAlignment::Right, MAGENTA),
    ] {
        if !second && name == b"B" {
            text(
                target,
                &BOLD,
                "OK set B",
                Point::new(RIGHT, 35),
                align,
                MUTED,
            );
            break;
        }
        let label = Label::starting(name).push(b" ");
        let label = match data.value(slot.into()) {
            Some(v) => label.fixed(v, 3).push(unit),
            None => label.push(b"--"),
        };
        text(
            target,
            &BOLD,
            label.as_str(),
            Point::new(x, 35),
            align,
            color,
        );
    }
    let footer = if second {
        let dt = age(pos.a.abs_diff(pos.b), view.window);
        let info = Label::starting(b"dt ")
            .push(dt.as_str().as_bytes())
            .push(b"  B-A ");
        if let (Some(a), Some(b)) = (data.value(pos.a.into()), data.value(pos.b.into())) {
            info.push(if b < a { b"-" } else { b"+" })
                .fixed(a.abs_diff(b), 3)
                .push(unit)
        } else {
            info.push(b"--")
        }
    } else {
        Label::starting(b"A  -")
            .push(age(pos.a, view.window).as_str().as_bytes())
            .push(b"   ")
            .push(view.window.label().as_bytes())
            .push(b"  HOLD")
    };
    text(
        target,
        fit_text(footer.len, 224),
        footer.as_str(),
        Point::new(WIDTH as i32 / 2, HINT_BASELINE),
        HorizontalAlignment::Center,
        if second { MAGENTA } else { WHITE },
    );
}

/// The graph: the view's trace over its window at `now_ms`, newest on the
/// right, from zero to a round full scale above the window's highest point.
#[inline(never)]
pub fn draw_graph<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    history: &History,
    view: GraphView,
    now_ms: u64,
) {
    draw_scope(
        target,
        header,
        history,
        view,
        now_ms,
        #[cfg(not(feature = "charging-logs"))]
        GraphTools {
            live: history.live(),
            ..GraphTools::default()
        },
    )
}

#[inline(never)]
pub fn draw_scope<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    history: &History,
    view: GraphView,
    now_ms: u64,
    #[cfg(not(feature = "charging-logs"))] tools: GraphTools<'_>,
) {
    let GraphView {
        trace,
        window,
        focus,
        reset_hold,
    } = view;
    draw_header(target, header);
    #[cfg(feature = "charging-logs")]
    let max = history.max(window);
    #[cfg(not(feature = "charging-logs"))]
    let frozen = tools.cursors.map(|(data, _)| data);
    #[cfg(not(feature = "charging-logs"))]
    let samples = || {
        history
            .recent(window)
            .enumerate()
            .map(|(index, sample)| match frozen {
                Some(data) => data.value(window.points() - 1 - index),
                None => sample.map(|s| trace.value(s)),
            })
    };
    let full = focus.is_none()
        && matches!(
            header,
            Header::Tabs {
                level: Level::Tabs,
                ..
            }
        );
    if reset_hold != 0 {
        sweep(
            target,
            Rectangle::new(Point::new(4, 23), Size::new(232, 14)),
            reset_hold,
        );
    }

    let bottom = if full { FULL_BOTTOM } else { CONTENT_BOTTOM };
    // The overview's colours for each quantity.
    let (color, tint) = match trace {
        GraphTrace::Power => (WATTS, WATTS_TINT),
        GraphTrace::Voltage => (VOLTS, VOLTS_TINT),
        GraphTrace::Current => (AMPS, AMPS_TINT),
    };
    #[cfg(not(feature = "charging-logs"))]
    {
        // The GRAPH strip ends at x=111 and the group dots start at x=206.
        // NOW distinguishes live values from A/B on the frozen trace.
        let label = if frozen.is_some() {
            Label::starting(b"NOW ")
        } else {
            Label::new()
        };
        let value = match tools.live {
            Some(sample) => label.fixed(trace.value(sample), 3),
            None => label.push(b"--"),
        }
        .push(trace.unit().as_bytes());
        text(
            target,
            fit_text(value.len, 80),
            value.as_str(),
            Point::new(199, TITLE_BASELINE),
            HorizontalAlignment::Right,
            if tools.live.is_some() { color } else { MUTED },
        );
    }
    #[cfg(feature = "charging-logs")]
    let scale = graph_scale(max.map_or(0, |max| trace.value(max)));
    #[cfg(not(feature = "charging-logs"))]
    let (base, scale, zoom) = {
        let (min, max) = samples()
            .flatten()
            .fold((u32::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
        if tools.zoom && trace == GraphTrace::Voltage && min <= max {
            let (low, high) = firmware_core::power_history::voltage_range(min, max);
            (low, high - low, true)
        } else {
            (0, graph_scale(max), false)
        }
    };
    #[cfg(not(feature = "charging-logs"))]
    let zoom_selected = tools.zoom && trace == GraphTrace::Voltage;
    #[cfg(feature = "charging-logs")]
    let zoom_selected = false;
    #[cfg(feature = "charging-logs")]
    let zoom = false;
    #[cfg(not(feature = "charging-logs"))]
    let cursor = frozen.is_some();
    #[cfg(feature = "charging-logs")]
    let cursor = false;
    if !cursor {
        let label_baseline = 35;
        let axis = axis_label(scale, trace, full);
        #[cfg(not(feature = "charging-logs"))]
        let axis = if zoom {
            Label::number(base / 10, 2)
                .push(b"-")
                .push(scale_label(base + scale).as_str().as_bytes())
                .push(b"V")
        } else {
            axis
        };
        // Arrows surround the setting selected by Left/Right.
        let framed = |content: &str, focused: bool| {
            if focused {
                Label::starting(b"< ").push(content.as_bytes()).push(b" >")
            } else {
                Label::starting(content.as_bytes())
            }
        };
        let mut span = framed(window.label(), focus == Some(GraphFocus::Window));
        if full
            && !zoom
            && let Some(column) = column_label(window)
        {
            span = span.push(b" ").push(column.as_bytes());
        }
        // The trace's letter in its colour; its name only while Left/Right choose it.
        let choosing = focus == Some(GraphFocus::Trace);
        let named = framed(
            if zoom_selected {
                "ZOOM"
            } else if choosing {
                trace.label()
            } else {
                trace.letter()
            },
            choosing,
        );
        // Scale, trace and window share one line above the top grid line: use
        // the largest face that fits them, counting two characters for the gaps.
        let font = fit_text(
            axis.len + named.len + span.len + 2,
            (PLOT_RIGHT - PLOT_LEFT - 2) as usize,
        );
        text(
            target,
            font,
            axis.as_str(),
            Point::new(PLOT_LEFT + 2, label_baseline),
            HorizontalAlignment::Left,
            MUTED,
        );
        let span_width = width(font, span.as_str());
        text(
            target,
            font,
            span.as_str(),
            Point::new(PLOT_RIGHT, label_baseline),
            HorizontalAlignment::Right,
            if focus == Some(GraphFocus::Window) {
                CYAN
            } else {
                MUTED
            },
        );
        text(
            target,
            font,
            named.as_str(),
            Point::new(PLOT_RIGHT - span_width - GRAPH_LABEL_GAP, label_baseline),
            HorizontalAlignment::Right,
            color,
        );
    }
    // Quantise sample positions and the clock independently. A sample is
    // anchored to a fixed world pixel, so its slope cannot change as the
    // ring advances. Subtract the same whole-pixel offset from both
    // counters so their products still fit u32 on the three-hour view.
    const _: () = assert!(
        GraphWindow::Hour3.seconds() as u64 * 1000 * (PLOT_WIDTH as u64 + 2) <= u32::MAX as u64
    );
    let duration = window.seconds() as u32 * 1000;
    let step = duration / window.points() as u32;
    #[cfg(feature = "charging-logs")]
    let newest = history.newest_ms(window);
    #[cfg(not(feature = "charging-logs"))]
    let (newest, now_ms) = frozen.map_or_else(
        || (history.newest_ms(window), now_ms),
        |data| (data.newest, data.now),
    );
    let phase = (newest % u64::from(duration)) as u32 * PLOT_WIDTH % duration;
    let elapsed = now_ms.saturating_sub(newest).min(u64::from(duration)) as u32;
    let scroll = (phase + elapsed * PLOT_WIDTH) / duration;
    let edge = PLOT_LEFT + PLOT_WIDTH as i32 - 1;
    for shade in [true, false] {
        if !shade {
            grid(target, bottom);
        }
        let mut previous: Option<Point> = None;
        let mut position = phase + step * PLOT_WIDTH;
        #[cfg(not(feature = "charging-logs"))]
        let points = samples();
        #[cfg(feature = "charging-logs")]
        let points = history.recent(window);
        for sample in points {
            let x = PLOT_LEFT + (position / duration).saturating_sub(scroll + 1) as i32;
            position += step * PLOT_WIDTH;
            let Some(sample) = sample else {
                previous = None;
                continue;
            };
            #[cfg(not(feature = "charging-logs"))]
            let value = sample.saturating_sub(base);
            #[cfg(feature = "charging-logs")]
            let value = trace.value(sample);
            let rise = (u64::from(value) * (bottom - PLOT_TOP) as u64 / u64::from(scale)) as i32;
            let point = Point::new(x, bottom - rise);
            if shade {
                let next = PLOT_LEFT + (position / duration).saturating_sub(scroll + 1) as i32;
                let width = (next.min(edge + 1) - x).max(1) as u32;
                fill(
                    target,
                    Rectangle::new(point, Size::new(width, rise as u32 + 1)),
                    tint,
                );
            } else {
                // Draw all transitions, including min and max on the same
                // pixel. A second stroke keeps steep edges visible in motion.
                let from = previous.unwrap_or(point);
                line(target, from, point, color);
                if from.y.abs_diff(point.y) > 2 * from.x.abs_diff(point.x) && from.x > PLOT_LEFT {
                    let offset = Point::new(1, 0);
                    line(target, from - offset, point - offset, color);
                }
            }
            previous = Some(point);
        }
        // Keep the latest bucket visible to the right while time advances.
        if !shade && let Some(last) = previous {
            line(target, last, Point::new(edge, last.y), color);
        }
    }

    #[cfg(not(feature = "charging-logs"))]
    if let Some((data, pos)) = tools.cursors {
        let second = focus == Some(GraphFocus::CursorB);
        for (slot, ink, active) in [(pos.a, WHITE, !second), (pos.b, MAGENTA, second)] {
            if !second && ink == MAGENTA {
                break;
            }
            let position = phase + (window.points() as u32 - u32::from(slot)) * step * PLOT_WIDTH;
            let x = PLOT_LEFT + (position / duration).saturating_sub(scroll + 1) as i32;
            for y in (PLOT_TOP..bottom).step_by(5) {
                line(
                    target,
                    Point::new(x, y),
                    Point::new(x, (y + 2).min(bottom)),
                    ink,
                );
            }
            if active {
                fill(
                    target,
                    Rectangle::new(Point::new(x - 2, PLOT_TOP), Size::new(5, 3)),
                    ink,
                );
            }
            if let Some(v) = data.value(slot.into()) {
                let rise = (u64::from(v.saturating_sub(base)) * (bottom - PLOT_TOP) as u64
                    / u64::from(scale)) as i32;
                fill(
                    target,
                    Rectangle::new(Point::new(x - 2, bottom - rise - 2), Size::new(5, 5)),
                    ink,
                );
            }
        }
        values(target, view, &tools);
        return;
    }
    if full {
        return;
    }
    hint(
        target,
        header,
        match focus {
            None => "OK choose  hold OK reset",
            #[cfg(not(feature = "charging-logs"))]
            Some(GraphFocus::Trace) => "<> trace OK time hold OK A/B",
            #[cfg(not(feature = "charging-logs"))]
            Some(GraphFocus::Window) => "<> time OK done hold OK A/B",
            #[cfg(not(feature = "charging-logs"))]
            Some(GraphFocus::CursorA | GraphFocus::CursorB) => "",
            #[cfg(feature = "charging-logs")]
            Some(GraphFocus::Trace) => "< > trace  OK time",
            #[cfg(feature = "charging-logs")]
            Some(GraphFocus::Window) => "< > time  OK done",
        },
    );
}

#[cfg(not(feature = "charging-logs"))]
pub fn draw_dips<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    dips: &firmware_core::dips::Detector,
) {
    draw_header(target, header);
    let status = if dips.active() {
        "LOW"
    } else if dips.reference().is_some() {
        "ARMED"
    } else {
        "WAIT"
    };
    let voltage = |v: Option<u32>| {
        v.map_or_else(
            || Label::starting(b"--"),
            |v| Label::number(v, 3).push(b"V"),
        )
    };
    let count = Label::number(dips.count, 0)
        .push(b"  ")
        .push(status.as_bytes());
    let duration = match dips.last {
        None => Label::starting(b"--"),
        Some(event) if event.span_ms == 0 => Label::starting(b"1 sample"),
        Some(event) => Label::starting(if event.truncated || dips.active() {
            b">="
        } else {
            b""
        })
        .fixed_u64(event.span_ms, 3)
        .push(b"s"),
    };
    for (i, (name, value, color)) in [
        ("DIPS -10%", count, YELLOW),
        ("Reference", voltage(dips.reference()), WHITE),
        ("Last from", voltage(dips.last.map(|e| e.reference)), CYAN),
        ("Minimum", voltage(dips.last.map(|e| e.minimum)), ORANGE),
        ("Observed", duration, WHITE),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 35 + 20 * i as i32;
        text(
            target,
            &BOLD,
            name,
            Point::new(LEFT, y),
            HorizontalAlignment::Left,
            MUTED,
        );
        text(
            target,
            fit_text(value.len, 138),
            value.as_str(),
            Point::new(RIGHT, y),
            HorizontalAlignment::Right,
            color,
        );
    }
    hint(target, header, "OK stats   hold OK clear");
}
