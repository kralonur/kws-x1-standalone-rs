//! Page snapshots: the meter task's request, the page drawn next, and the
//! result shown on screen. Linked into the upper code
//! region; only the meter task calls it, after the upper check.
use super::{END, FULL, START, bytes, commit, flash, format, free_sectors};
use crate::{I2C3, render::Canvas, render::Frame, ui};
use firmware_core::buttons::{Page, View};
use firmware_core::snapshot::{self, Snapshot};

/// The firmware version and the commit it was built from (`+` when built
/// with uncommitted changes), so the PC tool can redraw with that commit's
/// page code. `--exclude=*` keeps tags out, so `git describe` gives the hash.
const BUILD: &str = git_version::git_version!(
    args = ["--always", "--abbrev=12", "--exclude=*", "--dirty=+"],
    prefix = concat!(env!("CARGO_PKG_VERSION"), " "),
    fallback = env!("CARGO_PKG_VERSION")
);

/// How long a snapshot result shows, in whole seconds of uptime. Chosen.
const TOAST_S: u32 = 2;

pub struct Snapshots {
    /// Held in the meter task's future, so the buffer stays off the stack.
    buffer: Snapshot,
    pending: bool,
    started: bool,
    toast: Option<(&'static str, u32)>,
}

impl Snapshots {
    pub const fn new() -> Self {
        Self {
            buffer: Snapshot::EMPTY,
            pending: false,
            started: false,
            toast: None,
        }
    }

    /// Save the next detail page drawn.
    pub fn request(&mut self) {
        self.pending = true;
    }

    /// The buffer to record the frame `page` draws next, if a snapshot is
    /// pending.
    #[inline(never)]
    pub fn begin(&mut self, page: Page, passthrough: bool, uptime_s: u32) -> Option<&mut Snapshot> {
        if !core::mem::take(&mut self.pending) {
            return None;
        }
        let (detail, top, scrolling) = match page.view() {
            View::Detail {
                page,
                top,
                scrolling,
            } => (page as u8, top, scrolling),
            _ => (snapshot::NOT_DETAIL, 0, false),
        };
        self.started = true;
        let flags = (u8::from(passthrough) * snapshot::PASSTHROUGH)
            | (u8::from(scrolling) * snapshot::SCROLLING)
            | ((page.level() as u8) << snapshot::LEVEL_SHIFT);
        self.buffer.start(detail, flags, top, uptime_s, BUILD);
        Some(&mut self.buffer)
    }

    /// Write a begun snapshot, then draw any result over `frame`. While I2C3
    /// is busy the write waits for a later frame.
    #[inline(never)]
    pub fn finish(&mut self, frame: &mut Frame, uptime_s: u32) {
        if self.started
            && let Ok(_bus) = I2C3.try_lock()
        {
            self.started = false;
            self.toast = Some((save(&self.buffer), uptime_s));
        }
        match self.toast {
            Some((message, at)) if uptime_s.wrapping_sub(at) < TOAST_S => {
                ui::logger::draw_toast(&mut Canvas(frame, None), message);
            }
            _ => self.toast = None,
        }
    }
}

/// Save `snapshot` as XSN1 chunks after the latest ones, taking a new sector
/// only while another stays free for recording. The caller holds I2C3, as
/// every logger write does. Returns the message to show.
fn save(snapshot: &Snapshot) -> &'static str {
    let snapshot_sectors = || {
        (START..END)
            .step_by(flash::SECTOR)
            .filter(|&b| format::snapshots(bytes(b)))
    };
    let mut tail = snapshot_sectors()
        .max_by_key(|&b| flash::read(b + 8))
        .and_then(|b| format::snapshot_tail(bytes(b)).map(|end| (b, end)));
    for (index, raw) in snapshot.chunks(format::PD_BLOCK).enumerate() {
        let mut block = [0; format::PD_BLOCK_WORDS];
        let Some(len) = format::seal_snapshot(raw, index as u32, &mut block) else {
            return "LOGGER COMPRESS FAILED";
        };
        let (base, end) = match tail {
            Some((base, end)) if end + 4 * len <= format::SECTOR => (base, end),
            _ => {
                let mut free = free_sectors();
                let (Some(base), Some(_)) = (free.next(), free.next()) else {
                    return FULL;
                };
                let header = format::snapshot_header(snapshot_sectors().count() as u32);
                if !commit(base, base, &header) {
                    return "LOGGER WRITE FAILED";
                }
                (base, format::HEADER)
            }
        };
        if !commit(base, base + end, &block[..len]) {
            return "LOGGER WRITE FAILED";
        }
        tail = Some((base, end + 4 * len));
    }
    "SNAPSHOT SAVED"
}
