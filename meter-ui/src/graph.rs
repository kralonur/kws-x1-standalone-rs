use super::*;
use firmware_core::buttons::GraphFocus;
use firmware_core::power_history::{GraphTrace, GraphWindow, History, Sample};

/// Space between the trace and window labels, and the baseline of the
/// labels inside the plot (full scale, trace, window) below its top line,
/// in pixels.
const GRAPH_LABEL_GAP: i32 = 6;
const GRAPH_SCALE_LABEL_BELOW_TOP: i32 = 10;
/// Power graph: the now/max values in an outlined card above the plot,
/// sitting like a value and padding 3 px above its bottom edge, and the
/// plot filling the rest 2 clear rows under it.
const GRAPH_ROW_VALUE: i32 = LABEL_BELOW_EDGE + 2 + GRAPH_VALUES_INK;
const GRAPH_ROW_CARD: Rectangle = Rectangle::new(
    Point::new(4, OUTLINED_TOP),
    Size::new(232, (GRAPH_ROW_VALUE + OVERVIEW_PAD + 1) as u32),
);
const PLOT_TOP: i32 = GRAPH_ROW_CARD.top_left.y + GRAPH_ROW_CARD.size.height as i32 + OUTLINED_GAP;
const PLOT: Rectangle = Rectangle::new(
    Point::new(LEFT - 4, PLOT_TOP),
    Size::new(230, (CONTENT_BOTTOM - PLOT_TOP + 1) as u32),
);
/// Right edge of the labels inside the plot.
const PLOT_RIGHT: i32 = PLOT.top_left.x + PLOT.size.width as i32 - 2;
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
            .find(|step| *step >= wanted)
        {
            return u32::try_from(step).unwrap_or(u32::MAX);
        }
        decade *= 10;
    }
}

/// A full scale in milli-units as its shortest exact decimal, e.g. 25000
/// is "25", 1500 is "1.5" and 250 is "0.25".
fn scale_label(milli: u32) -> Label {
    if milli.is_multiple_of(1000) {
        Label::new().fixed(milli / 1000, 0)
    } else if milli.is_multiple_of(100) {
        Label::new().fixed(milli / 100, 1)
    } else {
        Label::new().fixed(milli / 10, 2)
    }
}

/// The now/max card: the latest second's and the window's highest volts,
/// amps and watts ("9.01/9.10V") in the overview's colours, dashes for
/// either without a reading, spread across the card with equal gaps under
/// a `NOW/MAX` label.
fn graph_row<D: Target>(target: &mut D, now: Option<Sample>, max: Option<Sample>, reset_hold: u8) {
    let large = firmware_core::buttons::large_text();
    let pair = |value: fn(Label, Sample) -> Label, blank: &[u8], unit: &[u8]| {
        let half = |sample: Option<Sample>, label: Label| match sample {
            Some(sample) => value(label, sample),
            None => label.push(blank),
        };
        let current = half(now, Label::new());
        let current = if large { current.push(unit) } else { current };
        half(max, current.push(b"/")).push(unit)
    };
    let values = [
        pair(|l, s| l.hundredths(s.mv.into()), b"--.--", b"V"),
        pair(|l, s| l.hundredths(s.ma.into()), b"-.--", b"A"),
        pair(|l, s| l.watts(s.mw), b"--.--", b"W"),
    ];
    if large {
        // Keep both readings and their units; the legend has a separate line.
        sweep(target, Rectangle::new(Point::new(4, 23), Size::new(232, 29)), reset_hold);
        for (y, name, color) in [(35, "NOW", WHITE), (49, "MAX", MAGENTA)] {
            text(target, &BOLD, name, Point::new(LEFT, y), HorizontalAlignment::Left, color);
        }
        for ((value, x), color) in values.iter().zip([98, 164, RIGHT]).zip([VOLTS, AMPS, WATTS]) {
            if let Some((now, max)) = value.as_str().split_once('/') {
                for (line, y) in [(now, 35), (max, 49)] {
                    text(target, fit_text(true, line.len(), 62), line, Point::new(x, y),
                        HorizontalAlignment::Right, color);
                }
            }
        }
        return;
    }
    let area = GRAPH_ROW_CARD;
    outlined_card(target, area, "NOW/MAX", WHITE, reset_hold);
    let label = Point::new(
        area.top_left.x + OUTLINED_LABEL_LEFT,
        area.top_left.y + LABEL_BELOW_EDGE,
    );
    text(
        target,
        &SMALL,
        "/MAX",
        label + Point::new(width(&SMALL, "NOW"), 0),
        HorizontalAlignment::Left,
        MAGENTA,
    );
    let left = area.top_left.x + PAD;
    let right = area.top_left.x + area.size.width as i32 - PAD;
    let widths = values
        .each_ref()
        .map(|value| width(&GRAPH_VALUES, value.as_str()));
    let gap = (right - left - widths.iter().sum::<i32>()) / (widths.len() as i32 - 1);
    let mut x = left;
    for ((value, width), color) in values.iter().zip(widths).zip([VOLTS, AMPS, WATTS]) {
        text(
            target,
            &GRAPH_VALUES,
            value.as_str(),
            Point::new(x, area.top_left.y + GRAPH_ROW_VALUE),
            HorizontalAlignment::Left,
            color,
        );
        x += width + gap;
    }
}

/// The graph: `trace` over the last `window`, newest on the right, from zero
/// to a round full scale above the window's highest second. `focus` is what Left/Right
/// change, once opened; `reset_hold` the reset hold's progress.
#[inline(never)]
pub fn draw_graph<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    history: &History,
    trace: GraphTrace,
    window: GraphWindow,
    focus: Option<GraphFocus>,
    reset_hold: u8,
) {
    draw_header(target, header);
    let max = history.max(window);
    graph_row(target, history.latest(), max, reset_hold);

    let large = firmware_core::buttons::large_text();
    let top = if large { 67 } else { PLOT.top_left.y };
    let bottom = CONTENT_BOTTOM;
    // Full scale, half scale and zero.
    for y in [top, (top + bottom) / 2, bottom] {
        fill(
            target,
            Rectangle::new(
                Point::new(PLOT.top_left.x, y),
                Size::new(PLOT.size.width, 1),
            ),
            RULE,
        );
    }
    // The overview's colours for each quantity.
    let (color, tint) = match trace {
        GraphTrace::Power => (WATTS, WATTS_TINT),
        GraphTrace::Voltage => (VOLTS, VOLTS_TINT),
        GraphTrace::Current => (AMPS, AMPS_TINT),
    };
    let scale = graph_scale(max.map_or(0, |max| trace.value(max)));
    let label_baseline = if large { 63 } else { top + GRAPH_SCALE_LABEL_BELOW_TOP };
    let font = if large { &BOLD } else { &PLAIN };
    // Drawn first, so the trace stays on top where they meet.
    text(
        target,
        font,
        scale_label(scale).push(trace.unit().as_bytes()).as_str(),
        Point::new(PLOT.top_left.x + 2, label_baseline),
        HorizontalAlignment::Left,
        MUTED,
    );
    // Top right of the plot, under the trace like the scale: the trace in
    // its colour, then the window; arrows round the one Left/Right change.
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
    let span = framed(window.label(), focus == Some(GraphFocus::Window));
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
        framed(trace.label(), focus == Some(GraphFocus::Trace)).as_str(),
        Point::new(PLOT_RIGHT - span_width - GRAPH_LABEL_GAP, label_baseline),
        HorizontalAlignment::Right,
        color,
    );
    // A column per second, or, when the window has more seconds than the
    // plot has pixels, the highest of the seconds a pixel column covers, so
    // a short peak stays visible and still reaches the top.
    let style = (color, tint, (bottom - top) as u32);
    let seconds = window.seconds();
    let columns = seconds.min(PLOT.size.width as usize);
    let mut previous = None;
    let mut column = (0, None);
    for (second, sample) in history.recent(window).enumerate() {
        let index = second * columns / seconds;
        if index != column.0 {
            plot_column(target, column, columns, scale, style, &mut previous);
            column = (index, None);
        }
        column.1 = column.1.max(sample.map(|sample| trace.value(sample)));
    }
    plot_column(target, column, columns, scale, style, &mut previous);

    hint(
        target,
        header,
        match focus {
            None => "< > tabs  OK choose  hold OK reset",
            Some(GraphFocus::Trace) => "< > trace  OK time",
            Some(GraphFocus::Window) => "< > time  OK done",
        },
    );
}

/// Plot column `index` of `columns` at `value` (none: a gap) against
/// `scale`, as a line in `color` over a `tint` fill, joined to the
/// `previous` column's point.
fn plot_column<D: Target>(
    target: &mut D,
    (index, value): (usize, Option<u32>),
    columns: usize,
    scale: u32,
    (color, tint, height): (Rgb565, Rgb565, u32),
    previous: &mut Option<Point>,
) {
    let Some(value) = value else {
        *previous = None;
        return;
    };
    let width = PLOT.size.width as usize;
    let left = PLOT.top_left.x + (width * index / columns) as i32;
    let right = PLOT.top_left.x + (width * (index + 1) / columns) as i32;
    let bottom = PLOT.top_left.y + PLOT.size.height as i32 - 1;
    let rise = (u64::from(value) * u64::from(height) / u64::from(scale)) as i32;
    let point = Point::new((left + right) / 2, bottom - rise);
    fill(
        target,
        Rectangle::new(
            Point::new(left, point.y),
            Size::new((right - left) as u32, rise as u32 + 1),
        ),
        tint,
    );
    line(target, previous.unwrap_or(point), point, color);
    *previous = Some(point);
}
