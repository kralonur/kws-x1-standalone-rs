//! Volatile instruments. No new flash records or control over the USB output.
use crate::power_history::{GraphTrace, GraphWindow, History, Sample};
pub const SLOTS: usize = 16;
pub const NAMES: [&str; 5] = [
    "End below",
    "Low for",
    "Pause timer",
    "Power over",
    "Dim after",
];
pub const LIMITS: [u16; 7] = [0, 10, 20, 30, 50, 100, 200];
pub const DELAYS: [u16; 5] = [15, 30, 60, 120, 300];
pub const POWER: [u16; 9] = [1, 2, 5, 10, 15, 20, 30, 45, 65];
pub const DIM: [u16; 6] = [0, 30, 60, 120, 300, 600];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub end: u16,
    pub delay: u16,
    pub pause: bool,
    pub watts: u16,
    pub dim: u16,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            end: 30,
            delay: 60,
            pause: false,
            watts: 5,
            dim: 120,
        }
    }
}
pub fn cycle<T: Eq + Copy>(items: &[T], value: T, right: bool) -> T {
    let i = items.iter().position(|v| *v == value).unwrap_or_default();
    items[(i + if right { 1 } else { items.len() - 1 }) % items.len()]
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Dips,
    Session,
    Energy,
    Events,
    Settings,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub config: Config,
    pub panel: Panel,
    pub edit: u8,
    /// Number of the selected event; 0 follows the newest.
    pub event: u32,
    pub reset: u8,
}
/// What EVENTS can pick and open. The meter task publishes it for the buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// The newest event's number, and how many events are kept.
    pub newest: u32,
    pub count: u8,
    /// The selection that `trace` and `point` belong to.
    pub event: u32,
    pub trace: GraphTrace,
    /// The AUTO point containing the event, while the history still has it.
    pub point: Option<u16>,
}
impl Target {
    pub const NONE: Self = Self {
        newest: 0,
        count: 0,
        event: 0,
        trace: GraphTrace::Power,
        point: None,
    };
}
impl Controls {
    pub fn step(&mut self, right: bool, events: Target) {
        if self.edit == 0 {
            use Panel::*;
            self.panel = cycle(
                &[Dips, Session, Energy, Events, Settings],
                self.panel,
                right,
            );
            self.event = 0;
        } else if self.panel == Panel::Events {
            let oldest = events.newest - u32::from(events.count.saturating_sub(1));
            let from = if self.event == 0 {
                events.newest
            } else {
                self.event
            };
            self.event = if right {
                from.saturating_add(1)
            } else {
                from.saturating_sub(1)
            }
            .clamp(oldest, events.newest);
        } else {
            let c = &mut self.config;
            match self.edit {
                1 => c.end = cycle(&LIMITS, c.end, right),
                2 => c.delay = cycle(&DELAYS, c.delay, right),
                3 => c.pause = !c.pause,
                4 => c.watts = cycle(&POWER, c.watts, right),
                5 => c.dim = cycle(&DIM, c.dim, right),
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Dip,
    Peak,
    Voltage,
    Done,
    Resume,
}
impl Kind {
    pub fn trace(self) -> GraphTrace {
        match self {
            Self::Dip | Self::Voltage => GraphTrace::Voltage,
            _ => GraphTrace::Current,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub ms: u64,
    pub kind: Kind,
    pub value: u16,
    pub before: u16,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Session {
    log: [Event; SLOTS],
    pub count: u8,
    /// Events ever recorded, which is also the newest one's number.
    added: u32,
    last: Option<(u64, Sample)>,
    pub started: u64,
    pub measured: u64,
    pub active: u64,
    pub above: u64,
    pub compared: u64,
    pub total: u64,
    pub interval: [u64; 4],
    pub interval_no: u32,
    cfg: Config,
    high: u64,
    pub low: u64,
    pub armed: bool,
    pub done: bool,
    pub since: u64,
    base: u16,
    candidate: u16,
    stable: u64,
    peak: u16,
    peak_at: u64,
    dipping: bool,
    pub frames: u16,
    pub fps: u16,
    frame_ms: u64,
}
impl Session {
    pub fn event(&self, offset: u8) -> Option<Event> {
        (offset < self.count).then(|| self.log[offset as usize])
    }
    /// Offset of event `number` from the newest, so later events cannot
    /// replace the one on screen. 0 is the newest; a dropped event gives the
    /// oldest one kept.
    pub fn position(&self, number: u32) -> Option<u8> {
        let oldest = self.count.checked_sub(1)?;
        Some(match number {
            0 => 0,
            _ => (self.added.saturating_sub(number)).min(oldest.into()) as u8,
        })
    }
    fn add(&mut self, ms: u64, kind: Kind, value: u16, before: u16) {
        self.log.rotate_right(1);
        self.log[0] = Event {
            ms,
            kind,
            value,
            before,
        };
        self.count = (self.count + 1).min(SLOTS as u8);
        self.added += 1;
    }
    pub fn avg_mw(&self) -> u32 {
        self.total.checked_div(self.measured).unwrap_or(0) as u32
    }
    pub fn frame(&mut self, ms: u64) {
        self.frames = self.frames.saturating_add(1);
        let dt = ms.saturating_sub(self.frame_ms);
        if dt >= 1000 {
            self.fps = ((u64::from(self.frames) * 1000 + dt / 2) / dt) as u16;
            self.frames = 0;
            self.frame_ms = ms;
        }
    }
    fn reset_end(&mut self) {
        self.high = 0;
        self.low = 0;
        self.armed = false;
        self.done = false;
    }
    pub fn sample(&mut self, ms: u64, s: Option<Sample>, cfg: Config, dip: bool) {
        if self.cfg.end != cfg.end || self.cfg.delay != cfg.delay {
            self.reset_end();
        }
        if self.cfg.watts != cfg.watts {
            self.above = 0;
            self.compared = 0;
        }
        self.cfg = cfg;
        let old = self.last;
        self.last = s.map(|r| (ms, r));
        let Some(r) = s else {
            self.low = 0;
            self.high = 0;
            self.stable = 0;
            return;
        };
        if self.started == 0 {
            self.started = ms.max(1);
        }
        let start = ms.saturating_sub(self.started);
        let interval = (start / 60000) as u32;
        if interval != self.interval_no {
            for _ in 0..interval.saturating_sub(self.interval_no).min(4) {
                self.interval.rotate_right(1);
                self.interval[0] = 0;
            }
            self.interval_no = interval;
        }
        // Do not integrate across gaps or infer charge completion during them.
        let Some((dt, p)) = old.and_then(|(t, p)| {
            ms.checked_sub(t)
                .filter(|dt| *dt > 0 && *dt <= 500)
                .map(|d| (d, p))
        }) else {
            self.low = 0;
            self.high = 0;
            self.stable = 0;
            self.candidate = r.mv;
            return;
        };
        let mw = (u64::from(r.mw) + u64::from(p.mw)) / 2;
        self.total += mw * dt;
        self.measured += dt;
        self.compared += dt;
        if mw > u64::from(cfg.watts) * 1000 {
            self.above += dt;
        }
        let current = dt.min(start % 60000);
        self.interval[0] += mw * current;
        self.interval[1] += mw * (dt - current);
        let cutoff = cfg.end.max(1);
        if r.ma >= cutoff && p.ma >= cutoff {
            self.active += dt;
        }
        // One record per dip, moved to its lowest reading so far.
        if dip && !self.dipping {
            self.add(ms, Kind::Dip, r.mv, p.mv);
        } else if dip
            && let Some(event) = self.log.iter_mut().find(|e| e.kind == Kind::Dip)
            && r.mv < event.value
        {
            event.value = r.mv;
            event.ms = ms;
        }
        self.dipping = dip;
        // A step must persist for 300 ms. Transient dips are recorded separately.
        if r.mv.abs_diff(self.candidate) > 250 {
            self.candidate = r.mv;
            self.stable = 0;
        } else {
            self.stable += dt;
        }
        if self.stable >= 300 && (self.base == 0 || self.base.abs_diff(r.mv) >= 750) {
            if self.base != 0 {
                self.add(ms, Kind::Voltage, r.mv, self.base);
            }
            self.base = r.mv;
        }
        // Coalesce the rising part of a surge into one record.
        if r.ma >= p.ma.saturating_add(100)
            && r.ma > 100
            && (self.peak_at == 0 || ms.saturating_sub(self.peak_at) > 1500)
        {
            self.peak_at = ms;
            self.peak = r.ma;
            self.add(ms, Kind::Peak, r.ma, p.ma);
        } else if self.peak_at != 0 && ms.saturating_sub(self.peak_at) <= 1500 && r.ma > self.peak {
            self.peak = r.ma;
            if let Some(event) = self.log.iter_mut().find(|e| e.kind == Kind::Peak) {
                event.value = r.ma;
                event.ms = ms;
            }
        }
        if cfg.end == 0 {
            return;
        }
        let high = cfg.end + 10.max(cfg.end / 4);
        if r.ma >= high && p.ma >= high {
            self.high += dt;
            if self.high >= 5000 {
                if self.done {
                    self.add(ms, Kind::Resume, r.ma, 0);
                }
                self.armed = true;
                self.done = false;
            }
        } else {
            self.high = 0;
        }
        if self.armed && !self.done && r.ma < cfg.end && p.ma < cfg.end {
            self.low += dt;
            if self.low >= u64::from(cfg.delay) * 1000 {
                self.done = true;
                self.since = ms;
                self.armed = false;
                self.add(ms, Kind::Done, r.ma, cfg.end);
            }
        } else {
            self.low = 0;
        }
    }
    /// The selected event's trace and containing AUTO bucket. An event outside
    /// the history has no point, never a fake one.
    pub fn target(&self, number: u32, h: &History) -> Target {
        let mut target = Target {
            newest: self.added,
            count: self.count,
            event: number,
            ..Target::NONE
        };
        let Some(e) = self.position(number).and_then(|at| self.event(at)) else {
            return target;
        };
        target.trace = e.kind.trace();
        let now = h.newest_ms(GraphWindow::Auto);
        let span = h.auto_span();
        let age = now.saturating_sub(e.ms);
        if age > u64::from(span.width_ms) || e.ms < h.first_timestamp() {
            return target;
        }
        let phase = h.block_phase();
        let lo = span.lower_bound(age as u32, phase);
        // A timestamp labels the START of a bucket, so the first bucket at
        // least this old contains the event. Never round into the next bin,
        // or move an expired event to the oldest remaining neighbour.
        if h.reader(GraphWindow::Auto)(lo).is_some() {
            target.point = Some(lo as u16);
        }
        target
    }
}

impl Config {
    pub fn brightness(self, normal: u8, inactive: u64) -> u8 {
        if self.dim != 0 && inactive >= u64::from(self.dim) {
            0
        } else {
            normal
        }
    }
}
