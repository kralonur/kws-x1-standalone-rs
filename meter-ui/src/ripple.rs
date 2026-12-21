use super::*;
use firmware_core::buttons::RippleFocus;

/// Waveform/statistics can be held independently of the live bus reading.
pub struct Ripple<'a> {
    /// Companion FFT tab, sharing the waveform's capture and hold state.
    pub spectrum: bool,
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

/// Estimated voltage scale and nominal clock-derived timebase, not calibration.
#[inline(never)]
pub fn draw_ripple<D: Target>(target: &mut D, header: &Header<'_>, page: &Ripple<'_>) {
    use firmware_core::lines::REFERENCE_MV;
    use firmware_core::ripple::{HORIZONTAL_DIVISIONS, Scale, VERTICAL_DIVISIONS};
    use firmware_core::spectrum::{self, FULL_HEIGHT};
    // Peak frequencies show tenths of a kHz below 100 kHz, whole kHz above.
    const KILO_HZ_DECIMALS_BELOW: u32 = 100_000;
    let large = firmware_core::buttons::large_text();
    let full = page.focus.is_none()
        && matches!(
            header,
            Header::Tabs {
                level: Level::Tabs,
                ..
            }
        );
    // The top strip shows the scales; controls need a footer only when open.
    // 96/80 pixels between the outer grid lines, four equal divisions.
    let (top, bottom) = if page.spectrum {
        (55, 99)
    } else if full {
        (37, 133)
    } else {
        (40, 120)
    };
    const _: () = assert!(firmware_core::ripple::TRACE_COLUMNS == (RIGHT - LEFT) as usize);
    let setting = |content: &str, field| {
        if page.focus == Some(field) {
            let (left, right) = (b"<", b">");
            Label::new().push(left).push(content.as_bytes()).push(right)
        } else {
            Label::new().push(content.as_bytes())
        }
    };
    let active = |field, color| {
        if page.focus == Some(field) {
            YELLOW
        } else {
            color
        }
    };
    draw_header(target, header);
    let normalized = page.reading.zip(page.reference);
    let mv = normalized.and_then(|(r, reference)| r.peak_to_peak_mv(reference, REFERENCE_MV));
    let plot = page
        .reading
        .map(|r| r.plot_scale(page.scale, page.reference, REFERENCE_MV));
    let clipped = page.reading.is_some_and(|r| r.clipped());
    let limited = plot.is_some_and(|plot| plot.limited);
    // In the title strip warnings take priority over nominal kS/s.
    let timebase = page.reading.map_or(page.timebase, |r| r.timebase);
    let sampling = page
        .clock_hz
        .and_then(|hz| Some(timebase.sampling(hz)?.rate_hz(hz)));
    let span = sampling.map(|hz| hz / 2);
    let rate;
    let status = match page.reading {
        None => "NO CAPTURE",
        Some(_) if clipped => "CLIPPED",
        Some(_) if mv.is_none() => "NO REF",
        Some(_) if limited => "OFF SCALE",
        Some(_) if sampling.is_none() => "--kS",
        Some(r) => {
            let hz = sampling.unwrap_or(0);
            rate = Label::new()
                .fixed((hz + 500) / 1000, 0)
                .push(if r.triggered { b"kS T" } else { b"kS" });
            rate.as_str()
        }
    };
    if page.reading.is_some() {
        // Seven monitor tabs end by x=120, group dots start at x=206.
        text(
            target,
            if large { &BOLD } else { &PLAIN },
            status,
            Point::new(199, TITLE_BASELINE),
            HorizontalAlignment::Right,
            if clipped || limited || mv.is_none() {
                ORANGE
            } else {
                MUTED
            },
        );
    }
    let capture = setting(if page.hold { "HOLD" } else { "RUN" }, RippleFocus::Capture);
    if page.spectrum {
        let value_y = 35;
        let rms = normalized.and_then(|(r, reference)| r.rms_tenths_mv(reference, REFERENCE_MV));
        let value = match mv {
            Some(mv) => Label::new().fixed(u32::from(mv), 0),
            None => Label::new().push(b"--"),
        };
        text(
            target,
            &BOLD,
            value.push(b"mV p-p").as_str(),
            Point::new(LEFT, value_y),
            HorizontalAlignment::Left,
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
        let font = fit_text(large, bus.len + capture.len, 212);
        text(
            target,
            font,
            bus.as_str(),
            Point::new(LEFT, 115),
            HorizontalAlignment::Left,
            WHITE,
        );
        text(
            target,
            font,
            capture.as_str(),
            Point::new(RIGHT, 115),
            HorizontalAlignment::Right,
            if page.hold { YELLOW } else { MUTED },
        );
        let per_tick = match span {
            Some(span) => {
                let step = tick_step(span);
                let label = Label::new().push(b"< RIPPLE   ");
                label.fixed(step / 1000, 0).push(b"kHz/div")
            }
            None => Label::new().push(b"< RIPPLE   FREQ (kHz)"),
        };
        hint(target, header, per_tick.as_str());
    } else {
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
        // ASCII `us` is microseconds; `~` marks a nominal, unmeasured timebase.
        let timebase = match sampling {
            Some(_) => Label::new()
                .push(b"~")
                .fixed(timebase.us_per_div(), 0)
                .push(b"us/div"),
            None => Label::new().push(b"--us/div"),
        };
        let timebase = setting(timebase.as_str(), RippleFocus::Time);
        let font = fit_text(
            large,
            capture.len + scale.len + timebase.len,
            (RIGHT - LEFT - 8) as usize,
        );
        let left = LEFT + width(font, capture.as_str());
        let right = RIGHT - width(font, timebase.as_str());
        text(
            target,
            font,
            capture.as_str(),
            Point::new(LEFT, 34),
            HorizontalAlignment::Left,
            active(RippleFocus::Capture, if page.hold { WHITE } else { MUTED }),
        );
        text(
            target,
            font,
            scale.as_str(),
            Point::new((left + right) / 2, 34),
            HorizontalAlignment::Center,
            active(RippleFocus::Scale, CYAN),
        );
        text(
            target,
            font,
            timebase.as_str(),
            Point::new(RIGHT, 34),
            HorizontalAlignment::Right,
            active(RippleFocus::Time, WHITE),
        );
        if !full {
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
    }

    let (Some(reading), Some(plot)) = (page.reading, plot) else {
        text(
            target,
            &BOLD,
            "NO CAPTURE",
            Point::new(WIDTH as i32 / 2, (top + bottom) / 2),
            HorizontalAlignment::Center,
            MUTED,
        );
        return;
    };

    if page.spectrum {
        // The FFT has its own frequency axis. Bar heights are relative to the
        // strongest bin. A grid like Graph's goes under the bars: a frame,
        // rows at each quarter of the strongest bin, and columns at round
        // frequencies, each marked under the axis.
        let spectrum = &reading.spectrum;
        let bar = |height: u8| i32::from(height) * (bottom - top) / i32::from(FULL_HEIGHT);
        let column_line = |target: &mut D, x: i32| {
            let height = (bottom - top + 1) as u32;
            fill(
                target,
                Rectangle::new(Point::new(x, top), Size::new(1, height)),
                RULE,
            );
        };
        for x in [LEFT - 1, RIGHT] {
            column_line(target, x);
        }
        for row in 0..=SPECTRUM_ROWS {
            let y = bottom - row * (bottom - top) / SPECTRUM_ROWS;
            let width = (RIGHT - LEFT + 2) as u32;
            fill(
                target,
                Rectangle::new(Point::new(LEFT - 1, y), Size::new(width, 1)),
                RULE,
            );
        }
        let columns = spectrum::COLUMNS as u32;
        if let Some(span) = span {
            let step = tick_step(span);
            let mut tick = step;
            while tick < span {
                // At most 1.5 MHz x 224 columns, well inside u32.
                let x = LEFT + (tick * columns / span) as i32;
                tick += step;
                column_line(target, x);
                fill(
                    target,
                    Rectangle::new(Point::new(x, bottom + 1), Size::new(1, 3)),
                    MUTED,
                );
            }
        }
        // Each bar also covers the next pixel, so a lone peak shows 2 px wide.
        for (column, &height) in spectrum.bars.iter().enumerate() {
            let x = LEFT + column as i32;
            let h = bar(height);
            if h > 0 {
                let wide = if column + 1 < spectrum::COLUMNS { 2 } else { 1 };
                fill(
                    target,
                    Rectangle::new(Point::new(x, bottom - h), Size::new(wide, h as u32 + 1)),
                    SPECTRUM,
                );
            }
        }
        if let Some(rate) = sampling {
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
                if large { &BOLD } else { &PLAIN },
                peaks.as_str(),
                Point::new(RIGHT - 2, 51),
                HorizontalAlignment::Right,
                SPECTRUM_LABEL,
            );
        }
        // Place peak numbers next to their bars and stack nearby labels.
        let digit_font = if large { &ROW } else { &PLAIN };
        let mut placed = [(0, 0, 0); spectrum::PEAKS];
        for (index, position) in spectrum.peaks.iter().enumerate() {
            let Some(position) = *position else { break };
            let digit = ["1", "2", "3"][index];
            let x = LEFT + spectrum::column(position) as i32;
            let w = width(digit_font, digit);
            let left = if x + 2 + w < RIGHT { x + 2 } else { x - 1 - w };
            let right = left + w;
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
                Point::new(
                    left,
                    bottom - 2 - row * if large { 12 } else { PLAIN_INK + 2 },
                ),
                HorizontalAlignment::Left,
                SPECTRUM_LABEL,
            );
        }
    } else {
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
        let mut previous = None;
        for (column, bin) in reading.trace.iter().enumerate() {
            let x = LEFT + column as i32;
            let low = y(bin.min);
            let high = y(bin.max);
            let top = high;
            let height = (low - high + 1) as u32;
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
    }
}

/// Rows of the spectrum's grid: each a quarter of the strongest bin.
const SPECTRUM_ROWS: i32 = 4;

/// The two supported clocks yield spans of 79–938 kHz. Pick a round
/// 1/2/5 tick with at most seven full divisions, in Hz.
fn tick_step(span: u32) -> u32 {
    match span {
        0..=79_999 => 10_000,
        80_000..=159_999 => 20_000,
        160_000..=399_999 => 50_000,
        400_000..=799_999 => 100_000,
        _ => 200_000,
    }
}
