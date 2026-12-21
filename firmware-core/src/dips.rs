//! Passive, volatile bus-voltage observations. Never bridge missing samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub reference: u32,
    pub minimum: u32,
    pub span_ms: u64,
    pub truncated: bool,
}

#[derive(Default)]
pub struct Detector {
    pub count: u32,
    pub last: Option<Event>,
    reference: Option<u32>,
    candidate: Option<(u64, u32)>,
    previous: Option<u64>,
    start: Option<u64>,
}

impl Detector {
    pub fn active(&self) -> bool {
        self.start.is_some()
    }
    pub fn reference(&self) -> Option<u32> {
        self.reference
    }
    fn disarm(&mut self) {
        if self.start.take().is_some()
            && let Some(event) = self.last.as_mut()
        {
            event.truncated = true;
        }
        self.candidate = None;
        self.reference = None;
    }

    /// Require one second within 3% of a candidate before arming.
    /// A sustained low plateau becomes a new baseline after two seconds.
    pub fn sample(&mut self, ms: u64, mv: Option<u32>) {
        if self.previous.is_some_and(|t| ms < t || ms - t > 500) {
            self.disarm();
        }
        self.previous = Some(ms);
        let Some(v) = mv.filter(|&v| v <= 65535) else {
            self.disarm();
            return;
        };
        if let Some(base) = self.reference {
            if self.start.is_none() && v * 100 <= base * 90 {
                self.count = self.count.saturating_add(1);
                self.start = Some(ms);
                self.last = Some(Event {
                    reference: base,
                    minimum: v,
                    ..Event::default()
                });
                self.candidate = None;
            }
            if let Some(start) = self.start {
                if v * 100 >= base * 95 {
                    self.start = None;
                    self.candidate = None;
                } else if let Some(event) = self.last.as_mut() {
                    event.minimum = event.minimum.min(v);
                    event.span_ms = ms - start;
                }
            }
        }
        if v < 3000 {
            self.candidate = None;
            return;
        }
        if let Some((since, level)) = self.candidate
            && v.abs_diff(level) * 100 <= level * 3
        {
            if ms - since >= if self.active() { 2000 } else { 1000 } {
                self.disarm();
                self.reference = Some(level);
            }
        } else {
            self.candidate = Some((ms, v));
        }
    }
}
