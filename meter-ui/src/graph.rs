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
        Label::new().fixed(milli, 0).push(b"m")
    } else if milli.is_multiple_of(1000) {
        Label::new().fixed(milli / 1000, 0)
    } else if milli.is_multiple_of(100) {
        Label::new().fixed(milli / 100, 1)
    } else {
        Label::new().fixed(milli / 10, 2)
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
        Label::new().fixed(step, 0).push(b"m")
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
            None => core::array::from_fn(|_| Label::new().push(b"--.--")),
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
    hint(target, header, "< GRAPH     RIPPLE >");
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
    let GraphView {
        trace,
        window,
        focus,
        reset_hold,
    } = view;
    draw_header(target, header);
    let max = history.max(window);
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

    let large = firmware_core::buttons::large_text();
    let bottom = if full { FULL_BOTTOM } else { CONTENT_BOTTOM };
    // The overview's colours for each quantity.
    let (color, tint) = match trace {
        GraphTrace::Power => (WATTS, WATTS_TINT),
        GraphTrace::Voltage => (VOLTS, VOLTS_TINT),
        GraphTrace::Current => (AMPS, AMPS_TINT),
    };
    let scale = graph_scale(max.map_or(0, |max| trace.value(max)));
    let label_baseline = 35;
    let axis = axis_label(scale, trace, full);
    // Arrows surround the setting selected by Left/Right.
    let framed = |content: &str, focused: bool| {
        if focused {
            Label::new()
                .push(b"< ")
                .push(content.as_bytes())
                .push(b" >")
        } else {
            Label::new().push(content.as_bytes())
        }
    };
    let mut span = framed(window.label(), focus == Some(GraphFocus::Window));
    if full && let Some(column) = column_label(window) {
        span = span.push(b" ").push(column.as_bytes());
    }
    // The trace's letter in its colour; its name only while Left/Right choose it.
    let choosing = focus == Some(GraphFocus::Trace);
    let named = framed(
        if choosing {
            trace.label()
        } else {
            trace.letter()
        },
        choosing,
    );
    // Scale, trace and window share one line above the top grid line: use
    // the largest face that fits them, counting two characters for the gaps.
    let font = fit_text(
        large,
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
    // Quantise sample positions and the clock independently. A sample is
    // anchored to a fixed world pixel, so its slope cannot change as the
    // ring advances. Subtract the same whole-pixel offset from both
    // counters so their products still fit u32 on the three-hour view.
    const _: () = assert!(
        GraphWindow::Hour3.seconds() as u64 * 1000 * (PLOT_WIDTH as u64 + 2) <= u32::MAX as u64
    );
    let duration = window.seconds() as u32 * 1000;
    let step = duration / window.points() as u32;
    let newest = history.newest_ms(window);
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
        for sample in history.recent(window) {
            let x = PLOT_LEFT + (position / duration).saturating_sub(scroll + 1) as i32;
            position += step * PLOT_WIDTH;
            let Some(sample) = sample else {
                previous = None;
                continue;
            };
            let rise = (u64::from(trace.value(sample)) * (bottom - PLOT_TOP) as u64
                / u64::from(scale)) as i32;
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

    if full {
        return;
    }
    hint(
        target,
        header,
        match focus {
            None => "OK choose  hold OK reset",
            Some(GraphFocus::Trace) => "< > trace  OK time",
            Some(GraphFocus::Window) => "< > time  OK done",
        },
    );
}
