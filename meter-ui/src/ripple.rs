use super::*;
use firmware_core::buttons::RippleFocus;

/// Waveform/statistics can be held independently of the live bus reading.
pub struct Ripple<'a> {
    pub reading: Option<&'a firmware_core::ripple::Reading>,
    pub reference: Option<u16>,
    pub bus: Option<Reading>,
    pub hold: bool,
    /// The selected timebase; a capture is labelled with its own.
    pub timebase: firmware_core::ripple::Timebase,
    pub scale: firmware_core::ripple::Scale,
    /// Open: the setting Left/Right change; OK focuses the next.
    pub focus: Option<RippleFocus>,
    /// ADC1's clock in Hz; without one, no timebase is reachable.
    pub clock_hz: Option<u32>,
}

/// One space of ProFont 12 between run/hold and the capture status, in pixels.
const RIPPLE_STATUS_GAP: i32 = 6;

/// Estimated voltage scale and nominal clock-derived timebase, not calibration.
#[inline(never)]
pub fn draw_ripple<D: Target>(target: &mut D, header: &Header<'_>, page: &Ripple<'_>) {
    use firmware_core::lines::REFERENCE_MV;
    use firmware_core::ripple::{HORIZONTAL_DIVISIONS, Scale, VERTICAL_DIVISIONS};
    use firmware_core::spectrum::{self, FULL_HEIGHT};
    // Peak frequencies show tenths of a kHz below 100 kHz, whole kHz above.
    const KILO_HZ_DECIMALS_BELOW: u32 = 100_000;
    // Pixels: metrics above a four-division, 56-pixel plot, live bus/scale
    // below it, then run/hold, status, nominal timebase and the control hint.
    const VALUE_Y: i32 = 37;
    const BUS_Y: i32 = 109;
    const TOP: i32 = 40;
    const BOTTOM: i32 = 96;
    const STATUS_Y: i32 = 120;
    const COLUMN_PITCH: i32 = 2;
    // Arrows round the setting Left/Right change, as on the graph, in
    // yellow; `color` otherwise.
    let setting = |target: &mut D, content: &str, field, point, alignment, color| {
        let focused = page.focus == Some(field);
        let label = if focused {
            Label::new()
                .push(b"< ")
                .push(content.as_bytes())
                .push(b" >")
        } else {
            Label::new().push(content.as_bytes())
        };
        let color = if focused { YELLOW } else { color };
        text(target, &PLAIN, label.as_str(), point, alignment, color);
        width(&PLAIN, label.as_str())
    };
    draw_header(target, header);
    let normalized = page.reading.zip(page.reference);
    let mv = normalized.and_then(|(r, reference)| r.peak_to_peak_mv(reference, REFERENCE_MV));
    let rms = normalized.and_then(|(r, reference)| r.rms_tenths_mv(reference, REFERENCE_MV));
    let value = mv.map_or_else(
        || Label::new().push(b"--"),
        |mv| Label::new().fixed(u32::from(mv), 0),
    );
    value_with_unit(
        target,
        &BOLD,
        &value,
        "mV p-p",
        Point::new(LEFT, VALUE_Y),
        VOLTS,
    );
    let rms = match rms {
        Some(rms) => Label::new()
            .push(b"RMS ")
            .fixed(u32::from(rms), 1)
            .push(b"mV"),
        None => Label::new().push(b"RMS --mV"),
    };
    text(
        target,
        &PLAIN,
        rms.as_str(),
        Point::new(RIGHT, VALUE_Y - 1),
        HorizontalAlignment::Right,
        WHITE,
    );
    let bus = match page.bus {
        Some(bus) => Label::new()
            .fixed(bus.mv, 3)
            .push(b"V ")
            .push(if bus.ma < 0 { b"-" } else { b"" })
            .fixed(bus.ma.unsigned_abs(), 3)
            .push(b"A"),
        None => Label::new().push(b"--V --A"),
    };
    text(
        target,
        &PLAIN,
        bus.as_str(),
        Point::new(LEFT, BUS_Y),
        HorizontalAlignment::Left,
        WHITE,
    );
    let plot = page
        .reading
        .map(|r| r.plot_scale(page.scale, page.reference, REFERENCE_MV));
    let scale = match (plot.and_then(|plot| plot.mv_per_div), page.scale) {
        (Some(mv), scale) => Label::new()
            .push(if scale == Scale::Auto {
                b"AUTO "
            } else {
                b"LOCK "
            })
            .fixed(u32::from(mv), 0)
            .push(b"mV/div"),
        // Before a capture: the chosen scale, not yet a voltage.
        (None, Scale::Auto) if page.reading.is_none() => Label::new().push(b"AUTO"),
        (None, scale) if page.reading.is_none() => Label::new()
            .push(b"LOCK ")
            .fixed(u32::from(scale.millivolts().unwrap_or(0)), 0)
            .push(b"mV/div"),
        (None, _) => Label::new().push(b"RAW AUTO"),
    };
    setting(
        target,
        scale.as_str(),
        RippleFocus::Scale,
        Point::new(RIGHT, BUS_Y),
        HorizontalAlignment::Right,
        MUTED,
    );
    if let (Some(reading), Some(plot)) = (page.reading, plot) {
        let y = |count: u16| {
            let count = i32::from(count).clamp(plot.min, plot.max);
            BOTTOM - (count - plot.min) * (BOTTOM - TOP) / (plot.max - plot.min)
        };
        for division in 0..=VERTICAL_DIVISIONS as i32 {
            let row = TOP + division * (BOTTOM - TOP) / VERTICAL_DIVISIONS as i32;
            fill(
                target,
                Rectangle::new(Point::new(LEFT, row), Size::new((RIGHT - LEFT) as u32, 1)),
                RULE,
            );
        }
        for division in 0..=HORIZONTAL_DIVISIONS as i32 {
            let x = LEFT + division * (RIGHT - LEFT - 1) / HORIZONTAL_DIVISIONS as i32;
            fill(
                target,
                Rectangle::new(Point::new(x, TOP), Size::new(1, (BOTTOM - TOP + 1) as u32)),
                RULE,
            );
        }
        // The spectrum behind the trace: frequency left to right, heights
        // relative to the strongest bin, peak frequencies listed at the top.
        let spectrum = &reading.spectrum;
        let bar = |height: u8| i32::from(height) * (BOTTOM - TOP) / i32::from(FULL_HEIGHT);
        for (column, &height) in spectrum.bars.iter().enumerate() {
            let x = LEFT + column as i32;
            let h = bar(height);
            if h > 0 {
                fill(
                    target,
                    Rectangle::new(Point::new(x, BOTTOM - h), Size::new(1, h as u32 + 1)),
                    SPECTRUM,
                );
            }
        }
        let rate = page
            .clock_hz
            .and_then(|hz| Some(reading.timebase.sampling(hz)?.rate_hz(hz)));
        if let Some(rate) = rate {
            let mut peaks = Label::new();
            for (index, position) in spectrum.peaks.iter().enumerate() {
                let Some(position) = *position else { break };
                let hz = spectrum::frequency_hz(position, rate);
                if index > 0 {
                    peaks = peaks.push(b" ");
                }
                peaks = peaks.push(&[b'1' + index as u8, b':']);
                // Rounded to the shown digit: 100 Hz or 1 kHz.
                peaks = if hz < KILO_HZ_DECIMALS_BELOW {
                    peaks.fixed((hz + 50) / 100, 1)
                } else {
                    peaks.fixed((hz + 500) / 1000, 0)
                };
                peaks = peaks.push(b"k");
            }
            text(
                target,
                &SMALL,
                peaks.as_str(),
                Point::new(RIGHT - 2, TOP + SMALL_INK + 1),
                HorizontalAlignment::Right,
                SPECTRUM_LABEL,
            );
        }
        let mut previous = None;
        for (column, bin) in reading.trace.iter().enumerate() {
            let x = LEFT + column as i32 * COLUMN_PITCH;
            let low = y(bin.min);
            let high = y(bin.max);
            let top = low.min(high);
            let height = low.abs_diff(high) + 1;
            fill(
                target,
                Rectangle::new(Point::new(x, top), Size::new(1, height)),
                VOLTS,
            );
            let centre = Point::new(x, (low + high) / 2);
            if let Some(previous) = previous {
                line(target, previous, centre, VOLTS);
            }
            previous = Some(centre);
        }
        // Peak numbers at the foot of their bars, beside rather than over
        // the bar (a "1" would vanish into it), and over the trace so they
        // stay legible. Right of the bar, or left where the plot ends.
        // Close peaks would print on top of each other, so a number that
        // meets an earlier one moves up a row: (left, right, row) of each.
        let mut placed = [(0, 0, 0); spectrum::PEAKS];
        for (index, position) in spectrum.peaks.iter().enumerate() {
            let Some(position) = *position else { break };
            let digit = [b'1' + index as u8];
            let digit = core::str::from_utf8(&digit).unwrap_or("");
            let x = LEFT + spectrum::column(position) as i32;
            let (x, alignment) = if x + 2 + width(&SMALL, digit) < RIGHT {
                (x + 2, HorizontalAlignment::Left)
            } else {
                (x - 1, HorizontalAlignment::Right)
            };
            let left = match alignment {
                HorizontalAlignment::Left => x,
                _ => x - width(&SMALL, digit),
            };
            let right = left + width(&SMALL, digit);
            let mut row = 0;
            while placed[..index]
                .iter()
                .any(|&(l, r, used)| used == row && left < r && l < right)
            {
                row += 1;
            }
            placed[index] = (left, right, row);
            text(
                target,
                &SMALL,
                digit,
                Point::new(x, BOTTOM - 2 - row * (SMALL_INK + 2)),
                alignment,
                SPECTRUM_LABEL,
            );
        }
    } else {
        text(
            target,
            &BOLD,
            "NO CAPTURE",
            Point::new(WIDTH as i32 / 2, (TOP + BOTTOM) / 2),
            HorizontalAlignment::Center,
            MUTED,
        );
    }
    let clipped = page.reading.is_some_and(|r| r.clipped());
    let limited = plot.is_some_and(|plot| plot.limited);
    let capture_width = setting(
        target,
        if page.hold { "HOLD" } else { "RUN" },
        RippleFocus::Capture,
        Point::new(LEFT, STATUS_Y),
        HorizontalAlignment::Left,
        if page.hold { WHITE } else { MUTED },
    );
    let status = match page.reading {
        None => "NO CAPTURE",
        Some(_) if clipped => "CLIPPED",
        Some(_) if mv.is_none() => "NO REF",
        Some(_) if limited => "OFF SCALE",
        Some(r) if r.triggered => "T",
        Some(_) => "",
    };
    text(
        target,
        &PLAIN,
        status,
        Point::new(LEFT + capture_width + RIPPLE_STATUS_GAP, STATUS_Y),
        HorizontalAlignment::Left,
        if clipped || limited { ORANGE } else { MUTED },
    );
    // ASCII `us` is microseconds; `~` marks a nominal, unmeasured timebase.
    let timebase = page.reading.map_or(page.timebase, |r| r.timebase);
    let timebase = match page.clock_hz.and_then(|hz| timebase.sampling(hz)) {
        Some(_) => Label::new()
            .push(b"~")
            .fixed(timebase.us_per_div(), 0)
            .push(b"us/div"),
        None => Label::new().push(b"--us/div"),
    };
    setting(
        target,
        timebase.as_str(),
        RippleFocus::Time,
        Point::new(RIGHT, STATUS_Y),
        HorizontalAlignment::Right,
        MUTED,
    );
    hint(
        target,
        header,
        match page.focus {
            None => "< > tabs  OK open",
            Some(RippleFocus::Time) => "< > time  OK scale  hold OK reset",
            Some(RippleFocus::Scale) => "< > scale  OK run/hold  hold OK reset",
            Some(RippleFocus::Capture) => "< > run/hold  OK time  hold OK reset",
        },
    );
}
