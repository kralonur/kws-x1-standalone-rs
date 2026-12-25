//! Graph history stays in RAM. Short windows retain peaks of raw readings,
//! AUTO combines these with one-second averages and older peaks of averages.

/// Number of one-second averages, independent of the selected window.
pub const SECONDS: usize = GraphWindow::Min10.seconds();
/// Milliseconds per history sample.
const SAMPLE_MS: u64 = 1000;
const BLOCK: usize = 30;
const HORIZON: usize = 3 * 3600;
// Only evicted seconds enter the block ring. Both rings use one write
// counter, so its wrap must coincide with the start of both rings.
const OLDER_SECONDS: usize = HORIZON - SECONDS;
const BLOCKS: usize = OLDER_SECONDS / BLOCK;
const _: () = assert!(OLDER_SECONDS.is_multiple_of(SECONDS) && SECONDS.is_multiple_of(BLOCK));
const FAST_MS: u64 = 200;
const FAST_HZ: usize = (SAMPLE_MS / FAST_MS) as usize;
// AUTO keeps 60 complete seconds plus the current fractional second.
const FAST_SECONDS: usize = 60;
const FAST: usize = (FAST_SECONDS + 1) * FAST_HZ;
const FAST_BASE: usize = SECONDS + BLOCKS;
const SLOTS: usize = FAST_BASE + FAST;

/// How far back the graph reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphWindow {
    #[default]
    Auto,
    Sec10,
    Sec30,
    Min1,
    Min2,
    Min5,
    Min10,
    Min30,
    Hour1,
    Hour2,
    Hour3,
    // These are trace-local windows. Keep ALL and the ordinary 1 min
    // average unchanged, even though Detail60 has the same duration.
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    Detail10,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    Detail30,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    Detail60,
}

impl GraphWindow {
    /// The windows, in Left/Right order.
    pub const ALL: [Self; 11] = [
        Self::Auto,
        Self::Sec10,
        Self::Sec30,
        Self::Min1,
        Self::Min2,
        Self::Min5,
        Self::Min10,
        Self::Min30,
        Self::Hour1,
        Self::Hour2,
        Self::Hour3,
    ];

    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    pub const DETAILS: [Self; 3] = [Self::Detail10, Self::Detail30, Self::Detail60];

    pub const fn is_detail(self) -> bool {
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        {
            matches!(self, Self::Detail10 | Self::Detail30 | Self::Detail60)
        }
        #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
        {
            false
        }
    }

    pub const fn seconds(self) -> usize {
        match self {
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail10 => 10,
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail30 => 30,
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail60 => 60,
            Self::Sec10 => 10,
            Self::Sec30 => 30,
            Self::Min1 => 60,
            Self::Min2 => 120,
            Self::Min5 => 300,
            Self::Min10 => 600,
            Self::Min30 => 1800,
            Self::Hour1 => 3600,
            Self::Hour2 => 7200,
            // Both windows roll after three hours.
            Self::Hour3 | Self::Auto => HORIZON,
        }
    }

    pub const fn fast(self) -> bool {
        self.is_detail() || matches!(self, Self::Sec10 | Self::Sec30)
    }

    pub const fn points(self) -> usize {
        let seconds = self.seconds();
        if matches!(self, Self::Auto) {
            // Replace the newest 60 averages. Unused slots pad the far left.
            SECONDS + BLOCKS - FAST_SECONDS + FAST
        } else if self.fast() {
            seconds * FAST_HZ
        } else if seconds > SECONDS {
            SECONDS + (seconds - SECONDS) / BLOCK
        } else {
            seconds
        }
    }

    /// Time behind the newest point. In every long view the last ten minutes
    /// keep one-second resolution. Older points mark the start of each block.
    pub fn age_ms(self, offset: usize, block_phase: u8) -> u32 {
        let ms = if self.fast() {
            offset * FAST_MS as usize
        } else if offset >= SECONDS {
            (SECONDS + usize::from(block_phase) + (offset - SECONDS) * BLOCK) * 1000
        } else {
            offset * 1000
        };
        ms as u32
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail10 => "10s",
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail30 => "30s",
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            Self::Detail60 => "60s",
            Self::Sec10 => "10s",
            Self::Sec30 => "30s",
            Self::Min1 => "1min",
            Self::Min2 => "2min",
            Self::Min5 => "5min",
            Self::Min10 => "10min",
            Self::Min30 => "30min",
            Self::Hour1 => "1h",
            Self::Hour2 => "2h",
            Self::Hour3 => "3h",
        }
    }
}

/// The clock phase is captured with A/B. It determines both joins in AUTO.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoSpan {
    pub elapsed_ms: u32,
    phase: u8,
    /// Distance between the oldest and newest bucket timestamps.
    pub width_ms: u32,
}

impl AutoSpan {
    pub fn seconds(self) -> u16 {
        (self.elapsed_ms / 1000) as u16
    }

    pub fn rolling(self) -> bool {
        self.seconds() as usize >= HORIZON
    }

    pub fn fast_points(self) -> usize {
        FAST_SECONDS * FAST_HZ + usize::from(self.phase) + 1
    }

    pub fn block_start(self) -> usize {
        self.fast_points() + SECONDS - FAST_SECONDS
    }

    /// Keep the oldest block when its start just precedes the rolling
    /// three-hour edge. It can still contain a peak inside the window.
    pub fn plot_points(self, phase: u8) -> usize {
        if self.width_ms >= HORIZON as u32 * 1000 {
            self.block_start() + BLOCKS
        } else {
            self.lower_bound(self.width_ms + 1, phase)
        }
    }

    /// Index of the first bucket starting at or before this instant,
    /// or the end of the range when even the oldest one starts later.
    pub fn lower_bound(self, age_ms: u32, phase: u8) -> usize {
        let mut lo = 0;
        let mut hi = GraphWindow::Auto.points();
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.age_ms(mid, phase) < age_ms {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn age_ms(self, offset: usize, block_phase: u8) -> u32 {
        if offset < self.fast_points() {
            return offset as u32 * FAST_MS as u32;
        }
        let slow = offset - self.fast_points() + FAST_SECONDS;
        GraphWindow::Hour3.age_ms(slow, block_phase)
            + SAMPLE_MS as u32
            + u32::from(self.phase) * FAST_MS as u32
    }
}

impl GraphWindow {
    /// Initial fixed zoom for browsing the AUTO snapshot.
    pub fn resolve(self, seconds: u16) -> Self {
        if self != Self::Auto {
            return self;
        }
        match seconds {
            0..=60 => Self::Min1,
            61..=120 => Self::Min2,
            121..=300 => Self::Min5,
            301..=600 => Self::Min10,
            601..=1800 => Self::Min30,
            1801..=3600 => Self::Hour1,
            3601..=7200 => Self::Hour2,
            _ => Self::Hour3,
        }
    }
}

/// What the graph plots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphTrace {
    #[default]
    Power,
    Voltage,
    Current,
}

impl GraphTrace {
    /// The traces, in Left/Right order.
    pub const ALL: [Self; 3] = [Self::Power, Self::Voltage, Self::Current];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Power => "POWER",
            Self::Voltage => "VOLTAGE",
            Self::Current => "CURRENT",
        }
    }

    /// One letter for the graph header, where space is short.
    pub const fn letter(self) -> &'static str {
        match self {
            Self::Power => "P",
            Self::Voltage => "V",
            Self::Current => "C",
        }
    }

    pub const fn unit(self) -> &'static str {
        match self {
            Self::Power => "W",
            Self::Voltage => "V",
            Self::Current => "A",
        }
    }

    /// This trace's value in `sample`, in mW, mV or mA.
    pub fn value(self, sample: Sample) -> u32 {
        match self {
            Self::Power => sample.mw,
            Self::Voltage => sample.mv.into(),
            Self::Current => sample.ma.into(),
        }
    }
}

/// Voltage, current magnitude and power, in mV, mA and mW. 16 bits hold any
/// USB voltage (48 V at most) and current, keeping the history small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub mv: u16,
    pub ma: u16,
    pub mw: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    // 52 bits per point, no unaligned accesses. The calibrated current
    // register cannot exceed 17224 mA, so 15 bits hold mA + 1 (zero = gap).
    // Power uses 21 bits: 16 low, a shared byte per pair for bits 16..19,
    // and bit 20 in the spare high bit of the current word.
    vi: [(u16, u16); SLOTS],
    power_low: [u16; SLOTS],
    power_high: [u8; SLOTS.div_ceil(2)],
    // Last 200 ms tick + 1. Both rings use the same monotonic clock.
    tick_plus_one: Option<core::num::NonZeroU64>,
    first_ms: u64,
    elapsed_ms: u32,
    live: Option<Sample>,
    /// Next second in the shared ring cycle, modulo OLDER_SECONDS.
    head: usize,
    sums: [u64; 3],
    count: u32,
}

impl Default for History {
    fn default() -> Self {
        Self {
            vi: [(0, 0); SLOTS],
            power_low: [0; SLOTS],
            power_high: [0; SLOTS.div_ceil(2)],
            tick_plus_one: None,
            first_ms: 0,
            elapsed_ms: 0,
            live: None,
            head: 0,
            sums: [0; 3],
            count: 0,
        }
    }
}

impl History {
    fn fast_tick(&self) -> Option<u64> {
        self.tick_plus_one.map(|n| n.get() - 1)
    }

    /// Add a reading taken at `now_ms` (`None` when the meter had none). A
    /// finished second is stored as its average; whole seconds without any
    /// call (a stalled loop) are stored as gaps.
    pub fn sample(&mut self, now_ms: u64, reading: Option<Sample>) {
        let previous = self.fast_tick().map(|tick| tick / FAST_HZ as u64);
        if previous.is_none() {
            self.first_ms = now_ms;
        }
        self.elapsed_ms = now_ms
            .saturating_sub(self.first_ms)
            .min(HORIZON as u64 * SAMPLE_MS) as u32;
        self.record_fast(now_ms / FAST_MS, reading);
        let second = now_ms / SAMPLE_MS;
        if let Some(current) = previous
            && second > current
        {
            let count = u64::from(self.count);
            let [mv, ma, mw] = self.sums.map(|sum| sum.checked_div(count).unwrap_or(0));
            // Averages of u16 and u32 readings fit their own types.
            self.push((count > 0).then_some(Sample {
                mv: mv as u16,
                ma: ma as u16,
                mw: mw as u32,
            }));
            for _ in 0..(second - current - 1).min(HORIZON as u64) {
                self.push(None);
            }
        }
        if previous != Some(second) {
            self.sums = [0; 3];
            self.count = 0;
        }
        if let Some(Sample { mv, ma, mw }) = reading {
            let values = [u64::from(mv), u64::from(ma), u64::from(mw)];
            for (sum, value) in self.sums.iter_mut().zip(values) {
                *sum += value;
            }
            self.count += 1;
        }
    }

    // Keep each trace's peak before averaging. Bound gap filling even after
    // a long pause, and expose the in-progress bucket immediately.
    fn record_fast(&mut self, tick: u64, reading: Option<Sample>) {
        self.live = reading;
        let slot = FAST_BASE + (tick % FAST as u64) as usize;
        if self.fast_tick() == Some(tick) {
            if let Some(value) = reading {
                self.put(slot, Some(peaks(self.at(slot).unwrap_or_default(), value)));
            }
            return;
        }
        if let Some(last) = self.fast_tick() {
            for offset in 1..tick.saturating_sub(last).min(FAST as u64) as usize {
                self.put(FAST_BASE + (slot - FAST_BASE + FAST - offset) % FAST, None);
            }
        }
        self.tick_plus_one = core::num::NonZeroU64::new(tick + 1);
        self.put(slot, reading);
    }

    fn at(&self, slot: usize) -> Option<Sample> {
        let (mv, current) = self.vi[slot];
        let ma = (current & 0x7fff).checked_sub(1)?;
        let nibble = (self.power_high[slot / 2] >> ((slot % 2) * 4)) & 15;
        let mw = u32::from(self.power_low[slot])
            | (u32::from(nibble) << 16)
            | (u32::from(current & 0x8000) << 5);
        Some(Sample { mv, ma, mw })
    }

    fn put(&mut self, slot: usize, sample: Option<Sample>) {
        let Some(value) = sample else {
            self.vi[slot].1 = 0;
            return;
        };
        let power = value.mw.min(0x1f_ffff);
        let current = (value.ma.min(0x7ffe) + 1) | ((power >> 5) as u16 & 0x8000);
        self.vi[slot] = (value.mv, current);
        self.power_low[slot] = power as u16;
        let shift = (slot % 2) * 4;
        let byte = &mut self.power_high[slot / 2];
        *byte = (*byte & !(15 << shift)) | (((power >> 16) as u8 & 15) << shift);
    }

    fn push(&mut self, sample: Option<Sample>) {
        // Move the outgoing second into the older timeline exactly once.
        // The newest partial block never repeats a still-visible peak.
        let next = self.head % SECONDS;
        self.add_to_block(SECONDS + self.head / BLOCK, self.at(next));
        self.put(next, sample);
        self.head = (self.head + 1) % OLDER_SECONDS;
    }

    fn add_to_block(&mut self, slot: usize, sample: Option<Sample>) {
        // The current bucket participates immediately. A gap does not
        // discard earlier valid values in that same bucket.
        if self.head.is_multiple_of(BLOCK) {
            self.put(slot, sample);
        } else if let Some(value) = sample {
            self.put(slot, Some(peaks(self.at(slot).unwrap_or_default(), value)));
        }
    }

    /// The first point starts at its tick until compressed into its second.
    pub fn auto_span(&self) -> AutoSpan {
        let tick = self.fast_tick().unwrap_or(0);
        let first = self.first_ms / FAST_MS;
        let first_second = first / FAST_HZ as u64;
        let start = if tick / FAST_HZ as u64 > first_second + FAST_SECONDS as u64 {
            first_second * FAST_HZ as u64
        } else {
            first
        };
        let width = tick.saturating_sub(start) * FAST_MS;
        AutoSpan {
            phase: (tick % FAST_HZ as u64) as u8,
            elapsed_ms: self.elapsed_ms,
            width_ms: width.clamp(1, HORIZON as u64 * SAMPLE_MS) as u32,
        }
    }

    /// Whole seconds since the first completed second of the current block.
    pub fn block_phase(&self) -> u8 {
        ((self.head + BLOCK - 1) % BLOCK) as u8
    }

    /// Peaks or averages at the selected resolution, oldest first.
    pub fn recent(&self, window: GraphWindow) -> impl Iterator<Item = Option<Sample>> + '_ {
        let at = self.reader(window);
        (0..window.points()).rev().map(at)
    }

    /// Resolve the ring positions once per frame. Offset zero is the
    /// newest point. Always preserve gaps inside the selected window.
    pub fn reader(&self, window: GraphWindow) -> impl Fn(usize) -> Option<Sample> + '_ {
        let count = window.points();
        let newest = (self.fast_tick().unwrap_or(0) % FAST as u64) as usize;
        let (fast, skip) = if window == GraphWindow::Auto {
            (self.auto_span().fast_points(), FAST_SECONDS)
        } else if window.fast() {
            (count, 0)
        } else {
            (0, 0)
        };
        let last_second = self.head % SECONDS + SECONDS - 1;
        let last_block = self.head.div_ceil(BLOCK) + BLOCKS - 1;
        move |offset| {
            if offset >= count {
                return None;
            }
            if offset < fast {
                return self.at(FAST_BASE + (newest + FAST - offset) % FAST);
            }
            // Only completed seconds entirely outside the fast tail.
            let slow = offset - fast + skip;
            let slot = if slow < SECONDS {
                (last_second - slow) % SECONDS
            } else if slow < SECONDS + BLOCKS {
                SECONDS + (last_block - (slow - SECONDS)) % BLOCKS
            } else {
                return None;
            };
            self.at(slot)
        }
    }

    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    pub fn first_timestamp(&self) -> u64 {
        self.first_ms
    }
    /// Fixed minute/hour views end at the last completed second.
    pub fn newest_ms(&self, window: GraphWindow) -> u64 {
        if window.fast() || window == GraphWindow::Auto {
            return self.fast_tick().unwrap_or(0) * FAST_MS;
        }
        let second = self.fast_tick().unwrap_or(0) / FAST_HZ as u64;
        second * SAMPLE_MS
    }

    pub fn latest(&self) -> Option<Sample> {
        self.at((self.head + SECONDS - 1) % SECONDS)
    }

    /// Most recent poll, before peak selection or averaging in any window.
    pub fn live(&self) -> Option<Sample> {
        self.live
    }

    pub fn now(&self, window: GraphWindow) -> Option<Sample> {
        if window.fast() || window == GraphWindow::Auto {
            self.live
        } else {
            self.latest()
        }
    }

    pub fn max(&self, window: GraphWindow) -> Option<Sample> {
        self.recent(window).flatten().reduce(peaks)
    }
}

#[cfg(not(feature = "charging-logs"))]
#[derive(Default)]
pub struct GraphReadout {
    tick: u64,
    pub sample: Option<Sample>,
}

#[cfg(not(feature = "charging-logs"))]
impl GraphReadout {
    /// Latch all three quantities together at about 4 Hz. A lost reading
    /// clears the header immediately, even with a frozen or very slow plot.
    pub fn update(&mut self, ms: u64, latest: Option<Sample>, trace: GraphTrace) -> bool {
        let tick = ms / 250;
        if tick == self.tick && self.sample.is_some() == latest.is_some() {
            return false;
        }
        self.tick = tick;
        let old = self.sample;
        self.sample = latest;
        old.map(|s| trace.value(s)) != latest.map(|s| trace.value(s))
    }
}

fn peaks(a: Sample, b: Sample) -> Sample {
    Sample {
        mv: a.mv.max(b.mv),
        ma: a.ma.max(b.ma),
        mw: a.mw.max(b.mw),
    }
}

const _: () = assert!(core::mem::size_of::<History>() <= 8256);

#[cfg(not(feature = "charging-logs"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursors {
    /// Point offsets from the right, independent of display pixels.
    pub a: u16,
    pub b: u16,
    /// Span of the historical viewport. Both cursors remain absolute offsets.
    pub history: Option<GraphWindow>,
    generation: u8,
}
#[cfg(not(feature = "charging-logs"))]
impl Cursors {
    pub fn start(&mut self) {
        self.a = 0;
        self.b = 0;
        self.history = None;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn zoom_in(&mut self) {
        if let Some(span) = self.history {
            use GraphWindow::*;
            self.history = Some(match span {
                Hour3 => Hour2,
                Hour2 => Hour1,
                Hour1 => Min30,
                Min30 => Min10,
                Min10 => Min5,
                Min5 => Min2,
                Min2 => Min1,
                _ => Hour3,
            });
        }
    }

    /// Tap by one real record. Repeat by about a division of screen time,
    /// stopping at the transition before changing the step size.
    pub fn pan(&mut self, second: bool, right: bool, repeat: bool, oldest: u16) {
        self.pan_with_tail(second, right, repeat, oldest, 0);
    }
    pub fn pan_with_tail(
        &mut self,
        second: bool,
        right: bool,
        repeat: bool,
        oldest: u16,
        fast: u16,
    ) {
        let Some(span) = self.history else { return };
        let slot = if second { &mut self.b } else { &mut self.a };
        let seam = if fast == 0 {
            SECONDS as u16
        } else {
            fast + (SECONDS - FAST_SECONDS) as u16
        };
        let seconds = (span.seconds() / 10) as u16;
        // At a join, use the resolution in the direction of travel.
        let from = if right { slot.saturating_sub(1) } else { *slot };
        let (low, high, stride) = if from < fast {
            (0, fast, seconds * FAST_HZ as u16)
        } else if from < seam {
            (fast, seam, seconds)
        } else {
            (seam, oldest, seconds.div_ceil(BLOCK as u16))
        };
        let step = if repeat { stride } else { 1 };
        *slot = if right {
            slot.saturating_sub(step).max(low)
        } else {
            slot.saturating_add(step).min(high)
        }
        .min(oldest);
    }
    pub fn move_by(&mut self, window: GraphWindow, second: bool, right: bool, repeat: bool) {
        let offset = if second { &mut self.b } else { &mut self.a };
        let step = if repeat {
            (window.points() / 60).clamp(2, 10) as u16
        } else {
            1
        };
        *offset = if right {
            offset.saturating_sub(step)
        } else {
            offset.saturating_add(step).min(window.points() as u16 - 1)
        };
    }
}
/// A frozen value uses at most 21 bits. Keep three bytes per point, with
/// 0xffffff reserved for gaps. AUTO needs at most 1185 slots.
#[cfg(not(feature = "charging-logs"))]
pub struct Frozen {
    pub auto: AutoSpan,
    values: [[u8; 3]; GraphWindow::Auto.points()],
    visible: usize,
    oldest: u16,
    pub block_phase: u8,
    key: Option<(u8, GraphWindow, GraphTrace)>,
    pub newest: u64,
    pub now: u64,
}
#[cfg(not(feature = "charging-logs"))]
impl Default for Frozen {
    fn default() -> Self {
        Self {
            auto: AutoSpan::default(),
            values: [[0xff; 3]; GraphWindow::Auto.points()],
            visible: 0,
            oldest: 0,
            block_phase: 0,
            key: None,
            newest: 0,
            now: 0,
        }
    }
}
#[cfg(not(feature = "charging-logs"))]
impl Frozen {
    pub fn update(
        &mut self,
        history: &History,
        window: GraphWindow,
        trace: GraphTrace,
        active: Option<Cursors>,
        now: u64,
    ) {
        // All minute/hour windows share one time axis. Capture it only once,
        // including points outside the current view, in the existing buffer.
        let browsing = active.is_some_and(|p| p.history.is_some());
        if self.key.map(|k| k.0) != active.map(|p| p.generation) {
            self.auto = history.auto_span();
        }
        let auto = window == GraphWindow::Auto;
        self.visible = if browsing && !auto {
            GraphWindow::Hour3
        } else {
            window
        }
        .points();
        let window = if auto || (window.fast() && !browsing) {
            window
        } else {
            GraphWindow::Hour3
        };
        let key = active.map(|position| (position.generation, window, trace));
        if self.key == key {
            return;
        }
        self.key = key;
        if key.is_some() {
            self.newest = history.newest_ms(window);
            self.block_phase = history.block_phase();
            self.now = now;
            self.oldest = 0;
            for ((offset, slot), sample) in self.values[..window.points()]
                .iter_mut()
                .enumerate()
                .rev()
                .zip(history.recent(window))
            {
                if sample.is_some() && self.oldest == 0 {
                    self.oldest = offset as u16;
                }
                let [lo, mid, hi, _] = sample.map_or(u32::MAX, |s| trace.value(s)).to_le_bytes();
                *slot = [lo, mid, hi];
            }
        }
    }
    pub fn oldest(&self) -> u16 {
        self.oldest
    }
    pub fn value(&self, offset: usize) -> Option<u32> {
        self.key?;
        let [lo, mid, hi] = *self.values[..self.visible].get(offset)?;
        let value = u32::from_le_bytes([lo, mid, hi, 0]);
        (value != 0xff_ffff).then_some(value)
    }
}

/// Rounded, padded bounds. Never show a span narrower than 200 mV.
#[cfg(not(feature = "charging-logs"))]
pub fn voltage_range(min: u32, max: u32) -> (u32, u32) {
    let pad = ((max - min) / 10).max(10);
    let extent = (max - min + 2 * pad).max(200);
    let step = if extent <= 500 {
        10
    } else if extent <= 2500 {
        50
    } else {
        100
    };
    let low = min.saturating_sub(pad + (extent - (max - min + 2 * pad)) / 2) / step * step;
    let high = low + (max + pad - low).max(extent).div_ceil(step * 5) * (step * 5);
    (low, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use GraphWindow::*;

    fn point(n: u16) -> Sample {
        Sample {
            mv: n,
            ma: n,
            mw: u32::from(n) * 2,
        }
    }

    #[test]
    fn fast_windows_keep_raw_peaks_before_averaging() {
        let mut h = History::default();
        let spike = Sample {
            mv: 48_000,
            ma: 5_000,
            mw: 240_000,
        };
        let base = Sample {
            mv: 50_000,
            ma: 100,
            mw: 5_000,
        };
        h.sample(0, Some(spike));
        h.sample(100, Some(base));
        assert_eq!(h.now(Sec10), Some(base));
        let high = Sample {
            mv: base.mv,
            ..spike
        };
        assert_eq!(h.max(Sec10), Some(high));
        assert_eq!(h.recent(Sec30).last(), Some(Some(high)));
        for i in 2..=10 {
            h.sample(i * 100, Some(base));
        }
        assert_eq!(h.now(Min1).unwrap().mw, 28_500);
        assert_eq!(h.max(Min1).unwrap().mw, 28_500);
        assert_eq!(h.max(Sec30), Some(high));
        h.sample(10_000, None);
        assert_eq!(h.max(Sec10), Some(base));
        assert_eq!(h.now(Sec10), None);
        assert_eq!(h.max(Sec30), Some(high));
        h.sample(30_000, Some(point(0)));
        assert_eq!(h.max(Sec30), Some(base));
        h.sample(61_000, None);
        assert!(h.recent(Sec30).all(|s| s.is_none()));
    }

    #[test]
    fn fast_ring_wraps_and_keeps_real_time_gaps() {
        let mut h = History::default();
        for n in 0..400u16 {
            h.sample(u64::from(n) * 200, Some(point(n)));
        }
        assert!(h.recent(Sec10).eq((350..400).map(|n| Some(point(n)))));
        assert!(h.recent(Sec30).eq((250..400).map(|n| Some(point(n)))));
        h.sample(402 * 200, Some(point(0)));
        assert!(
            h.recent(Sec10)
                .skip(46)
                .eq([Some(point(399)), None, None, Some(point(0))])
        );
    }

    #[test]
    fn plot_clock_uses_capture_time_even_when_starting_between_blocks() {
        let mut h = History::default();
        for ms in [17125, 18214, 46200, 47045] {
            h.sample(ms, Some(point(1)));
        }
        assert_eq!(h.newest_ms(Sec10), 47000);
        assert_eq!(h.newest_ms(Min1), 47000);
        assert_eq!(h.newest_ms(Hour1), 47000);
        assert_eq!(h.block_phase(), 29);
        h.sample(48860, Some(point(2)));
        assert_eq!(h.newest_ms(Sec30), 48800);
        assert_eq!(h.newest_ms(Min2), 48000);
        assert_eq!(h.newest_ms(Hour1), 48000);
        assert_eq!(h.block_phase(), 0);
    }

    #[test]
    fn minute_windows_keep_every_second_after_two_wraps() {
        let mut h = History::default();
        for n in 0..15_031u16 {
            h.sample(u64::from(n) * 1000, Some(point(n)));
        }
        assert_eq!(h.latest(), Some(point(15_029)));
        for w in [Min1, Min2, Min5, Min10] {
            let from = 15_030 - w.seconds() as u16;
            assert!(h.recent(w).eq((from..15_030).map(|n| Some(point(n)))));
        }
    }

    #[test]
    fn expanding_the_plot_preserves_the_entire_previous_trace() {
        let mut h = History::default();
        let windows = [Min10, Min30, Hour1, Hour2, Hour3];
        for s in 0..=22000u64 {
            let reading = match s % 173 {
                0..=14 => Some(point(100)),
                40..=75 => None,
                _ => Some(point(2200)),
            };
            h.sample(s * 1000, reading);
            if !matches!(
                s,
                600 | 615 | 1800 | 3601 | 7207 | 10200 | 10800 | 10801 | 22000
            ) {
                continue;
            }
            for pair in windows.windows(2) {
                let [small, large] = [pair[0], pair[1]];
                let extra = large
                    .points()
                    .checked_sub(small.points())
                    .expect("lost detail on expansion");
                assert!(
                    h.recent(large).skip(extra).eq(h.recent(small)),
                    "{s} {large:?}"
                );
                assert_eq!(h.newest_ms(large), h.newest_ms(small));
                for i in 0..small.points() {
                    assert_eq!(
                        large.age_ms(i, h.block_phase()),
                        small.age_ms(i, h.block_phase())
                    );
                }
            }
        }
    }

    #[test]
    fn thirty_minutes_keeps_the_start_of_a_charge_and_real_gaps() {
        let mut h = History::default();
        for s in 0..=600 {
            h.sample(
                s * 1000,
                match s {
                    0..=14 => Some(point(100)),
                    32..=39 => None,
                    _ => Some(point(2200)),
                },
            );
        }
        assert_eq!(h.recent(Min30).flatten().next(), Some(point(100)));
        assert!(
            h.recent(Min30)
                .skip(Min30.points() - SECONDS)
                .eq(h.recent(Min10))
        );
        assert_eq!(h.newest_ms(Min30), h.newest_ms(Min10));
        assert_eq!(h.max(Min30), h.max(Min10));
    }

    #[test]
    fn long_view_join_never_repeats_a_future_peak_even_after_wrap() {
        let mut h = History::default();
        for s in 0..=HORIZON + BLOCK {
            h.sample(1000 * s as u64, Some(point(s as u16)));
            if !(600..=632).contains(&s) && s.abs_diff(OLDER_SECONDS) > BLOCK && s < HORIZON - BLOCK
            {
                continue;
            }
            let phase = h.block_phase();
            let mut plot = h.recent(Hour3);
            for i in (0..BLOCKS).rev() {
                let age = Hour3.age_ms(SECONDS + i, phase) as usize / 1000;
                let start = s.checked_sub(age + 1);
                let expected = start.map(|t| {
                    assert_eq!(t % BLOCK, 0);
                    point(((t + BLOCK).min(s - SECONDS) - 1) as u16)
                });
                assert_eq!(plot.next(), Some(expected), "s={s}, i={i}");
            }
            assert!(plot.eq(h.recent(Min10)));
        }
    }

    #[cfg(not(feature = "charging-logs"))]
    #[test]
    fn frozen_three_hour_trace_preserves_all_power_bits_zero_and_gaps() {
        let mut h = History::default();
        let high = Sample {
            mw: 0x1f_ffff,
            ..point(0)
        };
        for s in 0..=HORIZON {
            let reading = match s {
                0 => Some(high),
                1..=89 => None,
                _ => Some(point(0)),
            };
            h.sample(s as u64 * 1000, reading);
        }
        let mut f = Frozen::default();
        f.update(
            &h,
            Hour3,
            GraphTrace::Power,
            Some(Cursors::default()),
            10800000,
        );
        assert_eq!(f.value(939), Some(high.mw));
        assert_eq!(f.value(938), None);
        assert_eq!(f.value(0), Some(0));
        assert_eq!(f.value(940), None);
    }

    #[cfg(not(feature = "charging-logs"))]
    #[test]
    fn frozen_thirty_minute_cursor_keeps_the_partial_block_time() {
        let mut h = History::default();
        for s in 0..=617 {
            h.sample(1000 * s, Some(point(s as u16)));
        }
        let mut f = Frozen::default();
        let cursor = Some(Cursors::default());
        f.update(&h, Min30, GraphTrace::Voltage, cursor, 617000);
        h.sample(631000, None);
        f.update(&h, Min30, GraphTrace::Voltage, cursor, 631000);
        assert_eq!(f.value(599), Some(17));
        assert_eq!(f.value(600), Some(16));
        assert_eq!(Min30.age_ms(599, f.block_phase), 599000);
        assert_eq!(Min30.age_ms(600, f.block_phase), 616000);
        assert_eq!(Min30.age_ms(601, f.block_phase), 646000);
    }

    #[test]
    fn long_windows_keep_independent_peaks_and_expire_in_block_order() {
        let mut h = History::default();
        let base = point(2);
        for n in 0..7200 {
            let mut s = base;
            if n == 4 {
                s.mv = 21_000;
            }
            if n == 8 {
                s.ma = 5000;
            }
            if n == 18 {
                s.mw = 89_000;
            }
            if n == 4000 {
                s.mw = 30_000;
            }
            if n == 6000 {
                s.mw = 18_000;
            }
            h.sample(n * 1000, Some(s));
        }
        h.sample(7_200_000, Some(point(33)));
        let first = Sample {
            mv: 21_000,
            ma: 5_000,
            mw: 89_000,
        };
        assert_eq!(h.recent(Hour2).next(), Some(Some(first)));
        assert_eq!(h.max(Hour2), Some(first));
        assert_eq!(h.max(Hour1).unwrap().mw, 30_000);
        assert_eq!(h.max(Min30).unwrap().mw, 18_000);
        assert_eq!(h.max(Min10), Some(base));
        h.sample(7_201_000, None);
        assert_eq!(h.recent(Hour2).last(), Some(Some(point(33))));
        assert_eq!(h.max(Hour2).unwrap().mw, 30_000);
        assert_eq!(h.latest(), Some(point(33)));
    }

    #[test]
    fn packed_pairs_keep_zero_gaps_and_all_meter_power_bits_separate() {
        use crate::calibration::{Calibration, MAX_CORRECTION_PPM, MAX_ZERO_UA};
        let cal = Calibration {
            current_ppm: MAX_CORRECTION_PPM as i32,
            voltage_ppm: MAX_CORRECTION_PPM as i32,
            zero_ua: MAX_ZERO_UA as i32,
        };
        let ma = cal.milliamps(i16::MIN as u16).unsigned_abs();
        let mw = cal.millivolts(u16::MAX) * ma / 1000;
        assert!(ma <= 0x7ffe && mw <= 0x1f_ffff);
        let mut h = History::default();
        for n in 0..32u32 {
            let a = Sample {
                mv: u16::MAX,
                ma: ma as u16,
                mw: (n << 16) | 0xabcd,
            };
            let b = Sample {
                mv: 5000,
                ma: 1250,
                mw: ((31 - n) << 16) | 0x1234,
            };
            h.put(0, Some(a));
            h.put(1, Some(b));
            assert_eq!(h.at(0), Some(a));
            assert_eq!(h.at(1), Some(b));
            h.put(0, None);
            assert_eq!(h.at(0), None);
            h.put(0, Some(point(0)));
            assert_eq!(h.at(0), Some(point(0)));
            assert_eq!(h.at(1), Some(b));
        }
    }

    #[test]
    fn three_hours_expire_independently_of_the_selected_window() {
        let mut h = History::default();
        let spike = Sample {
            mv: 20_000,
            ma: 5000,
            mw: 100_000,
        };
        for s in 0..=10_800u64 {
            h.sample(s * 1000, Some(if s == 7 { spike } else { point(5) }));
        }
        assert_eq!(h.recent(Hour3).count(), 940);
        assert_eq!(h.recent(Hour3).next(), Some(Some(spike)));
        assert_eq!(h.max(Sec10), Some(point(5)));
        assert_eq!(h.max(Hour2), Some(point(5)));
        assert_eq!(h.max(Hour3), Some(spike));
        h.sample(10_801_000, Some(point(3)));
        assert_eq!(h.max(Hour3), Some(point(5)));
        for s in 10_802..=32_400u64 {
            h.sample(s * 1000, Some(point(s as u16)));
        }
        assert!(
            h.recent(Hour3).eq((0..340u16)
                .map(|i| 21629 + i * 30)
                .chain(31800..32400)
                .map(|s| Some(point(s))))
        );
        assert_eq!(h.recent(Hour2).next(), Some(Some(point(25229))));
        assert_eq!(h.latest(), Some(point(32399)));
    }

    #[test]
    fn gaps_zero_reset_and_partial_buckets() {
        let mut h = History::default();
        h.sample(0, Some(point(0)));
        h.sample(31_000, Some(point(1)));
        assert_eq!(
            h.recent(Hour2).nth(Hour2.points() - 31),
            Some(Some(point(0)))
        );
        assert_eq!(h.latest(), None);
        h.sample(32_000, None);
        assert_eq!(h.recent(Hour2).last(), Some(Some(point(1))));
        h.sample(12_000_000, None);
        for w in GraphWindow::ALL {
            assert_eq!(h.recent(w).count(), w.points());
            assert!(h.recent(w).all(|s| s.is_none()));
        }
        assert_eq!(History::default().max(Hour2), None);
    }
}
