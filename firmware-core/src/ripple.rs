//! Ripple statistics, reference-normalized estimates and a mean-triggered trace.

use crate::spectrum::Spectrum;

/// Samples per capture, matching the established ADC DMA acquisition.
pub const SAMPLE_COUNT: usize = 1024;
/// Trace columns: one pixel each inside the display's 224-pixel plot.
pub const TRACE_COLUMNS: usize = 224;
/// Fewest samples a trace shows: the 3 us/div zoom at the top rate. Below
/// one sample per column the trace interpolates between samples.
const MIN_WINDOW: usize = 32;
/// Most samples a trace shows, leaving 384 for trigger alignment. At 512,
/// 500 us/div on the faster 37.5 MHz clock would need longer than the
/// ADC's 255-cycle maximum sampling time.
pub const MAX_WINDOW: usize = SAMPLE_COUNT * 5 / 8;
/// Eight horizontal divisions across the displayed trace's sample bins.
pub const HORIZONTAL_DIVISIONS: u32 = 8;
/// Maximum count from a right-aligned 12-bit ADC result.
pub const FULL_SCALE: u16 = (1 << 12) - 1;
/// Built-in amplifier gain configured by the capture driver.
const PGA_GAIN: u32 = 2;
/// Sixteenth-count RMS precision retains sub-count noise without float state.
const RMS_FRACTION: u64 = 16;
/// Four vertical divisions, with the capture mean on the centre grid line.
pub const VERTICAL_DIVISIONS: u32 = 4;
/// Trigger hysteresis as a fraction of the capture's peak-to-peak: after
/// reaching the mean, the signal must rise an eighth of its range above it.
/// A chosen value, so noise around the mean cannot retrigger the trace.
const TRIGGER_BAND_DIVISOR: u16 = 8;
/// Largest step: ±1 V around the mean covers most of the input range (at
/// most 1.8 V, 3.6 V supply / 2x gain); only a larger one-sided excursion
/// is cut off.
const MAX_MV_PER_DIV: u16 = 500;

/// Volts-per-division choices, in millivolts; transient, never persisted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Auto,
    Mv2,
    Mv5,
    Mv10,
    Mv20,
    Mv50,
    Mv100,
    Mv200,
    Mv500,
}

impl Scale {
    pub const ALL: [Self; 9] = [
        Self::Auto,
        Self::Mv2,
        Self::Mv5,
        Self::Mv10,
        Self::Mv20,
        Self::Mv50,
        Self::Mv100,
        Self::Mv200,
        Self::Mv500,
    ];

    pub const fn millivolts(self) -> Option<u16> {
        match self {
            Self::Auto => None,
            Self::Mv2 => Some(2),
            Self::Mv5 => Some(5),
            Self::Mv10 => Some(10),
            Self::Mv20 => Some(20),
            Self::Mv50 => Some(50),
            Self::Mv100 => Some(100),
            Self::Mv200 => Some(200),
            Self::Mv500 => Some(MAX_MV_PER_DIV),
        }
    }
}

/// Shortest sampling time in ADC cycles, the capture's settling minimum
/// (datasheet table 3-38's formula; see the capture driver).
pub const MIN_SAMPLE_CYCLES: u8 = 20;
/// Shortest sampling time on the fast 8-bit steps: the datasheet minimum
/// (table 3-38), below the settling formula's 20 cycles. Trades settling
/// accuracy for sample rate, as the stock firmware's fast steps do.
pub const FAST_SAMPLE_CYCLES: u8 = 11;
/// Longest sampling time: SSTRn is an 8-bit cycle count (RM 16.4.11).
const MAX_SAMPLE_CYCLES: u8 = u8::MAX;
/// Successive comparison takes 13 ADCLK cycles at 12 bits (RM 16.3.8).
const COMPARISON_CYCLES: u32 = 13;
/// Table 3-38: successive approximation takes n + 1 cycles.
const COMPARISON_CYCLES_8_BIT: u32 = 9;
/// One million µs per second.
#[cfg(test)]
const US_PER_SECOND: u64 = 1_000_000;
/// Target start-to-start interval for live waveform and spectrum captures.
/// Independent of the ADC conversion clock and selected timebase.
pub const LIVE_PERIOD_MS: u64 = 33;
/// About three seconds of live p-p readings at the nominal cadence.
const PEAK_HISTORY: usize = (3000 / LIVE_PERIOD_MS) as usize;
/// Smoothed p-p weights in percent: mean and maximum of the history. The
/// reference firmware's faster-timebase blend (recovered behavior); it uses
/// 75/25 in slower modes.
const PEAK_MEAN_PERCENT: u32 = 65;
const PEAK_MAX_PERCENT: u32 = 35;

/// Horizontal timebase with the stock and 1-2-5 steps; transient, never persisted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timebase {
    Us3,
    Us5,
    Us6,
    Us10,
    Us15,
    Us20,
    Us30,
    #[default]
    Us50,
    Us60,
    Us100,
    Us120,
    Us200,
    Us240,
    Us500,
}

/// How a timebase is acquired: ADC sampling cycles and samples plotted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampling {
    pub sample_cycles: u8,
    pub window: usize,
    /// 8-bit conversion, for speed; [`widen_eight_bit`] rescales it.
    pub eight_bit: bool,
}

impl Sampling {
    /// Samples per second at `adc_clock_hz`, for the spectrum's axis.
    pub fn rate_hz(self, adc_clock_hz: u32) -> u32 {
        adc_clock_hz / (u32::from(self.sample_cycles) + comparison_cycles(self.eight_bit))
    }
}

const fn comparison_cycles(eight_bit: bool) -> u32 {
    if eight_bit {
        COMPARISON_CYCLES_8_BIT
    } else {
        COMPARISON_CYCLES
    }
}

/// Spread 8-bit results over the 12-bit range the statistics use, so 255
/// still reads as the top rail.
pub fn widen_eight_bit(samples: &mut [u16]) {
    for sample in samples {
        *sample = *sample << 4 | *sample >> 4;
    }
}

impl Timebase {
    pub const ALL: [Self; 14] = [
        Self::Us3,
        Self::Us5,
        Self::Us6,
        Self::Us10,
        Self::Us15,
        Self::Us20,
        Self::Us30,
        Self::Us50,
        Self::Us60,
        Self::Us100,
        Self::Us120,
        Self::Us200,
        Self::Us240,
        Self::Us500,
    ];

    pub const fn us_per_div(self) -> u32 {
        match self {
            Self::Us3 => 3,
            Self::Us5 => 5,
            Self::Us6 => 6,
            Self::Us10 => 10,
            Self::Us15 => 15,
            Self::Us20 => 20,
            Self::Us30 => 30,
            Self::Us50 => 50,
            Self::Us60 => 60,
            Self::Us100 => 100,
            Self::Us120 => 120,
            Self::Us200 => 200,
            Self::Us240 => 240,
            Self::Us500 => 500,
        }
    }

    /// The 3 to 20 us/div steps convert at 8 bits with the shortest
    /// sampling, for about 1.5-1.9 MS/s; slower steps keep 12 bits.
    pub const fn eight_bit(self) -> bool {
        self.us_per_div() <= 20
    }

    /// The nearest sampling to this timebase at `adc_clock_hz`: as many
    /// samples as possible (up to [`MAX_WINDOW`]), or, for a shorter screen,
    /// fewer samples at the fastest rate settling allows, down to
    /// [`MIN_WINDOW`]. `None` when the clock cannot reach it. Nominal:
    /// rounding leaves it within 1% (tested for both clock profiles).
    #[inline(never)]
    pub fn sampling(self, adc_clock_hz: u32) -> Option<Sampling> {
        // Both clock profiles are exact in kHz. At 60 MHz even a 4 ms
        // screen fits comfortably in u32 before the division.
        if adc_clock_hz > 60_000_000 {
            return None;
        }
        let screen_cycles = (adc_clock_hz / 1000) * self.us_per_div() * HORIZONTAL_DIVISIONS / 1000;
        let eight_bit = self.eight_bit();
        let comparison = comparison_cycles(eight_bit);
        let shortest = if eight_bit {
            FAST_SAMPLE_CYCLES
        } else {
            MIN_SAMPLE_CYCLES
        };
        // At both supported clocks every fast step spans an integral
        // number of samples. Longer steps round to the nearest window.
        let cycles = screen_cycles.div_ceil(MAX_WINDOW as u32).clamp(
            u32::from(shortest) + comparison,
            u32::from(MAX_SAMPLE_CYCLES) + comparison,
        );
        let window = ((screen_cycles + cycles / 2) / cycles) as usize;
        if !(MIN_WINDOW..=MAX_WINDOW).contains(&window) {
            return None;
        }
        Some(Sampling {
            sample_cycles: u8::try_from(cycles - comparison).ok()?,
            window,
            eight_bit,
        })
    }
}

/// Mean-centred plot bounds in ADC counts; may extend beyond the ADC rails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlotScale {
    pub min: i32,
    pub max: i32,
    /// Missing reference means a raw-count autoscale, never a voltage scale.
    pub mv_per_div: Option<u16>,
    /// The scale cuts off peaks.
    pub limited: bool,
}

/// Preserve the peaks within each displayed bin rather than decimating them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub min: u16,
    pub max: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub min: u16,
    pub max: u16,
    pub mean: u16,
    /// RMS after exact DC removal, in sixteenths of an ADC count.
    rms_counts_x16: u32,
    /// Peak-to-peak counts blended over recent captures; see [`PeakHistory`].
    smoothed: u16,
    pub triggered: bool,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    pub shot: Option<(u8, Option<u16>)>,
    /// The capture's timebase, so a held trace keeps its own label.
    pub timebase: Timebase,
    pub trace: [Envelope; TRACE_COLUMNS],
    /// The whole capture's spectrum, set by the caller ([`Spectrum::new`]).
    pub spectrum: Spectrum,
}

impl Reading {
    /// Peak-to-peak counts over the entire capture, not only the trace window.
    pub fn peak_to_peak(&self) -> u16 {
        self.max - self.min
    }

    /// Smoothed peak-to-peak as estimated mV from the shared ADC reference,
    /// rounding only the final input-equivalent ratio rather than truncating
    /// an intermediate voltage.
    /// `reference_mv` is the application's internal-reference calibration.
    /// No estimate is available with a zero/saturated reference or overflow.
    pub fn peak_to_peak_mv(&self, reference_count: u16, reference_mv: u16) -> Option<u16> {
        if reference_count == 0 || reference_count >= FULL_SCALE || reference_mv == 0 {
            return None;
        }
        let numerator = u64::from(self.smoothed) * u64::from(reference_mv);
        let denominator = u64::from(reference_count) * u64::from(PGA_GAIN);
        u16::try_from((numerator + denominator / 2) / denominator).ok()
    }

    /// DC-removed ripple RMS in tenths of a millivolt, preserving fractional
    /// counts before rounding the reference-normalized ratio.
    pub fn rms_tenths_mv(&self, reference_count: u16, reference_mv: u16) -> Option<u16> {
        if reference_count == 0 || reference_count >= FULL_SCALE || reference_mv == 0 {
            return None;
        }
        // Ten tenths per mV; u64 also covers the largest u16 reference value.
        let numerator = u64::from(self.rms_counts_x16) * u64::from(reference_mv) * 10;
        let denominator = RMS_FRACTION * u64::from(reference_count) * u64::from(PGA_GAIN);
        u16::try_from((numerator + denominator / 2) / denominator).ok()
    }

    /// Auto picks the smallest step that fits the larger excursion from the mean.
    pub fn plot_scale(&self, scale: Scale, reference: Option<u16>, reference_mv: u16) -> PlotScale {
        let excursion = u32::from((self.max - self.mean).max(self.mean - self.min)).max(1);
        let mv_per_div = reference
            .filter(|count| *count > 0 && *count < FULL_SCALE)
            .filter(|_| reference_mv > 0)
            .map(|reference| {
                let needed = (excursion * u32::from(reference_mv))
                    .div_ceil(PGA_GAIN * u32::from(reference) * (VERTICAL_DIVISIONS / 2));
                scale.millivolts().unwrap_or_else(|| {
                    Scale::ALL
                        .into_iter()
                        .filter_map(Scale::millivolts)
                        .find(|mv| u32::from(*mv) >= needed)
                        .unwrap_or(MAX_MV_PER_DIV)
                })
            });
        let half_span = match (mv_per_div, reference) {
            (Some(mv), Some(reference)) => {
                (u32::from(mv) * (VERTICAL_DIVISIONS / 2) * PGA_GAIN * u32::from(reference))
                    .div_ceil(u32::from(reference_mv))
                    .max(1)
            }
            _ => excursion,
        } as i32;
        let min = i32::from(self.mean) - half_span;
        let max = i32::from(self.mean) + half_span;
        PlotScale {
            min,
            max,
            mv_per_div,
            limited: i32::from(self.min) < min || i32::from(self.max) > max,
        }
    }

    /// A rail hit means peak-to-peak may underestimate the actual input.
    pub fn clipped(&self) -> bool {
        self.min == 0 || self.max >= FULL_SCALE
    }
}

/// Rolling peak-to-peak history behind the smoothed readout, so one noisy
/// capture does not make the number jump. The caller clears it when the
/// sample rate changes or capture pauses.
#[derive(Clone, Copy, Debug)]
pub struct PeakHistory {
    values: [u16; PEAK_HISTORY],
    len: usize,
    next: usize,
}

impl Default for PeakHistory {
    fn default() -> Self {
        Self {
            values: [0; PEAK_HISTORY],
            len: 0,
            next: 0,
        }
    }
}

impl PeakHistory {
    /// Add the capture's peak-to-peak and set its smoothed value: the
    /// weighted mean and maximum of the history, rounded.
    pub fn add(&mut self, reading: &mut Reading) {
        self.values[self.next] = reading.peak_to_peak();
        self.next = (self.next + 1) % PEAK_HISTORY;
        self.len = (self.len + 1).min(PEAK_HISTORY);
        let values = &self.values[..self.len];
        let sum: u32 = values.iter().map(|&value| u32::from(value)).sum();
        let max = values.iter().copied().max().map_or(0, u32::from);
        let len = self.len as u32;
        let weighted = PEAK_MEAN_PERCENT * sum + PEAK_MAX_PERCENT * max * len;
        let total = (PEAK_MEAN_PERCENT + PEAK_MAX_PERCENT) * len;
        reading.smoothed = ((weighted + total / 2) / total) as u16;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    Auto,
    Rise,
    Fall,
}
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    pub edge: Edge,
    pub mv: i16,
    pub single: bool,
    pub generation: u8,
}
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
impl Trigger {
    pub fn disarm(&mut self) {
        self.single = false;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn change(&mut self, focus: crate::buttons::RippleFocus, right: bool) {
        use crate::buttons::RippleFocus as F;
        use Edge::*;
        self.disarm();
        match focus {
            F::Edge => self.edge = crate::lab::cycle(&[Auto, Rise, Fall], self.edge, right),
            F::Level => {
                if self.edge == Auto {
                    self.edge = Rise;
                }
                self.mv = (self.mv + if right { 5 } else { -5 }).clamp(-500, 500);
            }
            F::Single => self.single = right,
            _ => {}
        }
    }
    // Trigger relative to the burst mean. Capture a quarter-window of
    // context before the edge where possible. Never join separate bursts.
    fn crossing(
        &self,
        samples: &[u16],
        mean: u16,
        reference: Option<u16>,
        window: usize,
    ) -> Option<usize> {
        let reference = reference.filter(|r| *r > 0 && *r < FULL_SCALE)?;
        let offset = i32::from(self.mv) * i32::from(reference) * PGA_GAIN as i32
            / i32::from(crate::lines::REFERENCE_MV);
        let sign = if self.edge == Edge::Fall { -1 } else { 1 };
        let threshold = i32::from(mean) + offset;
        let mut armed = false;
        for (i, &sample) in samples.iter().enumerate() {
            let delta = (i32::from(sample) - threshold) * sign;
            if armed && delta >= 0 {
                return Some(i.saturating_sub(window / 4).min(samples.len() - window));
            }
            armed |= delta <= -2;
        }
        None
    }
}

/// Statistics over the whole capture, trace over the first `window`
/// samples from the trigger ([`Sampling::window`]).
pub fn analyze(samples: &[u16; SAMPLE_COUNT], timebase: Timebase, window: usize) -> Reading {
    analyze_triggered(
        samples,
        timebase,
        window,
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        Trigger::default(),
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        None,
    )
}
pub fn analyze_triggered(
    samples: &[u16; SAMPLE_COUNT],
    timebase: Timebase,
    window: usize,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))] config: Trigger,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))] reference: Option<u16>,
) -> Reading {
    let window = window.clamp(MIN_WINDOW, MAX_WINDOW);
    let mut min = u16::MAX;
    let mut max = 0;
    let mut sum = 0u32;
    let mut square_sum = 0u64;
    for &sample in samples {
        min = min.min(sample);
        max = max.max(sample);
        sum += u32::from(sample);
        square_sum += u64::from(sample).pow(2);
    }
    // N*sum(x²) - sum(x)² removes the exact mean before taking the root.
    // Cauchy-Schwarz guarantees nonnegative variance. Even u16 samples at
    // this fixed capture length fit u64, including the fractional scale.
    let variance = SAMPLE_COUNT as u64 * square_sum - u64::from(sum).pow(2);
    let rms_counts_x16 = ((variance * RMS_FRACTION.pow(2)).isqrt() / SAMPLE_COUNT as u64) as u32;
    let mean = (sum / SAMPLE_COUNT as u32) as u16;
    // Rising crossing only, and only where a whole trace window remains.
    // Never wrap the capture: its end and start are not adjacent in time.
    // Arm at or below the mean, fire above it plus the hysteresis band.
    let level = mean + (max - min) / TRIGGER_BAND_DIVISOR;
    let mut armed = false;
    let trigger = samples[..=SAMPLE_COUNT - window]
        .iter()
        .position(|&sample| {
            let fired = armed && sample > level;
            armed |= sample <= mean;
            fired
        });
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let trigger = if config.edge == Edge::Auto {
        trigger
    } else {
        config.crossing(samples, mean, reference, window)
    };
    let start = trigger.unwrap_or(0);
    let trace = core::array::from_fn(|column| {
        if window < TRACE_COLUMNS {
            // Fewer samples than columns: each column is the straight line
            // between its two neighbouring samples, in fractions of a sample.
            let position = column * window;
            let index = start + position / TRACE_COLUMNS;
            let a = i32::from(samples[index]);
            let b = i32::from(samples[(index + 1).min(SAMPLE_COUNT - 1)]);
            let value =
                (a + (b - a) * (position % TRACE_COLUMNS) as i32 / TRACE_COLUMNS as i32) as u16;
            return Envelope {
                min: value,
                max: value,
            };
        }
        let first = start + column * window / TRACE_COLUMNS;
        let end = start + (column + 1) * window / TRACE_COLUMNS;
        let mut bin = Envelope {
            min: u16::MAX,
            max: 0,
        };
        for &sample in &samples[first..end] {
            bin.min = bin.min.min(sample);
            bin.max = bin.max.max(sample);
        }
        bin
    });
    Reading {
        min,
        max,
        mean,
        rms_counts_x16,
        smoothed: max - min,
        triggered: trigger.is_some(),
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        shot: (config.single && trigger.is_some()).then_some((config.generation, reference)),
        timebase,
        trace,
        spectrum: Spectrum::EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A half-capture trace window, which these cases were written for.
    const WINDOW: usize = SAMPLE_COUNT / 2;

    #[test]
    fn timebases_stay_near_their_label_within_adc_limits() {
        // Both clock profiles must land every step within 1% using only
        // settable sampling times and windows the trace can show.
        for clock in [30_000_000, 37_500_000] {
            for timebase in Timebase::ALL {
                let Some(sampling) = timebase.sampling(clock) else {
                    panic!("{timebase:?} unreachable at {clock} Hz");
                };
                assert_eq!(sampling.eight_bit, timebase.eight_bit());
                assert!(sampling.sample_cycles >= FAST_SAMPLE_CYCLES);
                assert!(sampling.eight_bit || sampling.sample_cycles >= MIN_SAMPLE_CYCLES);
                assert!((MIN_WINDOW..=MAX_WINDOW).contains(&sampling.window));
                let cycles = u64::from(sampling.sample_cycles)
                    + u64::from(comparison_cycles(sampling.eight_bit));
                let screen_us =
                    (sampling.window as u64 * cycles * US_PER_SECOND) as f64 / f64::from(clock);
                let label = f64::from(timebase.us_per_div() * HORIZONTAL_DIVISIONS);
                assert!(
                    (screen_us / label - 1.0).abs() < 0.01,
                    "{timebase:?} {clock}"
                );
            }
        }
        assert_eq!(Timebase::Us20.sampling(0), None);
    }

    #[test]
    fn live_peak_window_retains_three_seconds_and_expires_on_time() {
        assert_eq!(LIVE_PERIOD_MS, 33);
        let mut history = PeakHistory::default();
        let mut samples = [0; SAMPLE_COUNT];
        samples[0] = FULL_SCALE;
        let mut spike = analyze(&samples, Timebase::Us3, 45);
        history.add(&mut spike);
        let mut flat = analyze(&[0; SAMPLE_COUNT], Timebase::Us3, 45);
        for _ in 1..90 {
            history.add(&mut flat);
        }
        assert!(flat.smoothed > 0);
        history.add(&mut flat);
        assert_eq!(flat.smoothed, 0);
        history.add(&mut spike);
        history.clear();
        history.add(&mut flat);
        assert_eq!(flat.smoothed, 0);
    }

    #[test]
    fn smoothed_peak_to_peak_blends_history_mean_and_maximum() {
        // One spiky capture lifts the readout without replacing it, and the
        // spike ages out after a full history instead of sticking.
        let mut history = PeakHistory::default();
        let capture = |peak: u16| {
            let mut samples = [1000; SAMPLE_COUNT];
            samples[0] += peak;
            analyze(&samples, Timebase::Us50, WINDOW)
        };
        let mut reading = capture(100);
        history.add(&mut reading);
        assert_eq!(reading.smoothed, 100);
        let mut reading = capture(200);
        history.add(&mut reading);
        // 0.65 * 150 + 0.35 * 200 = 167.5, rounded half-up.
        assert_eq!(reading.smoothed, 168);
        for _ in 0..PEAK_HISTORY {
            reading = capture(100);
            history.add(&mut reading);
        }
        assert_eq!(reading.smoothed, 100);
        history.clear();
        let mut reading = capture(40);
        history.add(&mut reading);
        assert_eq!(reading.smoothed, 40);
    }

    #[test]
    fn voltage_estimate_rounds_reference_ratio_and_rejects_bad_reference() {
        // Protect small-signal precision and final half-up rounding: early
        // truncation used to discard nonzero ranges of up to four counts.
        const REFERENCE_MV: u16 = 1083;
        let mut samples = [0; SAMPLE_COUNT];
        for (counts, reference, expected) in [
            (0, 1344, 0),
            (1, 1344, 0),
            (1, 1083, 1),
            (4, 1344, 2),
            (5, 1344, 2),
            (159, 1200, 72),
            (159, 1344, 64),
            (159, 1500, 57),
            (1024, 1344, 413),
            (FULL_SCALE, 1344, 1650),
        ] {
            samples[0] = counts;
            let reading = analyze(&samples, Timebase::Us50, WINDOW);
            assert_eq!(
                reading.peak_to_peak_mv(reference, REFERENCE_MV),
                Some(expected)
            );
            assert_eq!(reading.peak_to_peak_mv(0, REFERENCE_MV), None);
            assert_eq!(reading.peak_to_peak_mv(FULL_SCALE, REFERENCE_MV), None);
            assert_eq!(reading.peak_to_peak_mv(reference, 0), None);
        }
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert_eq!(reading.peak_to_peak_mv(1, REFERENCE_MV), None);
    }

    #[test]
    fn rms_removes_dc_and_preserves_fractional_mean() {
        for baseline in [1000, 2000] {
            let mut samples = [baseline; SAMPLE_COUNT];
            samples[SAMPLE_COUNT / 2..].fill(baseline + 20);
            let reading = analyze(&samples, Timebase::Us50, WINDOW);
            assert_eq!(reading.rms_tenths_mv(1344, 1083), Some(40));
            assert_eq!(reading.rms_tenths_mv(1500, 1083), Some(36));
            assert_eq!(reading.rms_tenths_mv(0, 1083), None);
            assert_eq!(reading.rms_tenths_mv(FULL_SCALE, 1083), None);
            assert_eq!(reading.rms_tenths_mv(1344, 0), None);
        }
        let mut samples = [2047; SAMPLE_COUNT];
        samples[SAMPLE_COUNT / 2..].fill(2048);
        assert_eq!(
            analyze(&samples, Timebase::Us50, WINDOW).rms_tenths_mv(1344, 1083),
            Some(2)
        );
        samples[..SAMPLE_COUNT / 2].fill(0);
        samples[SAMPLE_COUNT / 2..].fill(FULL_SCALE);
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert_eq!(reading.rms_tenths_mv(1344, 1083), Some(8249));
        assert_eq!(reading.rms_tenths_mv(1, 1083), None);
    }

    #[test]
    fn plot_scales_preserve_spikes_and_flag_range_limits() {
        let mut samples = [1000; SAMPLE_COUNT];
        samples[SAMPLE_COUNT - 1] = 1100;
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        let auto = reading.plot_scale(Scale::Auto, Some(1344), 1083);
        assert_eq!(auto.mv_per_div, Some(50));
        assert!(auto.min <= i32::from(reading.min));
        assert!(auto.max >= i32::from(reading.max));
        assert!(!auto.limited);
        let locked = reading.plot_scale(Scale::Mv2, Some(1344), 1083);
        assert_eq!(locked.mv_per_div, Some(2));
        assert!(locked.limited);
        // A missing/invalid reference cannot leave a voltage label on a raw
        // plot, even when the user selected a fixed mV range.
        for reference in [None, Some(0), Some(FULL_SCALE)] {
            let raw = reading.plot_scale(Scale::Mv2, reference, 1083);
            assert_eq!(raw.mv_per_div, None);
            assert!(!raw.limited);
        }
        assert_eq!(
            reading.plot_scale(Scale::Mv2, Some(1344), 0).mv_per_div,
            None
        );
        samples.fill(0);
        samples[0] = FULL_SCALE;
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        let auto = reading.plot_scale(Scale::Auto, Some(1344), 1083);
        assert_eq!(auto.mv_per_div, Some(500));
        assert!(auto.limited);
    }

    #[test]
    fn flat_capture_has_no_trigger_or_invented_ripple() {
        let reading = analyze(&[2048; SAMPLE_COUNT], Timebase::Us50, WINDOW);
        assert_eq!((reading.min, reading.max, reading.mean), (2048, 2048, 2048));
        assert_eq!(reading.peak_to_peak(), 0);
        assert_eq!(reading.rms_tenths_mv(1344, 1083), Some(0));
        let plot = reading.plot_scale(Scale::Auto, Some(1344), 1083);
        assert!(plot.min < i32::from(reading.mean) && plot.max > i32::from(reading.mean));
        assert!(!plot.limited);
        assert!(!reading.triggered);
        assert!(!reading.clipped());
        assert!(reading.trace.iter().all(|bin| *bin
            == Envelope {
                min: 2048,
                max: 2048
            }));
    }

    #[test]
    fn trigger_window_preserves_peaks_without_wrapping() {
        let mut samples = [1000; SAMPLE_COUNT];
        samples[10..20].fill(3000);
        samples[SAMPLE_COUNT - 1] = FULL_SCALE;
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert_eq!(
            reading.mean,
            (samples.iter().map(|&v| u32::from(v)).sum::<u32>() / SAMPLE_COUNT as u32) as u16
        );
        assert!(reading.triggered);
        assert_eq!(reading.trace[0].max, 3000);
        assert_eq!(reading.trace.last().map(|bin| bin.max), Some(1000));
        assert!(reading.trace.iter().all(|bin| bin.max <= 3000));
        assert_eq!(reading.peak_to_peak(), FULL_SCALE - 1000);
        assert!(reading.clipped());
    }

    #[test]
    fn noise_at_the_mean_does_not_trigger_before_the_real_edge() {
        // Without hysteresis the noise below crossed the mean at sample 1
        // and the trace jumped between captures.
        let mut samples = [1000; SAMPLE_COUNT];
        samples[WINDOW..].fill(1100);
        for (index, sample) in samples[..100].iter_mut().enumerate() {
            *sample = if index % 2 == 0 { 1053 } else { 1056 };
        }
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert_eq!(reading.mean, 1055);
        assert!(reading.triggered);
        assert_eq!(
            reading.trace[0],
            Envelope {
                min: 1100,
                max: 1100
            }
        );
    }

    #[test]
    fn late_crossing_uses_untriggered_window_and_bins_keep_narrow_peaks() {
        let mut samples = [2000; SAMPLE_COUNT];
        samples[WINDOW + 1] = 4000;
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert!(!reading.triggered);
        assert!(reading.trace.iter().all(|bin| bin.max == 2000));
        // A one-sample peak must survive binning when it is in the window.
        samples[2] = 4000;
        let reading = analyze(&samples, Timebase::Us50, WINDOW);
        assert!(reading.triggered);
        assert_eq!(
            reading.trace[0],
            Envelope {
                min: 2000,
                max: 4000
            }
        );
    }

    #[test]
    fn eight_bit_results_span_the_twelve_bit_range() {
        let mut samples = [0, 1, 128, 255];
        widen_eight_bit(&mut samples);
        assert_eq!(samples, [0, 16, 2056, FULL_SCALE]);
        // The fast steps really are faster than the 12-bit settling allows.
        let fast = Timebase::Us5.sampling(37_500_000).unwrap();
        assert_eq!(fast.sample_cycles, FAST_SAMPLE_CYCLES);
        assert_eq!(fast.rate_hz(37_500_000), 1_875_000);
        assert!(!Timebase::Us50.sampling(37_500_000).unwrap().eight_bit);
    }

    #[test]
    fn stock_zoom_and_existing_steps_share_one_ordered_selector() {
        assert_eq!(
            Timebase::ALL.map(Timebase::us_per_div),
            [3, 5, 6, 10, 15, 20, 30, 50, 60, 100, 120, 200, 240, 500]
        );
        for (clock, rate, window) in [(30_000_000, 1_500_000, 36), (37_500_000, 1_875_000, 45)] {
            for (step, factor) in [(Timebase::Us3, 1), (Timebase::Us6, 2), (Timebase::Us15, 5)] {
                let profile = step.sampling(clock).unwrap();
                assert_eq!(profile.window, window * factor);
                assert_eq!(profile.rate_hz(clock), rate);
            }
            assert!(!Timebase::Us30.sampling(clock).unwrap().eight_bit);
        }
        assert!(Timebase::Us500.sampling(u32::MAX).is_none());
    }

    #[test]
    fn every_column_keeps_both_extremes_when_decimating() {
        let samples = core::array::from_fn(|i| if i % 2 == 0 { 3500 } else { 500 });
        let reading = analyze(&samples, Timebase::Us120, TRACE_COLUMNS * 2);
        assert_eq!(
            reading.trace,
            [Envelope {
                min: 500,
                max: 3500
            }; 224]
        );
    }

    #[test]
    fn short_windows_interpolate_between_samples() {
        // Alternating samples trigger at index 1; at two columns per sample,
        // even columns land on samples and odd ones halfway between.
        let samples = core::array::from_fn(|index| 1000 + (index % 2) as u16 * 100);
        let reading = analyze(&samples, Timebase::Us5, TRACE_COLUMNS / 2);
        assert!(reading.triggered);
        let values: [u16; 4] = core::array::from_fn(|column| {
            let bin = reading.trace[column];
            assert_eq!(bin.min, bin.max);
            bin.min
        });
        assert_eq!(values, [1100, 1050, 1000, 1050]);
    }
}
