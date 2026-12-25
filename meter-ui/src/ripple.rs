use super::*;
use firmware_core::buttons::RippleFocus;

/// Waveform/statistics can be held independently of the live bus reading.
pub struct Ripple<'a> {
    #[cfg(not(feature = "charging-logs"))]
    pub digits: Option<&'a Digits>,
    #[cfg(not(feature = "charging-logs"))]
    pub fft: firmware_core::spectrum::Options,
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
    draw_configured(
        target,
        header,
        page,
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        Default::default(),
    )
}
pub fn draw_configured<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    page: &Ripple<'_>,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    trigger: firmware_core::ripple::Trigger,
) {
    use firmware_core::lines::REFERENCE_MV;
    use firmware_core::ripple::{HORIZONTAL_DIVISIONS, Scale, VERTICAL_DIVISIONS};
    use firmware_core::spectrum::{self, FULL_HEIGHT};
    // Peak frequencies show tenths of a kHz below 100 kHz, whole kHz above.
    const KILO_HZ_DECIMALS_BELOW: u32 = 100_000;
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
            Label::starting(left).push(content.as_bytes()).push(right)
        } else {
            Label::starting(content.as_bytes())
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
            rate =
                Label::number((hz + 500) / 1000, 0).push(if r.triggered { b"kS T" } else { b"kS" });
            rate.as_str()
        }
    };
    if page.reading.is_some() {
        // Seven monitor tabs end by x=120, group dots start at x=206.
        text(
            target,
            &BOLD,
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
    let capture = if page.hold { "HOLD" } else { "RUN" };
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let capture = if trigger.single && page.hold {
        "SHOT"
    } else if trigger.single {
        "ARM"
    } else {
        capture
    };
    let capture = setting(capture, RippleFocus::Capture);
    if page.spectrum {
        let value_y = 35;
        let rms = normalized.and_then(|(r, reference)| r.rms_tenths_mv(reference, REFERENCE_MV));
        #[cfg(not(feature = "charging-logs"))]
        let (mv, rms) = page.digits.map_or((mv, rms), |d| (d.pp, d.rms));
        let value = match mv {
            Some(mv) => Label::number(u32::from(mv), 0),
            None => Label::starting(b"--"),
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
            Some(rms) => Label::starting(b"RMS ")
                .fixed(u32::from(rms), 1)
                .push(b"mV"),
            None => Label::starting(b"RMS --mV"),
        };
        text(
            target,
            &BOLD,
            rms.as_str(),
            Point::new(RIGHT, value_y - 1),
            HorizontalAlignment::Right,
            WHITE,
        );
        let bus = page.bus;
        #[cfg(not(feature = "charging-logs"))]
        let bus = page.digits.map_or(bus, |d| d.bus);
        let bus = match bus {
            Some(bus) => Label::number(bus.mv, 3)
                .push(b"V ")
                .push(if bus.ma < 0 { b"-" } else { b"" })
                .fixed(bus.ma.unsigned_abs(), 3)
                .push(b"A"),
            None => Label::starting(b"--V --A"),
        };
        let font = fit_text(bus.len + capture.len, 212);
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
                let label = Label::new();
                label.fixed(step / 1000, 0).push(b"kHz/div")
            }
            None => Label::starting(b"FREQ (kHz)"),
        };
        #[cfg(feature = "charging-logs")]
        hint(
            target,
            header,
            Label::starting(b"< RIPPLE   ")
                .push(per_tick.as_str().as_bytes())
                .as_str(),
        );
        #[cfg(not(feature = "charging-logs"))]
        {
            let avg = match page.fft.average.frames() {
                4 => "4",
                8 => "8",
                16 => "16",
                _ => "OFF",
            };
            let pk = if page.fft.hold { "ON" } else { "OFF" };
            let avg = setting(avg, RippleFocus::Average);
            let pk = setting(pk, RippleFocus::Peak);
            let info = Label::starting(b"AVG ")
                .push(avg.as_str().as_bytes())
                .push(b" PK ")
                .push(pk.as_str().as_bytes());
            let footer = if page.focus.is_some() {
                info.push(b" hold OK clr")
            } else if page.hold {
                Label::starting(b"< RIPPLE   ").push(per_tick.as_str().as_bytes())
            } else if page.fft.hold || page.fft.average.frames() > 1 {
                info.push(b" ").push(per_tick.as_str().as_bytes())
            } else {
                Label::starting(b"OK AVG/PK   ").push(per_tick.as_str().as_bytes())
            };
            hint(target, header, footer.as_str());
        }
    } else {
        let scale = match (plot.and_then(|plot| plot.mv_per_div), page.scale) {
            (Some(mv), scale) => Label::starting(if scale == Scale::Auto {
                b"AUTO "
            } else {
                b"LOCK "
            })
            .fixed(u32::from(mv), 0)
            .push(b"mV/div"),
            // Before a capture: the chosen scale, not yet a voltage.
            (None, Scale::Auto) if page.reading.is_none() => Label::starting(b"AUTO"),
            (None, scale) if page.reading.is_none() => Label::starting(b"LOCK ")
                .fixed(u32::from(scale.millivolts().unwrap_or(0)), 0)
                .push(b"mV/div"),
            (None, _) => Label::starting(b"RAW AUTO"),
        };
        let scale = setting(scale.as_str(), RippleFocus::Scale);
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        let scale = if matches!(
            page.focus,
            Some(RippleFocus::Edge | RippleFocus::Level | RippleFocus::Single)
        ) {
            use firmware_core::ripple::Edge;
            let name = match trigger.edge {
                Edge::Auto => "AUTO",
                Edge::Rise => "RISE",
                Edge::Fall => "FALL",
            };
            let mut s = setting(name, RippleFocus::Edge);
            if trigger.edge != Edge::Auto {
                let level = Label::starting(if trigger.mv < 0 { b"-" } else { b"+" })
                    .fixed(u32::from(trigger.mv.unsigned_abs()), 0)
                    .push(b"mV");
                s = s.push(b" ").push(
                    setting(level.as_str(), RippleFocus::Level)
                        .as_str()
                        .as_bytes(),
                );
            }
            s
        } else {
            scale
        };
        // ASCII `us` is microseconds; `~` marks a nominal, unmeasured timebase.
        let timebase = match sampling {
            Some(_) => Label::starting(b"~")
                .fixed(timebase.us_per_div(), 0)
                .push(b"us/div"),
            None => Label::starting(b"--us/div"),
        };
        let timebase = setting(timebase.as_str(), RippleFocus::Time);
        let font = fit_text(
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
                    #[cfg(not(feature = "charging-logs"))]
                    Some(RippleFocus::Average | RippleFocus::Peak) => "",
                    Some(RippleFocus::Time) => "< > time  OK scale  hold OK reset",
                    Some(RippleFocus::Scale) => "< > scale  OK run/hold  hold OK reset",
                    #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
                    Some(RippleFocus::Capture) => "< > run/hold  OK time  hold OK reset",
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    Some(RippleFocus::Capture) => "< > run hold  OK edge",
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    Some(RippleFocus::Edge) => "< > edge   OK level",
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    Some(RippleFocus::Level) => "< > mV vs mean  OK single",
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    Some(RippleFocus::Single) => "< live   > arm   OK time",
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
        let positions = &spectrum.peaks;
        #[cfg(not(feature = "charging-logs"))]
        let positions = page.digits.map_or(positions, |d| &d.peaks);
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
        #[cfg(not(feature = "charging-logs"))]
        if page.fft.hold {
            for (i, &height) in spectrum.envelope.iter().enumerate() {
                if bar(height) > 0 {
                    fill(
                        target,
                        Rectangle::new(
                            Point::new(LEFT + i as i32, bottom - bar(height)),
                            Size::new(1, 2),
                        ),
                        YELLOW,
                    );
                }
            }
        }
        if let Some(rate) = sampling {
            let mut peaks = Label::new();
            for (index, position) in positions.iter().enumerate() {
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
                &BOLD,
                peaks.as_str(),
                Point::new(RIGHT - 2, 51),
                HorizontalAlignment::Right,
                SPECTRUM_LABEL,
            );
        }
        // Place peak numbers next to their bars and stack nearby labels.
        let digit_font = &ROW;
        let mut placed = [(0, 0, 0); spectrum::PEAKS];
        for (index, position) in positions.iter().enumerate() {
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
                Point::new(left, bottom - 2 - row * 12),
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

/// Latch only the numbers. Never overwrite the capture used for HOLD or clipping.
#[cfg(not(feature = "charging-logs"))]
#[derive(Default)]
pub struct Digits {
    next_ms: u64,
    key: Option<(firmware_core::ripple::Timebase, bool, bool)>,
    pp: Option<u16>,
    rms: Option<u16>,
    peaks: [Option<u16>; 3],
    bus: Option<Reading>,
}
#[cfg(not(feature = "charging-logs"))]
impl Digits {
    pub fn reset(&mut self) {
        self.key = None;
        self.next_ms = 0;
    }
    pub fn update(
        &mut self,
        ms: u64,
        capture: Option<&firmware_core::ripple::Reading>,
        reference: Option<u16>,
        bus: Option<Reading>,
        hold: bool,
    ) {
        use firmware_core::lines::REFERENCE_MV;
        let key = capture.map(|r| {
            (
                r.timebase,
                hold,
                reference.is_some_and(|v| v > 0 && v < firmware_core::ripple::FULL_SCALE),
            )
        });
        if self.key == key && ms < self.next_ms && self.bus.is_some() == bus.is_some() {
            return;
        }
        self.key = key;
        self.next_ms = ms + 250;
        self.bus = bus;
        let normalized = capture.zip(reference);
        self.pp = normalized.and_then(|(r, v)| r.peak_to_peak_mv(v, REFERENCE_MV));
        self.rms = normalized.and_then(|(r, v)| r.rms_tenths_mv(v, REFERENCE_MV));
        self.peaks = capture.map_or([None; 3], |r| r.spectrum.peaks);
    }
}
