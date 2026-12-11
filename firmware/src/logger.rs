//! The meter task owns the journal; the passive sniffer only queues receive events.
use crate::{
    I2C3, Orientation, bus::read_meter_locked, flash, framebuffer, ina226, panel, read_meter,
    render, ui,
};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use embassy_hc32::gpio::{self, Port};
use embassy_time::Timer;
use firmware_core::charging_log as format;
use firmware_core::selective_log;
use render::{Canvas, Frame};

mod snapshot;
pub use snapshot::Snapshots;
// Six reserved erase sectors starting at the logger build's upper end.
const START: usize = firmware_image::LOGGER_UPPER_END as usize;
const END: usize = START + format::SECTORS * flash::SECTOR;
const _: () = assert!(flash::SECTOR == format::SECTOR);
// Plausible PC VBUS window in millivolts, matching the export guard.
const PC_VBUS_MV: core::ops::RangeInclusive<u32> = 4400..=5500;
// Queue capacity and per-meter-pass drain bound for asynchronous PD RX.
const QUEUE_CAPACITY: usize = 32;
const DRAIN_LIMIT: usize = 4;
// PD tags use the top 24 bits for the packet ID.
const MAX_EVENT_ID: u32 = 0x00ff_ffff;
const FULL: &str = "LOGGER FULL - EXPORT";
const SESSION_LIMIT: &str = "LOGGER SESSION LIMIT";
const PD_FULL: &str = "PD FULL - VI RECORDING";
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
/// PD asks the meter to finish its journal before attempting a planned reset.
pub static FLUSH_FOR_RESTART: Signal<CriticalSectionRawMutex, ()> = Signal::new();
pub static RESTART_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

#[inline(never)]
pub async fn prepare_restart() {
    FLUSH_FOR_RESTART.signal(());
    RESTART_READY.wait().await;
}
static RECORDING: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU32 = AtomicU32::new(0);
struct Event {
    at: u64,
    words: [u32; format::PACKET_WORDS],
    count: usize,
    kind: u32,
}
static EVENTS: Channel<CriticalSectionRawMutex, Event, QUEUE_CAPACITY> = Channel::new();

/// Queue PD packets while the display starts, before the writer can drain them.
pub fn arm_boot_capture() {
    RECORDING.store(true, Ordering::Relaxed);
}

fn discard_pd_capture() {
    RECORDING.store(false, Ordering::Relaxed);
    EVENTS.clear();
    DROPPED.store(0, Ordering::Relaxed);
}

/// Called only by the passive sniffer: copy checked RX bytes, never wait or write flash.
#[inline(never)]
pub fn pd_packet(bytes: &[u8]) {
    if !RECORDING.load(Ordering::Relaxed) {
        return;
    }
    let Some((&token, rest)) = bytes.split_first() else {
        return;
    };
    let Some((header, objects)) = rest.split_first_chunk::<2>() else {
        return;
    };
    let header = u16::from_le_bytes(*header);
    let count = usize::from((header >> 12) & 7);
    let Some(objects) = objects.get(..count * size_of::<u32>()) else {
        return;
    };
    let mut words = [0; format::PACKET_WORDS];
    words[0] = u32::from(header) | (u32::from(token >> 5) << format::PD_SOP_SHIFT);
    for (word, object) in words[1..].iter_mut().zip(objects.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*object);
    }
    enqueue(Event {
        at: embassy_time::Instant::now().as_millis(),
        words,
        count: count + 1,
        kind: 0,
    });
}
#[inline(never)]
pub fn pd_stopped() {
    if RECORDING.load(Ordering::Relaxed) {
        enqueue(Event {
            at: embassy_time::Instant::now().as_millis(),
            words: [1; format::PACKET_WORDS],
            count: 1,
            kind: format::PD_STOP_KIND,
        });
    }
}
fn enqueue(event: Event) {
    if EVENTS.try_send(event).is_err() {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct Writer {
    window: selective_log::Window,
    last_summary: Option<selective_log::Summary>,
    active: bool,
    stopping: bool,
    full: bool,
    pd_full: bool,
    pd_base: usize,
    pd_end: usize,
    pd: format::PdBlock,
    event_id: u32,
    vi_pending: bool,
    start: u64,
    session: u32,
    segment: u32,
    base: usize,
    index: usize,
    message: &'static str,
}
impl Writer {
    pub fn new() -> Self {
        Self {
            window: Default::default(),
            last_summary: None,
            active: false,
            stopping: false,
            full: false,
            pd_full: false,
            pd_base: 0,
            pd_end: 0,
            pd: format::PdBlock::new(0),
            event_id: 0,
            vi_pending: false,
            start: 0,
            session: 0,
            segment: 0,
            base: 0,
            index: 0,
            message: ready_message(),
        }
    }
    pub fn message(&self) -> &'static str {
        self.message
    }
    pub fn badge(&self, enabled: bool) -> Option<&'static str> {
        if self.active {
            Some(if self.pd_full { "REC V/I" } else { "REC" })
        } else {
            (enabled && self.full).then_some("LOG FULL")
        }
    }
    pub fn start(&mut self, now: u64) {
        let vi = tail();
        // Give VI first claim on a free sector if it has no reusable tail.
        let mut free = free_sectors();
        if vi.is_none() && free.next().is_none() {
            self.fail_full(FULL);
            return;
        }
        let pd = pd_tail();
        let latest = latest_session();
        if latest >= format::MAX_SESSIONS {
            self.fail_full(SESSION_LIMIT);
            return;
        }
        // On an auto-resumed boot the queue can already hold early packets.
        let session = latest + 1;
        self.full = false;
        self.stopping = false;
        self.pd_full = pd.is_none() && free.next().is_none();
        (self.pd_base, self.pd_end) = pd.unwrap_or((0, 0));
        self.pd = format::PdBlock::new(session);
        self.event_id = 0;
        self.session = session;
        self.segment = 0;
        (self.base, self.index) = vi.unwrap_or((0, 0));
        self.vi_pending = vi.is_some();
        self.start = now;
        {
            self.window = Default::default();
            self.last_summary = None;
        }
        self.record();
    }
    fn record(&mut self) {
        self.active = true;
        self.message = if self.pd_full { PD_FULL } else { "RECORDING" };
        if self.pd_full {
            discard_pd_capture();
        } else {
            RECORDING.store(true, Ordering::Relaxed);
        }
    }

    pub async fn flush(&mut self, now: u64, restart: bool) {
        if !self.active {
            return;
        }
        RECORDING.store(false, Ordering::Relaxed);
        self.stopping = true;
        if restart {
            // Keep the final partial window even when the readings were quiet.
            self.last_summary = None;
        }
        while self.active {
            self.sample(now, None).await;
        }
        // A failed restart must not stop an otherwise healthy recording.
        // A failed flush leaves `stopping` set.
        if restart && !self.stopping {
            self.record();
        }
    }

    pub async fn clear(&mut self, enabled: bool, passthrough_boot: bool) {
        self.message = if enabled {
            "STOP RECORDING FIRST"
        } else if !passthrough_boot {
            "RESTART IN OFF/PASS AT 5V"
        } else {
            clear_owned().await
        };
    }

    pub fn system_lines(&self) -> ui::Lines {
        let mut lines = [[b' '; 24]; 8];
        render::put(&mut lines[0], b"CHARGING LOGS");
        render::put(
            &mut lines[1],
            if self.active {
                b"RECORDING"
            } else {
                b"NOT RECORDING"
            },
        );
        render::put(&mut lines[2], b"SESSIONS: 00/00");
        render::decimal(&mut lines[2], 10, 2, latest_session());
        render::decimal(&mut lines[2], 13, 2, format::MAX_SESSIONS);
        let free = free_sectors().count();
        render::put(&mut lines[3], b"FREE SECTORS: 0/0");
        render::decimal(&mut lines[3], 14, 1, free as u32);
        render::decimal(&mut lines[3], 16, 1, format::SECTORS as u32);
        // A new session may reuse partially filled sectors. Give VI first
        // claim on an unused sector, just as when starting.
        let vi_tail = tail().is_some();
        if !vi_tail && free == 0 {
            render::put(&mut lines[4], b"VOLT/CURRENT FULL");
        }
        if if self.active {
            self.pd_full
        } else {
            free <= usize::from(!vi_tail) && pd_tail().is_none()
        } {
            render::put(&mut lines[5], b"PD STORAGE FULL");
        }
        if sectors().into_iter().any(format::legacy) {
            render::put(&mut lines[6], b"OLD LOG FORMAT - CLEAR");
        }
        lines
    }

    pub async fn sample(&mut self, now: u64, reading: Option<(u32, i32)>) {
        if !self.active {
            return;
        }
        // Bound each drain so the meter and PD tasks continue making progress.
        for _ in 0..DRAIN_LIMIT {
            let Ok(event) = EVENTS.try_receive() else {
                break;
            };
            let Ok(elapsed) = u32::try_from(event.at.saturating_sub(self.start)) else {
                self.fail("LOGGER TIME LIMIT");
                return;
            };
            if elapsed == u32::MAX {
                self.fail("LOGGER TIME LIMIT");
                return;
            }
            if self.event_id == MAX_EVENT_ID {
                self.fail("LOGGER EVENT LIMIT");
                return;
            }
            self.event_id += 1;
            // Assign IDs before suppression to preserve the journal numbering.
            // Only complete checked PD packets use kind 0.
            if event.kind == 0 && selective_log::routine(&event.words[..event.count]) {
                continue;
            }
            let bus = I2C3.lock().await;
            let tag = (self.event_id << format::PD_PACKET_ID_SHIFT) | event.kind;
            if !self.push_pd(elapsed, tag, &event.words[..event.count]) {
                return;
            }
            drop(bus);
            embassy_time::Timer::after_millis(1).await;
        }
        let _bus = I2C3.lock().await;
        let dropped = DROPPED.swap(0, Ordering::Relaxed);
        let Ok(elapsed) = u32::try_from(now - self.start) else {
            self.fail("LOGGER TIME LIMIT");
            return;
        };
        if elapsed == u32::MAX {
            self.fail("LOGGER TIME LIMIT");
            return;
        }
        if dropped != 0 && !self.push_pd(elapsed, format::PD_DROP_TAG, &[dropped]) {
            return;
        }
        if self.stopping {
            if !EVENTS.is_empty() || !self.seal_pd() {
                return;
            }
            if let Some(summary) = self.window.finish()
                && !self.save_summary(summary)
            {
                return;
            }
            self.active = false;
            self.stopping = false;
            self.message = if self.pd_full {
                "VI STOPPED - PD FULL"
            } else {
                "RECORDING STOPPED"
            };
            return;
        }
        {
            let reading = match reading {
                Some((mv, ma)) => {
                    let (Ok(mv), Ok(ma)) = (u16::try_from(mv), i16::try_from(ma)) else {
                        self.fail("LOGGER READING RANGE");
                        return;
                    };
                    Some((mv, ma))
                }
                None => None,
            };
            if let Some(summary) = self.window.observe(elapsed, reading) {
                self.save_summary(summary);
            }
        }
    }
    /// Buffer one PD packet, first writing the block if it is full.
    fn push_pd(&mut self, at: u32, tag: u32, words: &[u32]) -> bool {
        if self.pd_full || self.pd.push(at, tag, words) {
            return true;
        }
        if !self.seal_pd() {
            return false;
        }
        // An empty block holds any single packet.
        self.pd_full || self.pd.push(at, tag, words)
    }
    /// Compress and write the buffered PD block, if any. Returns false only
    /// when the logger failed; running out of PD space stops PD capture.
    fn seal_pd(&mut self) -> bool {
        if self.pd_full || self.pd.is_empty() {
            return true;
        }
        let mut block = [0; format::PD_BLOCK_WORDS];
        let Some(len) = self.pd.seal(&mut block) else {
            self.fail("LOGGER COMPRESS FAILED");
            return false;
        };
        if self.pd_base == 0 || self.pd_end + 4 * len > format::SECTOR {
            // Take a new sector without taking the last free one from VI if
            // it has no writable tail.
            let vi_needs_sector = self.base == 0 || self.index == format::SAMPLES;
            let Some(free) = free_sectors().nth(usize::from(vi_needs_sector)) else {
                discard_pd_capture();
                self.pd_full = true;
                self.message = PD_FULL;
                return true;
            };
            let header = format::header(self.session, self.segment, true);
            if !commit(free, free, &header) {
                self.fail("LOGGER WRITE FAILED");
                return false;
            }
            self.segment += 1;
            (self.pd_base, self.pd_end) = (free, format::HEADER);
        }
        if !commit(self.pd_base, self.pd_base + self.pd_end, &block[..len]) {
            self.fail("LOGGER WRITE FAILED");
            return false;
        }
        self.pd_end += 4 * len;
        self.pd = format::PdBlock::new(self.session);
        true
    }
    fn save_summary(&mut self, s: selective_log::Summary) -> bool {
        if s.keep(self.last_summary) {
            if !self.append(format::extrema_record(
                s.at, s.avg_mv, s.avg_ma, s.min_mv, s.peak_ma,
            )) {
                return false;
            }
            self.last_summary = Some(s);
        }
        true
    }
    fn append(&mut self, words: [u32; 4]) -> bool {
        let (mut base, mut index) = (self.base, self.index);
        if self.vi_pending {
            if !commit(
                base,
                base + format::HEADER + index * format::RECORD,
                &format::session_marker(self.session),
            ) {
                self.fail("LOGGER WRITE FAILED");
                return false;
            }
            index += 1;
            self.vi_pending = false;
        }
        if base == 0 || index == format::SAMPLES {
            let Some(free) = free_sectors().next() else {
                self.fail_full(FULL);
                return false;
            };
            base = free;
            let h = format::header(self.session, self.segment, false);
            if !commit(base, base, &h) {
                self.fail("LOGGER WRITE FAILED");
                return false;
            }
            index = 0;
            self.segment += 1;
        }
        if !commit(base, base + format::HEADER + index * format::RECORD, &words) {
            self.fail("LOGGER WRITE FAILED");
            return false;
        }
        self.base = base;
        self.index = index + 1;
        true
    }
    fn fail_full(&mut self, message: &'static str) {
        self.full = true;
        self.fail(message);
    }
    fn fail(&mut self, message: &'static str) {
        discard_pd_capture();
        self.active = false;
        self.message = message;
    }
}
fn free_sectors() -> impl Iterator<Item = usize> {
    (START..END)
        .step_by(flash::SECTOR)
        .filter(|&base| format::sector_free(sectors(), (base - START) / flash::SECTOR))
}
/// The latest sector of each stream is the only append candidate. A torn tail
/// seals that sector; a later header starts a fresh segment without overwriting it.
fn latest(stream: format::Stream) -> Option<usize> {
    (START..END)
        .step_by(flash::SECTOR)
        .filter(|&b| format::stream(bytes(b)) == Some(stream))
        .max_by_key(|&b| {
            (
                format::latest_session(bytes(b)),
                flash::read(b + 4),
                flash::read(b + 8),
                b,
            )
        })
}
fn tail() -> Option<(usize, usize)> {
    let base = latest(format::Stream::Extrema)?;
    format::reusable_tail(bytes(base)).map(|index| (base, index))
}
fn pd_tail() -> Option<(usize, usize)> {
    let base = latest(format::Stream::Pd)?;
    format::pd_tail(bytes(base)).map(|end| (base, end))
}
fn latest_session() -> u32 {
    (START..END)
        .step_by(flash::SECTOR)
        .map(|b| format::latest_session(bytes(b)))
        .max()
        .unwrap_or(0)
}
fn ready_message() -> &'static str {
    if latest_session() >= format::MAX_SESSIONS {
        SESSION_LIMIT
    } else if tail().is_some() || free_sectors().next().is_some() {
        "READY"
    } else {
        FULL
    }
}
/// Program `words` with the last (checksum) word as a separate final write.
fn commit(base: usize, at: usize, words: &[u32]) -> bool {
    // No erase during logging.
    let Some((checksum, body)) = words.split_last() else {
        return false;
    };
    (START..END).contains(&base)
        && flash::program_blank(base, at, body)
        && flash::program_blank(
            base,
            at + size_of_val(body),
            core::slice::from_ref(checksum),
        )
}
fn bytes(base: usize) -> &'static [u8] {
    // SAFETY: only called for the six fixed sectors. Callers finish
    // reading before a write; export boot starts no writer tasks.
    unsafe { core::slice::from_raw_parts(base as *const u8, flash::SECTOR) }
}
fn sectors() -> [&'static [u8]; format::SECTORS] {
    core::array::from_fn(|i| bytes(START + i * flash::SECTOR))
}

/// The export boot never spawns a Writer, so this snapshot stays immutable.
pub fn export_disk() -> format::Disk<'static> {
    format::Disk::new(sectors())
}

fn slider_off() -> bool {
    gpio::read_port(Port::C) & (1 << crate::MODE_SLIDER_PIN) != 0
}

fn pc_voltage(raw: Option<u16>) -> bool {
    raw.map(ina226::bus_millivolts)
        .is_some_and(|mv| PC_VBUS_MV.contains(&mv))
}

pub async fn check_export() -> Result<(), &'static str> {
    let voltage = read_meter(ina226::BUS_VOLTAGE).await;
    if !slider_off() {
        return Err("Turn slider OFF and reconnect");
    }
    if !pc_voltage(voltage) {
        return Err("Use a 5 V USB port on your PC");
    }
    Ok(())
}

pub async fn boot_notice(title: &str, detail: &str) -> bool {
    let fb = framebuffer();
    // SAFETY: no meter task is running and the prior flush has completed.
    unsafe {
        let frame = &mut *fb.cast::<Frame>();
        render::clear(frame);
        ui::logger::draw_boot_notice(&mut Canvas(frame, None), title, detail);
        panel::flush(fb, Orientation::Normal).await
    }
}

fn clear_plan() -> ([bool; format::SECTORS], bool) {
    let snapshot = sectors();
    let mask = format::clear_mask(snapshot);
    let kept = mask
        .iter()
        .enumerate()
        .any(|(i, &owned)| !owned && !format::sector_free(snapshot, i));
    (mask, kept)
}

#[inline(never)]
async fn clear_owned() -> &'static str {
    let (mask, kept) = clear_plan();
    for (i, owned) in mask.into_iter().enumerate() {
        if !owned {
            continue;
        }
        let mut bus = I2C3.lock().await;
        if !pc_voltage(read_meter_locked(&mut bus, ina226::BUS_VOLTAGE).await) || !slider_off() {
            return "CLEAR NEEDS OFF/PASS AT 5V";
        }
        let base = START + i * flash::SECTOR;
        let erase = core::hint::black_box(flash::erase_sector as unsafe extern "C" fn(u32) -> u32);
        // SAFETY: the idle journal and panel are owned by this task.
        // No journal slices survive clear_plan, and I2C is idle and locked.
        // The erase runs from RAM with interrupts masked, only on owned sectors.
        let errors = cortex_m::interrupt::free(|_| unsafe { erase(base as u32) });
        if errors != 0 || !flash::blank(base) {
            return "CLEAR FAILED";
        }
        drop(bus);
        // Bound the pause to one sector before letting other tasks run.
        Timer::after_millis(1).await;
    }
    if kept {
        "CLEARED - UNKNOWN KEPT"
    } else {
        "LOGS CLEARED"
    }
}
