//! Graph history stays in RAM. Short windows retain peaks of raw readings,
//! minute windows show averages, and long windows keep peaks of averages.

/// Number of one-second averages, independent of the selected window.
pub const SECONDS: usize = GraphWindow::Min10.seconds();
/// Milliseconds per history sample.
const SAMPLE_MS: u64 = 1000;
const BLOCK: usize = 30;
const HORIZON: usize = 7200;
const BLOCKS: usize = HORIZON / BLOCK;
const FAST_MS: u64 = 200;
const FAST_HZ: usize = (SAMPLE_MS / FAST_MS) as usize;
const FAST: usize = 30 * FAST_HZ;
const FAST_BASE: usize = SECONDS + BLOCKS;
const SLOTS: usize = FAST_BASE + FAST;

/// How far back the graph reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphWindow {
    Sec10,
    Sec30,
    Min1,
    #[default]
    Min2,
    Min5,
    Min10,
    Min30,
    Hour1,
    Hour2,
}

impl GraphWindow {
    /// The windows, in Left/Right order.
    pub const ALL: [Self; 9] = [
        Self::Sec10, Self::Sec30,
        Self::Min1, Self::Min2, Self::Min5, Self::Min10,
        Self::Min30, Self::Hour1, Self::Hour2,
    ];

    pub const fn seconds(self) -> usize {
        match self {
            Self::Sec10 => 10,
            Self::Sec30 => 30,
            Self::Min1 => 60,
            Self::Min2 => 120,
            Self::Min5 => 300,
            Self::Min10 => 600,
            Self::Min30 => 1800,
            Self::Hour1 => 3600,
            Self::Hour2 => HORIZON,
        }
    }

    pub const fn fast(self) -> bool {
        matches!(self, Self::Sec10 | Self::Sec30)
    }

    pub const fn points(self) -> usize {
        let seconds = self.seconds();
        if self.fast() {
            seconds * FAST_HZ
        } else if seconds > SECONDS {
            seconds / BLOCK
        } else {
            seconds
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sec10 => "10 S",
            Self::Sec30 => "30 S",
            Self::Min1 => "1 MIN",
            Self::Min2 => "2 MIN",
            Self::Min5 => "5 MIN",
            Self::Min10 => "10 MIN",
            Self::Min30 => "30 MIN",
            Self::Hour1 => "1 H",
            Self::Hour2 => "2 H",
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
    // Three rings within the original RAM budget. Even 65535 mV at
    // 65535 mA fits in 24 bits of mW. Split the column to avoid padding
    // or unaligned accesses. A missing reading is distinct from zero.
    vi: [(u16, u16); SLOTS],
    power_low: [u16; SLOTS],
    power_high: [u8; SLOTS],
    fast_tick: Option<u64>,
    live: Option<Sample>,
    valid: [u8; SLOTS.div_ceil(8)],
    /// Next second in the two-hour cycle. BLOCK divides SECONDS and HORIZON.
    head: usize,
    /// The second being averaged, and its readings' sums and count.
    second: Option<u64>,
    sums: [u64; 3],
    count: u32,
}

impl Default for History {
    fn default() -> Self {
        Self {
            vi: [(0, 0); SLOTS],
            power_low: [0; SLOTS],
            power_high: [0; SLOTS],
            fast_tick: None,
            live: None,
            valid: [0; SLOTS.div_ceil(8)],
            head: 0,
            second: None,
            sums: [0; 3],
            count: 0,
        }
    }
}

impl History {
    /// Add a reading taken at `now_ms` (`None` when the meter had none). A
    /// finished second is stored as its average; whole seconds without any
    /// call (a stalled loop) are stored as gaps.
    pub fn sample(&mut self, now_ms: u64, reading: Option<Sample>) {
        self.record_fast(now_ms / FAST_MS, reading);
        let second = now_ms / SAMPLE_MS;
        if let Some(current) = self.second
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
        if self.second != Some(second) {
            self.second = Some(second);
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
        if self.fast_tick == Some(tick) {
            if let Some(value) = reading {
                self.put(slot, Some(peaks(self.at(slot).unwrap_or_default(), value)));
            }
            return;
        }
        if let Some(last) = self.fast_tick {
            for offset in 1..tick.saturating_sub(last).min(FAST as u64) as usize {
                self.put(FAST_BASE + (slot - FAST_BASE + FAST - offset) % FAST, None);
            }
        }
        self.fast_tick = Some(tick);
        self.put(slot, reading);
    }

    fn at(&self, slot: usize) -> Option<Sample> {
        (self.valid[slot / 8] & (1 << (slot % 8)) != 0).then(|| Sample {
            mv: self.vi[slot].0,
            ma: self.vi[slot].1,
            mw: u32::from(self.power_low[slot]) | (u32::from(self.power_high[slot]) << 16),
        })
    }

    fn put(&mut self, slot: usize, sample: Option<Sample>) {
        let byte = &mut self.valid[slot / 8];
        let mask = 1 << (slot % 8);
        if let Some(value) = sample {
            self.vi[slot] = (value.mv, value.ma);
            let power = value.mw.min(0x00ff_ffff);
            self.power_low[slot] = power as u16;
            self.power_high[slot] = (power >> 16) as u8;
            *byte |= mask;
        } else {
            *byte &= !mask;
        }
    }

    fn push(&mut self, sample: Option<Sample>) {
        self.put(self.head % SECONDS, sample);
        let slot = SECONDS + self.head / BLOCK;
        // The current bucket participates immediately. A gap does not
        // discard earlier valid values in that same bucket.
        if self.head.is_multiple_of(BLOCK) {
            self.put(slot, sample);
        } else if let Some(value) = sample {
            self.put(slot, Some(peaks(self.at(slot).unwrap_or_default(), value)));
        }
        self.head = (self.head + 1) % HORIZON;
    }

    /// Peaks or averages at the selected resolution, oldest first.
    pub fn recent(&self, window: GraphWindow) -> impl Iterator<Item = Option<Sample>> + '_ {
        let (base, end, len) = if window.fast() {
            let newest = (self.fast_tick.unwrap_or(0) % FAST as u64) as usize;
            (FAST_BASE, newest + 1, FAST)
        } else if window.seconds() > SECONDS {
            (SECONDS, self.head.div_ceil(BLOCK), BLOCKS)
        } else {
            (0, self.head % SECONDS, SECONDS)
        };
        let count = window.points();
        let start = end + len - count;
        (start..start + count).map(move |i| self.at(base + i % len))
    }

    /// Time at which the newest displayed point entered the ring. Long
    /// blocks start with their first *completed* second, relative to reset.
    pub fn newest_ms(&self, window: GraphWindow) -> u64 {
        if window.fast() {
            return self.fast_tick.unwrap_or(0) * FAST_MS;
        }
        let second = self.second.unwrap_or(0);
        let age = if window.seconds() > SECONDS {
            (self.head + BLOCK - 1) % BLOCK
        } else {
            0
        };
        second.saturating_sub(age as u64) * SAMPLE_MS
    }

    pub fn latest(&self) -> Option<Sample> {
        self.at((self.head + SECONDS - 1) % SECONDS)
    }

    pub fn now(&self, window: GraphWindow) -> Option<Sample> {
        if window.fast() { self.live } else { self.latest() }
    }

    pub fn max(&self, window: GraphWindow) -> Option<Sample> {
        self.recent(window).flatten().reduce(peaks)
    }
}

fn peaks(a: Sample, b: Sample) -> Sample {
    Sample { mv: a.mv.max(b.mv), ma: a.ma.max(b.ma), mw: a.mw.max(b.mw) }
}

// Keep the meter task's history within its original allocation.
const _: () = assert!(core::mem::size_of::<History>() <= 7272);

#[cfg(test)]
mod tests {
    use super::*;
    use GraphWindow::*;

    fn point(n: u16) -> Sample {
        Sample { mv: n, ma: n, mw: u32::from(n) * 2 }
    }

    #[test]
    fn fast_windows_keep_raw_peaks_before_averaging() {
        let mut h = History::default();
        let spike = Sample { mv: 48_000, ma: 5_000, mw: 240_000 };
        let base = Sample { mv: 50_000, ma: 100, mw: 5_000 };
        h.sample(0, Some(spike));
        h.sample(100, Some(base));
        assert_eq!(h.now(Sec10), Some(base));
        let high = Sample { mv: base.mv, ..spike };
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
        assert!(h.recent(Sec10).skip(46).eq([Some(point(399)), None, None, Some(point(0))]));
    }

    #[test]
    fn plot_clock_uses_capture_time_even_when_starting_between_blocks() {
        let mut h = History::default();
        for ms in [17125, 18214, 46200, 47045] {
            h.sample(ms, Some(point(1)));
        }
        assert_eq!(h.newest_ms(Sec10), 47000);
        assert_eq!(h.newest_ms(Min1), 47000);
        assert_eq!(h.newest_ms(Hour1), 18000);
        h.sample(48860, Some(point(2)));
        assert_eq!(h.newest_ms(Sec30), 48800);
        assert_eq!(h.newest_ms(Min2), 48000);
        assert_eq!(h.newest_ms(Hour1), 48000);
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
    fn long_windows_keep_independent_peaks_and_expire_in_block_order() {
        let mut h = History::default();
        let base = point(2);
        for n in 0..7200 {
            let mut s = base;
            if n == 4 { s.mv = 21_000; }
            if n == 8 { s.ma = 5000; }
            if n == 18 { s.mw = 89_000; }
            if n == 4000 { s.mw = 30_000; }
            if n == 6000 { s.mw = 18_000; }
            h.sample(n * 1000, Some(s));
        }
        h.sample(7_200_000, Some(point(33)));
        let first = Sample { mv: 21_000, ma: 5_000, mw: 89_000 };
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
    fn gaps_zero_reset_and_partial_buckets() {
        let mut h = History::default();
        h.sample(0, Some(point(0)));
        h.sample(31_000, Some(point(1)));
        assert_eq!(h.recent(Hour2).nth(238), Some(Some(point(0))));
        assert_eq!(h.latest(), None);
        h.sample(32_000, None);
        assert_eq!(h.recent(Hour2).last(), Some(Some(point(1))));
        h.sample(10_000_000, None);
        for w in GraphWindow::ALL {
            assert_eq!(h.recent(w).count(), w.points());
            assert!(h.recent(w).all(|s| s.is_none()));
        }
        assert_eq!(History::default().max(Hour2), None);
    }
}
