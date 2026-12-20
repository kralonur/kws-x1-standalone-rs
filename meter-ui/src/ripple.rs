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
    let large = firmware_core::buttons::large_text();
    // Four equal vertical divisions. Large mode reserves a line for FFT
    // frequencies above the trace, and two full rows for the controls.
    let (value_y, top, bottom, bus_y, status_y) = if large {
        (34, 51, 91, 104, 118)
    } else {
        (37, 40, 96, 109, 120)
    };
    const COLUMN_PITCH: i32 = 2;
    let setting = |content: &str, field| {
        if page.focus == Some(field) {
            let (left, right): (&[u8], &[u8]) =
                if large { (b"<", b">") } else { (b"< ", b" >") };
            Label::new().push(left).push(content.as_bytes()).push(right)
        } else {
            Label::new().push(content.as_bytes())
        }
    };
    let active = |field, color| if page.focus == Some(field) { YELLOW } else { color };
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
        Point::new(LEFT, value_y),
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
        if large { &BOLD } else { &PLAIN },
        rms.as_str(),
        Point::new(RIGHT, value_y - 1),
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
    let scale = setting(scale.as_str(), RippleFocus::Scale);
    let font = fit_text(large, bus.len + scale.len, 220);
    text(target, font, bus.as_str(), Point::new(LEFT, bus_y), HorizontalAlignment::Left, WHITE);
    text(target, font, scale.as_str(), Point::new(RIGHT, bus_y), HorizontalAlignment::Right,
        active(RippleFocus::Scale, MUTED));
    if let (Some(reading), Some(plot)) = (page.reading, plot) {
        let y = |count: u16| {
            let count = i32::from(count).clamp(plot.min, plot.max);
            bottom - (count - plot.min) * (bottom - top) / (plot.max - plot.min)
        };
        for division in 0..=VERTICAL_DIVISIONS as i32 {
            let row = top + division * (bottom - top) / VERTICAL_DIVISIONS as i32;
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
                Rectangle::new(Point::new(x, top), Size::new(1, (bottom - top + 1) as u32)),
                RULE,
            );
        }
        // The spectrum behind the trace: frequency left to right, heights
        // relative to the strongest bin, peak frequencies listed at the top.
        let spectrum = &reading.spectrum;
        let bar = |height: u8| i32::from(height) * (bottom - top) / i32::from(FULL_HEIGHT);
        for (column, &height) in spectrum.bars.iter().enumerate() {
            let x = LEFT + column as i32;
            let h = bar(height);
            if h > 0 {
                fill(
                    target,
                    Rectangle::new(Point::new(x, bottom - h), Size::new(1, h as u32 + 1)),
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
                if large { &BOLD } else { &SMALL },
                peaks.as_str(),
                Point::new(RIGHT - 2, if large { 48 } else { top + SMALL_INK + 1 }),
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
        let digit_font = if large { &ROW } else { &SMALL };
        let mut placed = [(0, 0, 0); spectrum::PEAKS];
        for (index, position) in spectrum.peaks.iter().enumerate() {
            let Some(position) = *position else { break };
            let digit = [b'1' + index as u8];
            let digit = core::str::from_utf8(&digit).unwrap_or("");
            let x = LEFT + spectrum::column(position) as i32;
            let (x, alignment) = if x + 2 + width(digit_font, digit) < RIGHT {
                (x + 2, HorizontalAlignment::Left)
            } else {
                (x - 1, HorizontalAlignment::Right)
            };
            let left = match alignment {
                HorizontalAlignment::Left => x,
                _ => x - width(digit_font, digit),
            };
            let right = left + width(digit_font, digit);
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
                digit_font,
                digit,
                Point::new(x, bottom - 2 - row * if large { 12 } else { SMALL_INK + 2 }),
                alignment,
                SPECTRUM_LABEL,
            );
        }
    } else {
        text(
            target,
            &BOLD,
            "NO CAPTURE",
            Point::new(WIDTH as i32 / 2, (top + bottom) / 2),
            HorizontalAlignment::Center,
            MUTED,
        );
    }
    let clipped = page.reading.is_some_and(|r| r.clipped());
    let limited = plot.is_some_and(|plot| plot.limited);
    let status = match page.reading {
        None => "NO CAPTURE",
        Some(_) if clipped => "CLIPPED",
        Some(_) if mv.is_none() => "NO REF",
        Some(_) if limited => "OFF SCALE",
        Some(r) if r.triggered => "T",
        Some(_) => "",
    };
    // ASCII `us` is microseconds; `~` marks a nominal, unmeasured timebase.
    let timebase = page.reading.map_or(page.timebase, |r| r.timebase);
    let timebase = match page.clock_hz.and_then(|hz| timebase.sampling(hz)) {
        Some(_) => Label::new()
            .push(b"~")
            .fixed(timebase.us_per_div(), 0)
            .push(b"us/div"),
        None => Label::new().push(b"--us/div"),
    };
    let capture = setting(if page.hold { "HOLD" } else { "RUN" }, RippleFocus::Capture);
    let timebase = setting(timebase.as_str(), RippleFocus::Time);
    let font = fit_text(large, capture.len + status.len() + timebase.len, 214);
    text(target, font, capture.as_str(), Point::new(LEFT, status_y), HorizontalAlignment::Left,
        active(RippleFocus::Capture, if page.hold { WHITE } else { MUTED }));
    text(target, font, status,
        Point::new(LEFT + width(font, capture.as_str()) + RIPPLE_STATUS_GAP, status_y),
        HorizontalAlignment::Left, if clipped || limited { ORANGE } else { MUTED });
    text(target, font, timebase.as_str(), Point::new(RIGHT, status_y), HorizontalAlignment::Right,
        active(RippleFocus::Time, MUTED));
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
