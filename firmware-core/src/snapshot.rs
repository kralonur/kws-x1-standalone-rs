//! Page snapshots: the text a page draws, and a detail list's rows, saved so
//! a PC can redraw the page. The logger firmware stores them as XSN1 chunks
//! in the charging log and links this module into the upper code region.
//!
//! Format, all integers little endian: [`FORMAT`], the detail page index or
//! [`NOT_DETAIL`], [`flags`](PASSTHROUGH), the top row (u16), uptime in
//! seconds (u32), the firmware version length and bytes, then entries in the
//! order drawn and a zero byte. The bytes up to the version stay the same in
//! every format: the version names the commit whose page code can redraw
//! the snapshot. An entry is a tag ([`ROW`], [`TITLE`] or
//! [`TEXT`]), the text length, any [`TEXT`] fields, then the text.
//! - [`ROW`], [`TITLE`]: one non-blank detail list row, without trailing
//!   spaces; a title row starts a section.
//! - [`TEXT`]: one string drawn on screen: x, y (i16 baseline), colour (RGB565
//!   u16), the font's bounding box width and height in pixels, and alignment
//!   (0 left, 1 centre, 2 right).
//! - [`VALUES`]: the inputs one page renderer drew from, as [`Values`]
//!   wrote them: a kind byte naming the renderer, then its fields. Once a
//!   page adds values, its strings are left out.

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
/// Detail footer omits the scan action: a full scan awaits a restart, or
/// holding OK would not start one.
pub const SCAN_RESTART_PENDING: u8 = 1 << 4;
pub const TRUNCATED: u8 = 1 << 7;
/// Entry tags.
pub const ROW: u8 = 1;
pub const TITLE: u8 = 2;
pub const TEXT: u8 = 3;
pub const VALUES: u8 = 4;
const FLAGS_AT: usize = 2;
/// Offset of the version's length byte, the same in every format.
pub const VERSION_AT: usize = 9;
/// Bytes of a [`TEXT`] entry's fields after the tag and length.
const TEXT_FIELDS: usize = 9;
/// Longest text kept per entry; screen strings are at most 40 characters.
const TEXT_MAX: usize = 64;
/// Longest [`VALUES`] entry, as its length byte allows.
const VALUES_MAX: usize = u8::MAX as usize;

pub struct Snapshot {
    raw: [u8; BYTES],
    len: usize,
    /// A page's values were added: the PC redraws its text from them, so
    /// strings are no longer kept.
    has_values: bool,
    /// Keep strings after values too, for the PC's text listing.
    keep_text: bool,
}

impl Snapshot {
    pub const EMPTY: Self = Self {
        raw: [0; BYTES],
        len: 0,
        has_values: false,
        keep_text: false,
    };

    /// Start a new snapshot, discarding the previous one.
    #[inline(never)]
    pub fn start(&mut self, page: u8, flags: u8, top: u16, uptime_s: u32, version: &str) {
        let version = &version.as_bytes()[..version.len().min(u8::MAX as usize)];
        self.len = 0;
        self.has_values = false;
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

    pub fn mark_scan_restart_pending(&mut self) {
        self.raw[FLAGS_AT] |= SCAN_RESTART_PENDING;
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
        if self.has_values && !self.keep_text {
            return;
        }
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

    /// Add the inputs a page renderer drew from.
    #[inline(never)]
    pub fn values(&mut self, values: &Values) {
        // Keep the tag and payload together, even when the snapshot is cut.
        if self.len + 2 + values.len >= BYTES {
            self.raw[FLAGS_AT] |= TRUNCATED;
            return;
        }
        self.has_values = true;
        self.push(&[VALUES, values.len as u8]);
        self.push(&values.raw[..values.len]);
    }

    /// Keep strings after values too.
    pub fn keep_text(&mut self) {
        self.keep_text = true;
    }

    /// The finished snapshot in chunks of at most `chunk` bytes.
    pub fn chunks(&self, chunk: usize) -> core::slice::Chunks<'_, u8> {
        // `push` always leaves the zero end marker after the data.
        self.raw[..self.len + 1].chunks(chunk)
    }
}

/// A page renderer's inputs: a kind byte, then little-endian fields. Fields
/// past [`VALUES_MAX`] are dropped, so the reader sees a short entry.
pub struct Values {
    raw: [u8; VALUES_MAX],
    len: usize,
}

impl Values {
    #[inline(never)]
    pub fn new(kind: u8) -> Self {
        let mut raw = [0; VALUES_MAX];
        raw[0] = kind;
        Self { raw, len: 1 }
    }

    #[inline(never)]
    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        let end = self.len + bytes.len();
        if end <= VALUES_MAX {
            self.raw[self.len..end].copy_from_slice(bytes);
            self.len = end;
        } else {
            self.len = VALUES_MAX;
        }
        self
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.raw[..self.len]
    }

    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.bytes(&[value])
    }

    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    /// `text` after its length byte.
    pub fn text(&mut self, text: &str) -> &mut Self {
        let text = &text.as_bytes()[..text.len().min(TEXT_MAX)];
        self.u8(text.len() as u8).bytes(text)
    }
}

/// Reads a [`VALUES`] entry's fields in the order [`Values`] wrote them;
/// each is `None` past the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    pub fn text(&mut self) -> Option<&'a [u8]> {
        let n = self.u8()?;
        self.bytes(usize::from(n))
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
    /// A page renderer's kind byte and its fields.
    Values(u8, Reader<'a>),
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
    /// Parse a complete snapshot of this format. A snapshot cut at the
    /// writer's size limit is valid: it still ends on an entry boundary.
    pub fn parse(raw: &'a [u8]) -> Option<Self> {
        let (&[format, page, flags, t0, t1, u0, u1, u2, u3, n], rest) = raw.split_first_chunk()?;
        if format != FORMAT {
            return None;
        }
        let (version, entries) = rest.split_at_checked(usize::from(n))?;
        let mut tail = entries;
        while tail != [0] {
            (_, tail) = Self::entry(tail)?;
        }
        Some(Self {
            page,
            flags,
            top: u16::from_le_bytes([t0, t1]),
            uptime_s: u32::from_le_bytes([u0, u1, u2, u3]),
            version,
            entries,
        })
    }

    fn entry(rest: &'a [u8]) -> Option<(Entry<'a>, &'a [u8])> {
        let (&[tag, n], tail) = rest.split_first_chunk()?;
        let fields = if tag == TEXT { TEXT_FIELDS } else { 0 };
        let (head, tail) = tail.split_at_checked(fields + usize::from(n))?;
        let (fields, text) = head.split_at(fields);
        let entry = match (tag, fields) {
            (VALUES, _) => {
                let (&kind, fields) = text.split_first()?;
                Entry::Values(kind, Reader(fields))
            }
            (ROW | TITLE, _) => Entry::Row(tag == TITLE, text),
            (TEXT, &[x0, x1, y0, y1, c0, c1, w, h, align]) => Entry::Text(Text {
                x: i16::from_le_bytes([x0, x1]),
                y: i16::from_le_bytes([y0, y1]),
                color: u16::from_le_bytes([c0, c1]),
                font: (w, h),
                align,
                text,
            }),
            _ => return None,
        };
        Some((entry, tail))
    }

    /// The entries in the order drawn.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> {
        let mut rest = self.entries;
        core::iter::from_fn(move || {
            let (entry, tail) = Self::entry(rest)?;
            rest = tail;
            Some(entry)
        })
    }

    /// The detail list rows: whether each starts a section, and its text.
    pub fn rows(&self) -> impl Iterator<Item = (bool, &'a [u8])> {
        self.entries().filter_map(|entry| match entry {
            Entry::Row(title, text) => Some((title, text)),
            _ => None,
        })
    }

    /// The strings drawn on screen.
    pub fn texts(&self) -> impl Iterator<Item = Text<'a>> {
        self.entries().filter_map(|entry| match entry {
            Entry::Text(text) => Some(text),
            _ => None,
        })
    }
}
