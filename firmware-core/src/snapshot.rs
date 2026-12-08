//! Page snapshots: the text a page draws, and a detail list's rows, saved so
//! a PC can redraw the page. The logger firmware stores them as XSN1 chunks
//! in the charging log and links this module into the upper code region.
//!
//! Format, all integers little endian: [`FORMAT`], the detail page index or
//! [`NOT_DETAIL`], [`flags`](PASSTHROUGH), the top row (u16), uptime in
//! seconds (u32), the firmware version length and bytes, then entries in the
//! order drawn and a zero byte. An entry is a tag ([`ROW`], [`TITLE`] or
//! [`TEXT`]), the text length, any [`TEXT`] fields, then the text.
//! - [`ROW`], [`TITLE`]: one non-blank detail list row, without trailing
//!   spaces; a title row starts a section.
//! - [`TEXT`]: one string drawn on screen: x, y (i16 baseline), colour (RGB565
//!   u16), the font's bounding box width and height in pixels, and alignment
//!   (0 left, 1 centre, 2 right).

/// Snapshot format version.
pub const FORMAT: u8 = 2;
/// Raw snapshot bytes. Measured pages took up to 1.2 KB; longer snapshots
/// are cut and flagged [`TRUNCATED`].
pub const BYTES: usize = 2048;
/// Page byte for a screen other than the detail lists.
pub const NOT_DETAIL: u8 = u8::MAX;
/// Flag bits: passthrough header, the list was being scrolled, the header
/// level (`buttons::Level` index) at bits 2..3, and a cut snapshot.
pub const PASSTHROUGH: u8 = 1 << 0;
pub const SCROLLING: u8 = 1 << 1;
pub const LEVEL_SHIFT: u8 = 2;
pub const TRUNCATED: u8 = 1 << 7;
/// Entry tags.
pub const ROW: u8 = 1;
pub const TITLE: u8 = 2;
pub const TEXT: u8 = 3;
const FLAGS_AT: usize = 2;
/// Bytes of a [`TEXT`] entry's fields after the tag and length.
const TEXT_FIELDS: usize = 9;
/// Longest text kept per entry; screen strings are at most 40 characters.
const TEXT_MAX: usize = 64;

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

    /// Append `bytes` if they fit before the end marker; once one does not,
    /// the snapshot is cut there.
    fn push(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        if self.len > FLAGS_AT && self.raw[FLAGS_AT] & TRUNCATED != 0 {
            return;
        }
        if end < BYTES {
            self.raw[self.len..end].copy_from_slice(bytes);
            self.raw[end] = 0;
            self.len = end;
        } else {
            self.raw[FLAGS_AT] |= TRUNCATED;
        }
    }

    /// Add one section's rows as `ui::draw_detail` lists them.
    #[inline(never)]
    pub fn section<const W: usize>(&mut self, lines: &[[u8; W]; 8]) {
        for (index, line) in lines.iter().enumerate() {
            let mut entry = [0; 2 + TEXT_MAX];
            for (cell, &b) in entry[2..].iter_mut().zip(line) {
                *cell = if b.is_ascii_graphic() { b } else { b' ' };
            }
            let n = entry[2..2 + W.min(TEXT_MAX)].trim_ascii_end().len();
            if n == 0 {
                continue;
            }
            entry[0] = if index == 0 { TITLE } else { ROW };
            entry[1] = n as u8;
            self.push(&entry[..2 + n]);
        }
    }

    /// Add one string as drawn: baseline `x`, `y`, RGB565 `color`, the font's
    /// bounding box `font` (width, height) and alignment `align`.
    #[inline(never)]
    pub fn text(&mut self, x: i32, y: i32, color: u16, font: (u32, u32), align: u8, text: &str) {
        let text = &text.as_bytes()[..text.len().min(TEXT_MAX)];
        let mut entry = [0; 2 + TEXT_FIELDS + TEXT_MAX];
        entry[0] = TEXT;
        entry[1] = text.len() as u8;
        entry[2..4].copy_from_slice(&(x as i16).to_le_bytes());
        entry[4..6].copy_from_slice(&(y as i16).to_le_bytes());
        entry[6..8].copy_from_slice(&color.to_le_bytes());
        entry[8] = font.0 as u8;
        entry[9] = font.1 as u8;
        entry[10] = align;
        let end = 2 + TEXT_FIELDS + text.len();
        entry[2 + TEXT_FIELDS..end].copy_from_slice(text);
        self.push(&entry[..end]);
    }

    /// The finished snapshot in chunks of at most `chunk` bytes.
    pub fn chunks(&self, chunk: usize) -> core::slice::Chunks<'_, u8> {
        // `push` always leaves the zero end marker after the data.
        self.raw[..self.len + 1].chunks(chunk)
    }
}

/// One string drawn on screen, as [`Snapshot::text`] saved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text<'a> {
    pub x: i16,
    pub y: i16,
    pub color: u16,
    pub font: (u8, u8),
    pub align: u8,
    pub text: &'a [u8],
}

/// One saved entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    /// A detail list row; `true` for a section's title.
    Row(bool, &'a [u8]),
    Text(Text<'a>),
}

/// A decoded snapshot, as [`Snapshot`] wrote it.
pub struct Saved<'a> {
    pub page: u8,
    pub flags: u8,
    pub top: u16,
    pub uptime_s: u32,
    pub version: &'a [u8],
    entries: &'a [u8],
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
            entries: &rest[usize::from(n)..],
        })
    }

    /// The entries in the order drawn, up to the end or the first bad one.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> {
        let mut rest = self.entries;
        core::iter::from_fn(move || {
            let (&[tag, n], tail) = rest.split_first_chunk()?;
            let fields = if tag == TEXT { TEXT_FIELDS } else { 0 };
            let (head, tail) = tail.split_at_checked(fields + usize::from(n))?;
            rest = tail;
            let (fields, text) = head.split_at(fields);
            match (tag, fields) {
                (ROW | TITLE, _) => Some(Entry::Row(tag == TITLE, text)),
                (TEXT, &[x0, x1, y0, y1, c0, c1, w, h, align]) => Some(Entry::Text(Text {
                    x: i16::from_le_bytes([x0, x1]),
                    y: i16::from_le_bytes([y0, y1]),
                    color: u16::from_le_bytes([c0, c1]),
                    font: (w, h),
                    align,
                    text,
                })),
                _ => None,
            }
        })
    }

    /// The detail list rows: whether each starts a section, and its text.
    pub fn rows(&self) -> impl Iterator<Item = (bool, &'a [u8])> {
        self.entries().filter_map(|entry| match entry {
            Entry::Row(title, text) => Some((title, text)),
            Entry::Text(_) => None,
        })
    }

    /// The strings drawn on screen.
    pub fn texts(&self) -> impl Iterator<Item = Text<'a>> {
        self.entries().filter_map(|entry| match entry {
            Entry::Text(text) => Some(text),
            Entry::Row(..) => None,
        })
    }
}
