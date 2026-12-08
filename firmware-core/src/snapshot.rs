//! Page snapshots: the rows a detail list shows, saved so a PC can redraw
//! the page. The logger firmware stores them as XSN1 chunks in the charging
//! log and links this module into the upper code region.
//!
//! Format, all integers little endian: [`FORMAT`], the detail page index,
//! [`flags`](PASSTHROUGH), the top row (u16), uptime in seconds (u32), the
//! firmware version length and bytes, then one entry per non-blank row and
//! a zero byte. A row entry is its length, with [`SECTION_START`] set on a
//! section's first row, then its printable bytes without trailing spaces.

/// Snapshot format version.
pub const FORMAT: u8 = 1;
/// Raw snapshot bytes. Measured pages took up to 1.2 KB; longer lists are
/// cut and flagged [`TRUNCATED`].
pub const BYTES: usize = 2048;
/// Flag bits: passthrough header, the list was being scrolled, the header
/// level (`buttons::Level` index) at bits 2..3, and a cut list.
pub const PASSTHROUGH: u8 = 1 << 0;
pub const SCROLLING: u8 = 1 << 1;
pub const LEVEL_SHIFT: u8 = 2;
pub const TRUNCATED: u8 = 1 << 7;
/// Row entry length bit marking a section's first (title) row.
pub const SECTION_START: u8 = 0x80;
const FLAGS_AT: usize = 2;

pub struct Snapshot {
    raw: [u8; BYTES],
    len: usize,
}

impl Snapshot {
    pub const EMPTY: Self = Self {
        raw: [0; BYTES],
        len: 0,
    };

    /// Start a new snapshot, discarding the previous one.
    #[inline(never)]
    pub fn start(&mut self, page: u8, flags: u8, top: u16, uptime_s: u32, version: &str) {
        let version = &version.as_bytes()[..version.len().min(u8::MAX as usize)];
        self.len = 0;
        self.push(&[FORMAT, page, flags]);
        self.push(&top.to_le_bytes());
        self.push(&uptime_s.to_le_bytes());
        self.push(&[version.len() as u8]);
        self.push(version);
    }

    /// Append `bytes` if they fit before the end marker.
    fn push(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        if end < BYTES {
            self.raw[self.len..end].copy_from_slice(bytes);
            self.raw[end] = 0;
            self.len = end;
        } else {
            self.raw[FLAGS_AT] |= TRUNCATED;
        }
    }

    /// Add one section's rows as `ui::draw_detail` shows them.
    #[inline(never)]
    pub fn section<const W: usize>(&mut self, lines: &[[u8; W]; 8]) {
        const { assert!(W < SECTION_START as usize) };
        for (index, line) in lines.iter().enumerate() {
            let mut entry = [0; SECTION_START as usize];
            for (cell, &b) in entry[1..].iter_mut().zip(line) {
                *cell = if b.is_ascii_graphic() { b } else { b' ' };
            }
            let n = entry[1..=W].trim_ascii_end().len();
            if n == 0 || self.raw[FLAGS_AT] & TRUNCATED != 0 {
                continue;
            }
            entry[0] = n as u8 | if index == 0 { SECTION_START } else { 0 };
            self.push(&entry[..1 + n]);
        }
    }

    /// The finished snapshot in chunks of at most `chunk` bytes.
    pub fn chunks(&self, chunk: usize) -> core::slice::Chunks<'_, u8> {
        // `push` always leaves the zero end marker after the data.
        self.raw[..self.len + 1].chunks(chunk)
    }
}

/// A decoded snapshot, as [`Snapshot`] wrote it.
pub struct Saved<'a> {
    pub page: u8,
    pub flags: u8,
    pub top: u16,
    pub uptime_s: u32,
    pub version: &'a [u8],
    rows: &'a [u8],
}

impl<'a> Saved<'a> {
    /// Parse a snapshot's raw bytes, or `None` for another format.
    pub fn parse(raw: &'a [u8]) -> Option<Self> {
        let (&[format, page, flags, t0, t1, u0, u1, u2, u3, n], rest) = raw.split_first_chunk()?;
        let version = rest.get(..usize::from(n))?;
        (format == FORMAT).then_some(Self {
            page,
            flags,
            top: u16::from_le_bytes([t0, t1]),
            uptime_s: u32::from_le_bytes([u0, u1, u2, u3]),
            version,
            rows: &rest[usize::from(n)..],
        })
    }

    /// Each non-blank row: whether it starts a section, and its text.
    pub fn rows(&self) -> impl Iterator<Item = (bool, &'a [u8])> {
        let mut rest = self.rows;
        core::iter::from_fn(move || {
            let (&head, tail) = rest.split_first().filter(|(h, _)| **h != 0)?;
            let n = usize::from(head & !SECTION_START);
            let row = tail.get(..n)?;
            rest = &tail[n..];
            Some((head & SECTION_START != 0, row))
        })
    }
}
