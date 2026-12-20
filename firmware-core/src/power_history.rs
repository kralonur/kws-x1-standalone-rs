//! Recent readings for the overview's power graph: one averaged sample per
//! second, kept in RAM only, so it adds no flash wear and a restart clears it.

/// Retain the full resolution ring even when a longer window is selected.
pub const SECONDS: usize = GraphWindow::Min10.seconds();
/// Milliseconds per history sample.
const SAMPLE_MS: u64 = 1000;
const BLOCK: usize = 30;
const HORIZON: usize = 7200;
const BLOCKS: usize = HORIZON / BLOCK;
const SLOTS: usize = SECONDS + BLOCKS;

/// How far back the graph reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphWindow {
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
    pub const ALL: [Self; 7] = [
        Self::Min1, Self::Min2, Self::Min5, Self::Min10,
        Self::Min30, Self::Hour1, Self::Hour2,
    ];

    pub const fn seconds(self) -> usize {
        match self {
            Self::Min1 => 60,
            Self::Min2 => 120,
            Self::Min5 => 300,
            Self::Min10 => 600,
            Self::Min30 => 1800,
            Self::Hour1 => 3600,
            Self::Hour2 => HORIZON,
        }
    }

    pub const fn points(self) -> usize {
        let seconds = self.seconds();
        if seconds > SECONDS { seconds / BLOCK } else { seconds }
    }

    pub const fn label(self) -> &'static str {
        match self {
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
    // Two synchronized rings in the old RAM budget. Validity is stored
    // separately so zero and every other measurement remain representable.
    samples: [Sample; SLOTS],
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
            samples: [Sample::default(); SLOTS],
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

    fn at(&self, slot: usize) -> Option<Sample> {
        (self.valid[slot / 8] & (1 << (slot % 8)) != 0).then_some(self.samples[slot])
    }

    fn put(&mut self, slot: usize, sample: Option<Sample>) {
        let byte = &mut self.valid[slot / 8];
        let mask = 1 << (slot % 8);
        if let Some(value) = sample {
            self.samples[slot] = value;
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

    /// One-second averages or 30-second independent maxima, oldest first.
    pub fn recent(&self, window: GraphWindow) -> impl Iterator<Item = Option<Sample>> + '_ {
        let (base, end, len) = if window.seconds() > SECONDS {
            (SECONDS, self.head.div_ceil(BLOCK), BLOCKS)
        } else {
            (0, self.head % SECONDS, SECONDS)
        };
        let count = window.points();
        let start = end + len - count;
        (start..start + count).map(move |i| self.at(base + i % len))
    }

    pub fn latest(&self) -> Option<Sample> {
        self.at((self.head + SECONDS - 1) % SECONDS)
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
    fn short_windows_keep_every_second_after_two_wraps() {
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
