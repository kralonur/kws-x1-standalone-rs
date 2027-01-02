//! Append-only charging log format and random-access, read-only CSV/FAT12 export.
//! All integers are little endian. The checksum word is programmed last.
/// Hardware erase sector size in bytes.
pub const SECTOR: usize = 8192;
/// Sector header size, in bytes.
pub const HEADER: usize = 16;
/// XSL2 entry size, including the commit checksum, in bytes.
pub const RECORD: usize = 16;
/// Number of XSL2 entries that fit after the sector header.
pub const SAMPLES: usize = (SECTOR - HEADER) / RECORD;
// XSL2: one-second VI extrema summaries; XSP2: heatshrink-compressed blocks
// of selective PD packets. XSP1 (one PD word per 16-byte entry) is no longer
// exported; its sectors are only reported and cleared.
const EXTREMA_MAGIC: u32 = 0x324c_5358;
const LEGACY_EVENT_MAGIC: u32 = 0x3150_5358;
const BLOCK_EVENT_MAGIC: u32 = 0x3250_5358;
// XSN1: page snapshots, split into XSP2-format blocks whose row field is the
// chunk index and whose session field is zero.
const SNAPSHOT_MAGIC: u32 = 0x314e_5358;
/// Session limit used by the journal and the fixed-size export directory.
pub const MAX_SESSIONS: u32 = 32;
/// Maximum words in a PD packet: the header plus seven data objects.
pub const PACKET_WORDS: usize = 8;
/// Uncompressed bytes per XSP2 block. On a recorded 20-minute PPS session,
/// 256-byte blocks stored PD traffic 6.5x smaller than XSP1, and a power cut
/// loses at most one unwritten block (about a minute of steady traffic).
pub const PD_BLOCK: usize = 256;
// heatshrink window and lookahead sizes as log2 bytes. A 256-byte window
// covers a whole block; both were chosen by measurement on the same session.
const WINDOW_BITS: u8 = 8;
const LOOKAHEAD_BITS: u8 = 4;
// heatshrink's worst case is a 9-bit literal per input byte.
const PD_PACKED: usize = (PD_BLOCK * 9).div_ceil(8);
/// Words in the largest XSP2 block: prefix, padded data, checksum.
pub const PD_BLOCK_WORDS: usize = 1 + PD_PACKED.div_ceil(4) + 1;
// XSP2 block prefix fields: packed bytes, CSV rows, and session.
const PACKED_BITS: u32 = 9;
const ROWS_BITS: u32 = 9;
const FIELD_MASK: u32 = 0x1ff;
const SESSION_MASK: u32 = 0x3f;
const _: () = assert!(PD_PACKED <= FIELD_MASK as usize && MAX_SESSIONS <= SESSION_MASK);
// Raw XSP2 entries start with a flag byte. A complete packet one or two IDs
// after the previous entry and less than 65.536 s later is short:
// `[SOP | (ID step - 1) << 3, u16 elapsed step, u16 PD header, objects...]`,
// taking its object count from the header. Everything else is long:
// `[LONG_ENTRY | words, u32 elapsed_ms, u32 tag, words...]`.
const LONG_ENTRY: u8 = 0x80;
const SHORT_HEAD: usize = 5;
const LONG_HEAD: usize = 9;
// Packet word 0 holds the 16-bit PD header with the 3-bit SOP token code above it.
pub const PD_SOP_SHIFT: u32 = 16;
pub const PD_SOP_MASK: u32 = 7;
/// PD CSV `event_tag` packs the 24-bit packet sequence ID above an 8-bit kind.
pub const PD_PACKET_ID_SHIFT: u32 = 8;
/// PD CSV `event_tag` recording dropped receive events (raw_u32 = count).
pub const PD_DROP_TAG: u32 = 8;
/// PD CSV fragment kind (`event_tag & 0xff`) marking passive RX stop.
pub const PD_STOP_KIND: u32 = 9;
const ID_STEP: u8 = 1 << 3;
/// Bits 12..14 of a PD header: the number of data objects.
pub fn data_objects(word0: u32) -> usize {
    (word0 >> 12 & 7) as usize
}
/// The legacy three-sector allocation footer reserves even blank padding.
/// Groups start at `0x62000`, one sector before the journal.
const LEGACY_GROUP_SECTORS: usize = 3;
const LEGACY_GROUP_OFFSET: usize = 1;
const LEGACY_FOOTER_OFFSET: usize = SECTOR - 20;
const LEGACY_FOOTER: [u8; 8] = [0x58, 0x53, 0x43, 0x31, 0x1e, 0x65, 0xa2, 0xd9];
/// Number of erase sectors reserved for the journal.
pub const SECTORS: usize = 5;

/// Selective PD packets awaiting compression into one XSP2 block. Steps are
/// relative to the previous entry of the same block, so blocks decode alone.
pub struct PdBlock {
    raw: [u8; PD_BLOCK],
    len: usize,
    rows: u32,
    session: u32,
    at: u32,
    id: u32,
}
impl PdBlock {
    pub const fn new(session: u32) -> Self {
        Self {
            raw: [0; PD_BLOCK],
            len: 0,
            rows: 0,
            session,
            at: 0,
            id: 0,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Add one packet as CSV rows `tag`, `tag + 1`... at `at`. Returns false,
    /// leaving the block unchanged, if `words` is empty, longer than a packet,
    /// or does not fit in the remaining space.
    pub fn push(&mut self, at: u32, tag: u32, words: &[u32]) -> bool {
        let Some(&word0) = words.first().filter(|_| words.len() <= PACKET_WORDS) else {
            return false;
        };
        let mut entry = [0; LONG_HEAD + 4 * PACKET_WORDS];
        let id = tag >> PD_PACKET_ID_SHIFT;
        let id_step = id.wrapping_sub(self.id).wrapping_sub(1);
        let (head, rest) = match u16::try_from(at.wrapping_sub(self.at)) {
            Ok(dt)
                if tag & 0xff == 0
                    && id_step <= 1
                    && word0 >> PD_SOP_SHIFT <= PD_SOP_MASK
                    && words.len() == 1 + data_objects(word0) =>
            {
                entry[0] = (word0 >> PD_SOP_SHIFT) as u8 | (id_step as u8 * ID_STEP);
                entry[1..3].copy_from_slice(&dt.to_le_bytes());
                entry[3..5].copy_from_slice(&(word0 as u16).to_le_bytes());
                (SHORT_HEAD, &words[1..])
            }
            _ => {
                entry[0] = LONG_ENTRY | words.len() as u8;
                entry[1..5].copy_from_slice(&at.to_le_bytes());
                entry[5..9].copy_from_slice(&tag.to_le_bytes());
                (LONG_HEAD, words)
            }
        };
        let len = head + 4 * rest.len();
        if self.len + len > PD_BLOCK {
            return false;
        }
        for (b, w) in entry[head..len].as_chunks_mut::<4>().0.iter_mut().zip(rest) {
            *b = w.to_le_bytes();
        }
        self.raw[self.len..self.len + len].copy_from_slice(&entry[..len]);
        self.len += len;
        self.rows += words.len() as u32;
        (self.at, self.id) = (at, id);
        true
    }
    /// Compress into `out` as `[prefix, packed data..., checksum]`, programmed
    /// in that order with the checksum last. Returns the word count, or `None`
    /// if the compressor rejects its fixed configuration or output bound.
    pub fn seal(&self, out: &mut [u32; PD_BLOCK_WORDS]) -> Option<usize> {
        seal(&self.raw[..self.len], self.rows, self.session, out)
    }
}
/// Compress `raw` (at most [`PD_BLOCK`] bytes) into one XSP2-format block.
fn seal(raw: &[u8], rows: u32, session: u32, out: &mut [u32; PD_BLOCK_WORDS]) -> Option<usize> {
    let config = heatshrink::Config::new(WINDOW_BITS, LOOKAHEAD_BITS).ok()?;
    let mut packed = [0; PD_PACKED];
    let n = heatshrink::encode(raw, &mut packed, &config).ok()?.len();
    out[0] = n as u32 | rows << PACKED_BITS | session << (PACKED_BITS + ROWS_BITS);
    let words = 1 + n.div_ceil(4);
    for (w, b) in out[1..words].iter_mut().zip(packed.chunks(4)) {
        let mut word = [0; 4];
        word[..b.len()].copy_from_slice(b);
        *w = u32::from_le_bytes(word);
    }
    out[words] = checksum(&out[..words]);
    Some(words + 1)
}
/// Chunk `index` of a snapshot as an XSN1 block; see [`seal`].
pub fn seal_snapshot(raw: &[u8], index: u32, out: &mut [u32; PD_BLOCK_WORDS]) -> Option<usize> {
    seal(raw, index, 0, out)
}
/// Decompress one block's packed bytes.
#[inline(never)]
pub fn unpack<'b>(packed: &[u8], out: &'b mut [u8; PD_BLOCK + 1]) -> Option<&'b [u8]> {
    let config = heatshrink::Config::new(WINDOW_BITS, LOOKAHEAD_BITS).ok()?;
    // One spare byte: the decoder stops with an error on a full buffer.
    heatshrink::decode(packed, out, &config).ok()
}
/// The committed chunks of an XSN1 sector: chunk index and packed bytes.
pub fn snapshot_chunks(bytes: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let end = if snapshots(bytes) {
        committed(bytes).end
    } else {
        HEADER
    };
    blocks(bytes.get(HEADER..end).unwrap_or_default()).map(|b| (b.rows, b.packed))
}
/// One XSP2 block read from flash. The checksum is not verified here.
struct Block<'a> {
    session: u32,
    rows: usize,
    packed: &'a [u8],
    len: usize,
}
fn block(bytes: &[u8]) -> Option<Block<'_>> {
    let prefix = u32::from_le_bytes(*bytes.first_chunk()?);
    let n = (prefix & FIELD_MASK) as usize;
    let len = 4 * (2 + n.div_ceil(4));
    // Erased flash reads as an oversized block; the checksum must fit too.
    if n > PD_PACKED || bytes.len() < len {
        return None;
    }
    Some(Block {
        session: prefix >> (PACKED_BITS + ROWS_BITS) & SESSION_MASK,
        rows: (prefix >> PACKED_BITS & FIELD_MASK) as usize,
        packed: &bytes[4..4 + n],
        len,
    })
}
/// Blocks in `bytes`, which starts after the sector header and ends at the
/// committed prefix found by [`committed`].
fn blocks(mut bytes: &[u8]) -> impl Iterator<Item = Block<'_>> {
    core::iter::from_fn(move || {
        let b = block(bytes)?;
        bytes = bytes.get(b.len..)?;
        Some(b)
    })
}
/// Validated records or blocks up to the first blank or torn entry.
struct Prefix {
    count: usize,
    end: usize,
    latest: u32,
}

fn committed(bytes: &[u8]) -> Prefix {
    match checked_header(bytes) {
        Some(header) => scan(bytes, header),
        None => Prefix {
            count: 0,
            end: HEADER,
            latest: 0,
        },
    }
}

/// Count, end offset and highest session in one pass over a validated sector.
fn scan(bytes: &[u8], header: [u32; 4]) -> Prefix {
    let (mut count, mut end, mut latest) = (0, HEADER, header[1]);
    if matches!(header[0], BLOCK_EVENT_MAGIC | SNAPSHOT_MAGIC) {
        while let Some(b) = bytes.get(end..).and_then(block) {
            let mut words = [0; PD_BLOCK_WORDS];
            let n = b.len / 4;
            for (i, w) in words[..n].iter_mut().enumerate() {
                let at = end + 4 * i;
                *w = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            }
            if words[n - 1] != checksum(&words[..n - 1]) {
                break;
            }
            latest = latest.max(b.session);
            count += 1;
            end += b.len;
        }
    } else {
        for r in bytes[HEADER..].as_chunks::<RECORD>().0.iter().take(SAMPLES) {
            let Some(w) = valid_record(r) else { break };
            if let Some(session) = marker(w) {
                latest = latest.max(session);
            }
            count += 1;
        }
        end += count * RECORD;
    }
    // Snapshot blocks have chunk indices, not recording sessions.
    if header[0] == SNAPSHOT_MAGIC {
        latest = 0;
    }
    Prefix { count, end, latest }
}
/// CSV row `index` of an XSP2 block: elapsed time, tag, and raw word.
fn pd_row(raw: &[u8], mut index: usize) -> Option<[u32; 3]> {
    let le = |at: usize| Some(u32::from_le_bytes(*raw.get(at..)?.first_chunk()?));
    let (mut at, mut id, mut pos) = (0u32, 0u32, 0);
    loop {
        let flag = *raw.get(pos)?;
        let field = raw.get(pos + 1..pos + SHORT_HEAD)?;
        let short = flag & LONG_ENTRY == 0;
        // The packet's first CSV row, its row count, and where its words start.
        let (tag, word0, words, data) = if short {
            at = at.wrapping_add(u32::from(u16::from_le_bytes([field[0], field[1]])));
            id = id.wrapping_add(1 + u32::from(flag & ID_STEP != 0));
            let word0 = u32::from(u16::from_le_bytes([field[2], field[3]]))
                | (u32::from(flag) & PD_SOP_MASK) << PD_SOP_SHIFT;
            (
                id << PD_PACKET_ID_SHIFT,
                word0,
                1 + data_objects(word0),
                pos + SHORT_HEAD - 4,
            )
        } else {
            at = le(pos + 1)?;
            let tag = le(pos + 5)?;
            id = tag >> PD_PACKET_ID_SHIFT;
            (
                tag,
                le(pos + LONG_HEAD)?,
                usize::from(flag & !LONG_ENTRY),
                pos + LONG_HEAD,
            )
        };
        if index < words {
            let word = if index == 0 {
                word0
            } else {
                le(data + 4 * index)?
            };
            return Some([at, tag + index as u32, word]);
        }
        index -= words;
        pos = data + 4 * words;
    }
}

pub fn header(session: u32, segment: u32, event: bool) -> [u32; 4] {
    let magic = if event {
        BLOCK_EVENT_MAGIC
    } else {
        EXTREMA_MAGIC
    };
    record(magic, session, segment as i32)
}
/// An XSN1 sector header. Session zero keeps snapshots out of the session count.
pub fn snapshot_header(segment: u32) -> [u32; 4] {
    record(SNAPSHOT_MAGIC, 0, segment as i32)
}

/// Reserved elapsed value; normal data must stop before u32::MAX milliseconds.
pub fn session_marker(session: u32) -> [u32; 4] {
    record(u32::MAX, session, 0)
}
/// The stream of a current-format sector with a valid header.
pub fn stream(bytes: &[u8]) -> Option<Stream> {
    match checked_header(bytes)?[0] {
        BLOCK_EVENT_MAGIC => Some(Stream::Pd),
        EXTREMA_MAGIC => Some(Stream::Extrema),
        _ => None,
    }
}
/// A valid XSN1 snapshot sector.
pub fn snapshots(bytes: &[u8]) -> bool {
    checked_header(bytes).is_some_and(|w| w[0] == SNAPSHOT_MAGIC)
}
/// A valid XSP1 sector written by older firmware.
pub fn legacy(bytes: &[u8]) -> bool {
    checked_header(bytes).is_some_and(|w| w[0] == LEGACY_EVENT_MAGIC)
}
fn marker(w: [u32; 3]) -> Option<u32> {
    (w[0] == u32::MAX && w[2] == 0).then_some(w[1])
}
/// Committed records, or XSP2 blocks.
pub fn committed_slots(bytes: &[u8]) -> usize {
    committed(bytes).count
}
pub fn latest_session(bytes: &[u8]) -> u32 {
    let Some(header) = checked_header(bytes).filter(|w| w[0] != SNAPSHOT_MAGIC) else {
        return 0;
    };
    scan(bytes, header).latest
}

/// Resume positions in one immutable view of the journal.
pub struct Recovery {
    pub latest: u32,
    /// Sector index and next XSL2 slot (room for a marker plus a sample).
    pub vi: Option<(usize, usize)>,
    /// Sector index and next XSP2 byte offset.
    pub pd: Option<(usize, usize)>,
}

/// Only the newest sector of each stream can be resumed. Choose it before
/// checking for a torn tail; never fall back to an older writable sector.
pub fn recover(sectors: [&[u8]; SECTORS]) -> Recovery {
    let (mut latest, mut vi, mut pd) = (0, None, None);
    for (i, bytes) in sectors.iter().enumerate() {
        let Some(header) = checked_header(bytes).filter(|w| w[0] != SNAPSHOT_MAGIC) else {
            continue;
        };
        let prefix = scan(bytes, header);
        latest = latest.max(prefix.latest);
        let (candidate, position) = match header[0] {
            EXTREMA_MAGIC => (&mut vi, prefix.count),
            BLOCK_EVENT_MAGIC => (&mut pd, prefix.end),
            _ => continue, // Legacy sessions count, but cannot be resumed.
        };
        // Session markers can advance beyond the original header session.
        let key = (prefix.latest, header[1], header[2], i, position);
        *candidate = (*candidate).max(Some(key));
    }
    Recovery {
        latest,
        vi: vi.and_then(|(.., i, n)| vi_position(sectors[i], n).map(|n| (i, n))),
        pd: pd.and_then(|(.., i, end)| block_position(sectors[i], end).map(|end| (i, end))),
    }
}
/// The next XSL2 slot. Never write past a torn record or append to an
/// unrecognized header.
pub fn reusable_tail(bytes: &[u8]) -> Option<usize> {
    if bytes.len() != SECTOR || stream(bytes) != Some(Stream::Extrema) {
        return None;
    }
    vi_position(bytes, committed_slots(bytes))
}
fn vi_position(bytes: &[u8], n: usize) -> Option<usize> {
    (bytes.len() == SECTOR && n + 1 < SAMPLES && erased(&bytes[HEADER + n * RECORD..])).then_some(n)
}
/// The byte offset of the next XSP2 block, under the same rules.
pub fn pd_tail(bytes: &[u8]) -> Option<usize> {
    block_tail(bytes, stream(bytes) == Some(Stream::Pd))
}
/// The byte offset of the next XSN1 block, under the same rules.
pub fn snapshot_tail(bytes: &[u8]) -> Option<usize> {
    block_tail(bytes, snapshots(bytes))
}
fn block_tail(bytes: &[u8], blocks: bool) -> Option<usize> {
    if bytes.len() != SECTOR || !blocks {
        return None;
    }
    block_position(bytes, committed(bytes).end)
}
fn block_position(bytes: &[u8], end: usize) -> Option<usize> {
    (bytes.len() == SECTOR && end < SECTOR && erased(&bytes[end..])).then_some(end)
}

fn erased(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == u8::MAX)
}

/// Nonblank data is never free, nor is erased padding in a legacy allocation.
pub fn sector_free(sectors: [&[u8]; SECTORS], index: usize) -> bool {
    let Some(sector) = sectors.get(index) else {
        return false;
    };
    let group = (index + LEGACY_GROUP_OFFSET) / LEGACY_GROUP_SECTORS;
    let footer_sector = sectors[(group + 1) * LEGACY_GROUP_SECTORS - 1 - LEGACY_GROUP_OFFSET];
    let footer =
        footer_sector.get(LEGACY_FOOTER_OFFSET..LEGACY_FOOTER_OFFSET + LEGACY_FOOTER.len());
    footer != Some(&LEGACY_FOOTER) && sector.len() == SECTOR && erased(sector)
}
/// Only complete sectors with valid logger headers need erasing. Blank sectors
/// are already clear; all other data, including torn headers, are left alone.
pub fn clear_mask(sectors: [&[u8]; SECTORS]) -> [bool; SECTORS] {
    sectors.map(|s| s.len() == SECTOR && valid_header(s).is_some())
}

pub const BLOCK_BYTES: usize = 512;
/// USB volume size in 512-byte blocks (6 MiB), sized for the worst-case CSV
/// expansion below, plus file allocation and filesystem overhead.
pub const BLOCKS: u32 = 12_288;
// Four blocks per cluster keep the 6 MiB volume below the FAT12 cluster limit.
const CLUSTER_BLOCKS: usize = 4;
const CLUSTER_BYTES: usize = CLUSTER_BLOCKS * BLOCK_BYTES;
const FAT_START: usize = 1;
// FAT12 uses 3 bytes per pair of entries. The reserved and metadata blocks
// take more than two clusters, so this upper bound includes the reserved entries.
const FAT_BLOCKS: usize = (BLOCKS as usize / CLUSTER_BLOCKS * 3)
    .div_ceil(2)
    .div_ceil(BLOCK_BYTES);
const ROOT_START: usize = FAT_START + FAT_BLOCKS;
const ROOT_BLOCKS: usize = 5; // 80 entries: volume + 64 streams + status and raw storage
const FIRST_DATA: usize = ROOT_START + ROOT_BLOCKS;
const DATA_CLUSTERS: usize = (BLOCKS as usize - FIRST_DATA) / CLUSTER_BLOCKS;
const FILES: usize = MAX_SESSIONS as usize * 2;
const RAW_BYTES: usize = SECTORS * SECTOR;
const RAW_CLUSTERS: usize = RAW_BYTES.div_ceil(CLUSTER_BYTES);
const EVENT_CSV_HEADER: &[u8] = b"session,elapsed_ms,event_tag,raw_u32\r\n";
const EXTREMA_CSV_HEADER: &[u8] =
    b"session,elapsed_ms,avg_voltage_mV,avg_current_mA,min_voltage_mV,peak_current_mA\r\n";
// PD: three ten-digit fields, one eleven-digit field, commas and CRLF.
const ROW: usize = 46;
// XSL2: ten-digit session and time, two 5-digit voltages, two signed
// 5-digit currents, five separators and CRLF. Only the USB view is wider.
const MAX_ROW: usize = 49;
// A heatshrink backreference outputs at most 16 bytes for 13 bits with
// WINDOW_BITS and LOOKAHEAD_BITS above; literals expand less. Thus a byte
// of flash yields less than ten raw bytes. Every PD row takes at least
// four raw bytes on average within its packet; XSL2 rows take 16 directly.
// Allow a header and a partial cluster per CSV, then status and the raw log.
const CSV_BYTES_MAX: usize = RAW_BYTES * 10 / 4 * MAX_ROW + FILES * (BLOCK_BYTES + CLUSTER_BYTES);
const _: () = assert!(DATA_CLUSTERS < 4085); // FAT12 cluster-count limit.
const _: () = assert!((DATA_CLUSTERS + 2) * 3 <= FAT_BLOCKS * BLOCK_BYTES * 2);
const _: () = assert!(CSV_BYTES_MAX.div_ceil(CLUSTER_BYTES) + 1 + RAW_CLUSTERS <= DATA_CLUSTERS);

// Reflected CRC-32 polynomial; XSL2/XSP1 use the low 31 bits of the running CRC.
const CRC_POLYNOMIAL: u32 = 0xedb8_8320;

fn checksum(words: &[u32]) -> u32 {
    let mut crc = !0u32;
    for word in words {
        for byte in word.to_le_bytes() {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (CRC_POLYNOMIAL & 0u32.wrapping_sub(crc & 1));
            }
        }
    }
    // Never use the erased value as a commit marker.
    crc & 0x7fffffff
}

pub fn record(elapsed_ms: u32, mv: u32, ma: i32) -> [u32; 4] {
    let mut w = [elapsed_ms, mv, ma as u32, 0];
    w[3] = checksum(&w[..3]);
    w
}
/// An XSL2 summary: elapsed milliseconds (< u32::MAX), then average and
/// extrema pairs. Each pair has unsigned mV low and two's-complement mA high.
pub fn extrema_record(at: u32, avg_mv: u16, avg_ma: i16, min_mv: u16, peak_ma: i16) -> [u32; 4] {
    let pair = |mv: u16, ma: i16| u32::from(mv) | (u32::from(ma as u16) << 16);
    record(at, pair(avg_mv, avg_ma), pair(min_mv, peak_ma) as i32)
}
fn words(bytes: &[u8]) -> Option<[u32; 4]> {
    let b = bytes.first_chunk::<RECORD>()?;
    let w = b.as_chunks::<4>().0;
    Some(core::array::from_fn(|i| u32::from_le_bytes(w[i])))
}
pub fn valid_header(bytes: &[u8]) -> Option<u32> {
    checked_header(bytes).map(|w| w[1])
}
fn checked_header(bytes: &[u8]) -> Option<[u32; 4]> {
    let w = words(bytes)?;
    (matches!(
        w[0],
        LEGACY_EVENT_MAGIC | BLOCK_EVENT_MAGIC | EXTREMA_MAGIC | SNAPSHOT_MAGIC
    ) && w[3] == checksum(&w[..3]))
    .then_some(w)
}
pub fn valid_record(bytes: &[u8]) -> Option<[u32; 3]> {
    let w = words(bytes)?;
    (w[3] == checksum(&w[..3])).then_some([w[0], w[1], w[2]])
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Stream {
    Pd,
    Extrema,
}

#[derive(Clone, Copy)]
struct File {
    session: u32,
    rows: usize,
    stream: Stream,
}
impl File {
    fn row_len(self) -> usize {
        if self.stream == Stream::Extrema {
            MAX_ROW
        } else {
            ROW
        }
    }
}
const EMPTY_FILE: File = File {
    session: 0,
    rows: 0,
    stream: Stream::Extrema,
};
/// One independent CSV traversal, bound to an immutable disk snapshot.
pub struct DiskReader<'a> {
    disk: &'a Disk<'a>,
    cursor: Cursor,
}
impl DiskReader<'_> {
    /// Read any logical block, reusing the last CSV position when possible.
    #[inline(never)]
    pub fn read(&mut self, lba: u32, block: &mut [u8; BLOCK_BYTES]) {
        self.disk.read_block(lba, block, &mut self.cursor);
    }
}
struct Cursor {
    position: Option<Position>,
    raw: [u8; PD_BLOCK + 1],
    len: usize,
}
// Start of the last VI record or decoded PD block, not the next row:
// a CSV row may straddle two logical blocks.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Position {
    file: usize,
    first_row: usize,
    order: usize,
    offset: usize,
}

pub struct Disk<'a> {
    sectors: [&'a [u8]; SECTORS],
    prefixes: [Prefix; SECTORS],
    order: [usize; SECTORS],
    files: [File; FILES],
    nfiles: usize,
}
impl<'a> Disk<'a> {
    pub fn new(sectors: [&'a [u8]; SECTORS]) -> Self {
        let mut order = core::array::from_fn(|i| i);
        order.sort_unstable_by_key(|&i| {
            let w = words(sectors[i]).unwrap_or([u32::MAX; 4]);
            (w[1], w[2], i)
        });
        let mut disk = Self {
            sectors,
            prefixes: sectors.map(committed),
            order,
            files: [EMPTY_FILE; FILES],
            nfiles: 0,
        };
        for i in order {
            let (Some(mut session), Some(stream)) = (valid_header(sectors[i]), stream(sectors[i]))
            else {
                continue;
            };
            let data = &sectors[i][HEADER..disk.prefixes[i].end];
            if stream == Stream::Pd {
                for b in blocks(data) {
                    disk.add_rows(b.session, stream, b.rows);
                }
                continue;
            }
            for r in data.as_chunks::<RECORD>().0 {
                // The committed prefix already passed checksum validation.
                let Some([a, b, c, _]) = words(r) else { break };
                match marker([a, b, c]) {
                    Some(next) => session = next,
                    None => disk.add_rows(session, stream, 1),
                }
            }
        }
        // At most 64 directory entries, sorted once at mount. Insertion sort
        // avoids linking a general-purpose sorter into the main install region.
        let files = &mut disk.files[..disk.nfiles];
        for i in 1..files.len() {
            let file = files[i];
            let mut j = i;
            while j > 0 && (file.session, file.stream) < (files[j - 1].session, files[j - 1].stream)
            {
                files[j] = files[j - 1];
                j -= 1;
            }
            files[j] = file;
        }
        disk
    }
    /// Committed slots and highest session, already checked when mounting.
    /// A snapshot has slots but does not contribute a session.
    pub fn sector_stats(&self, index: usize) -> Option<(usize, u32)> {
        self.prefixes.get(index).map(|p| (p.count, p.latest))
    }
    fn add_rows(&mut self, session: u32, stream: Stream, rows: usize) {
        let file = (0..self.nfiles)
            .find(|&j| self.files[j].session == session && self.files[j].stream == stream);
        let j = match file {
            Some(j) => j,
            None if self.nfiles == FILES => return,
            None => {
                self.nfiles += 1;
                self.files[self.nfiles - 1] = File {
                    session,
                    rows: 0,
                    stream,
                };
                self.nfiles - 1
            }
        };
        self.files[j].rows += rows;
    }
    fn filename(&self, i: usize) -> [u8; 11] {
        let f = self.files[i];
        if f.session > 9999 {
            let mut name = *b"LOG00000CSV";
            decimal(&mut name[3..8], i as u32 + 1);
            return name;
        }
        let mut name = *b"VI000002CSV";
        match f.stream {
            Stream::Extrema => {}
            Stream::Pd => {
                name[..2].copy_from_slice(b"PD");
                name[7] = b'1';
            }
        }
        decimal(&mut name[2..6], f.session);
        name
    }
    fn status(&self) -> [u8; BLOCK_BYTES] {
        let mut out = [b' '; BLOCK_BYTES];
        let heading = b"LOG STORAGE\r\nFREE SECTORS: 0/5\r\nSECTOR TYPE    FIRST ID   SLOTS\r\n";
        out[..heading.len()].copy_from_slice(heading);
        let free: [bool; SECTORS] = core::array::from_fn(|i| sector_free(self.sectors, i));
        out[b"LOG STORAGE\r\nFREE SECTORS: ".len()] =
            b'0' + free.iter().filter(|&&f| f).count() as u8;
        for i in 0..SECTORS {
            let mut row = *b"0      UNKNOWN 0000000000 0000\r\n";
            row[0] = b'1' + i as u8;
            let kind: &[u8; 7] = if free[i] {
                b"FREE   "
            } else if valid_header(self.sectors[i]).is_some() {
                match stream(self.sectors[i]) {
                    Some(Stream::Pd) => b"PD SEL2",
                    Some(Stream::Extrema) => b"VI SEL2",
                    None if snapshots(self.sectors[i]) => b"SNAPSHT",
                    None => b"PD OLD ",
                }
            } else {
                b"UNKNOWN"
            };
            row[7..14].copy_from_slice(kind);
            decimal(&mut row[15..25], valid_header(self.sectors[i]).unwrap_or(0));
            decimal(&mut row[26..30], self.prefixes[i].count as u32);
            let at = heading.len() + i * row.len();
            out[at..at + row.len()].copy_from_slice(&row);
        }
        let mut summary = *b"LATEST SESSION: 0000000000 / 0000000032\r\nLogger reuses tails; zero free sectors can still record.\r\n";
        let latest = self.prefixes.iter().map(|p| p.latest).max().unwrap_or(0);
        decimal(&mut summary[16..26], latest);
        let at = heading.len() + SECTORS * 32;
        out[at..at + summary.len()].copy_from_slice(&summary);
        let policy = b"SEL2: 1s avg/min V/peak I.\r\n100mV/100mA; 60s heartbeat. Passive PD RX; known SOP routine omitted.\r\nNo clean-stop marker.\r\n";
        let at = at + summary.len();
        out[at..at + policy.len()].copy_from_slice(policy);
        out[510..].copy_from_slice(b"\r\n");
        out
    }
    fn csv_header(&self, i: usize) -> &'static [u8] {
        match self.files[i].stream {
            Stream::Pd => EVENT_CSV_HEADER,
            Stream::Extrema => EXTREMA_CSV_HEADER,
        }
    }
    fn len(&self, i: usize) -> usize {
        self.csv_header(i).len() + self.files[i].rows * self.files[i].row_len()
    }
    fn cluster(&self, i: usize) -> usize {
        2 + (0..i)
            .map(|j| self.len(j).div_ceil(CLUSTER_BYTES))
            .sum::<usize>()
    }
    fn status_cluster(&self) -> usize {
        self.cluster(self.nfiles)
    }
    fn raw_cluster(&self) -> usize {
        self.status_cluster() + 1
    }
    fn lookup(&self, cursor: &mut Cursor, file: usize, index: usize) -> Option<[u32; 3]> {
        let f = self.files[file];
        let last = cursor
            .position
            .filter(|p| p.file == file && p.first_row <= index);
        let mut pos = last.unwrap_or(Position {
            file,
            first_row: 0,
            order: 0,
            offset: HEADER,
        });
        for order in pos.order..SECTORS {
            let j = self.order[order];
            let mut session = if last.is_some_and(|p| p.order == order) {
                // A cached VI record may follow a session marker in this sector.
                f.session
            } else {
                if stream(self.sectors[j]) != Some(f.stream) {
                    continue;
                }
                pos.order = order;
                pos.offset = HEADER;
                words(self.sectors[j])?[1]
            };
            let data = &self.sectors[j][pos.offset..self.prefixes[j].end];
            if f.stream == Stream::Pd {
                for b in blocks(data) {
                    if b.session == f.session {
                        if index - pos.first_row < b.rows {
                            if cursor.position != Some(pos) {
                                cursor.len =
                                    unpack(b.packed, &mut cursor.raw).map_or(0, |d| d.len());
                                cursor.position = Some(pos);
                            }
                            return pd_row(&cursor.raw[..cursor.len], index - pos.first_row);
                        }
                        pos.first_row += b.rows;
                    }
                    pos.offset += b.len;
                }
                continue;
            }
            for r in data.as_chunks::<RECORD>().0 {
                let [a, b, c, _] = words(r)?;
                let w = [a, b, c];
                if let Some(next) = marker(w) {
                    session = next;
                } else if session == f.session {
                    if index == pos.first_row {
                        cursor.position = Some(pos);
                        return Some(w);
                    }
                    pos.first_row += 1;
                }
                pos.offset += RECORD;
            }
        }
        None
    }
    /// The columns between the session prefix and CRLF.
    fn row_fields(&self, cursor: &mut Cursor, i: usize, index: usize, fields: &mut [u8]) {
        let f = self.files[i];
        let found = self.lookup(cursor, i, index).unwrap_or_default();
        decimal(&mut fields[..10], found[0]);
        fields[10] = b',';
        if f.stream == Stream::Extrema {
            for (pair, field) in found[1..].iter().zip([11, 24]) {
                decimal(&mut fields[field..field + 5], u32::from(*pair as u16));
                fields[field + 5] = b',';
                signed_decimal(
                    &mut fields[field + 6..field + 12],
                    (*pair >> 16) as i16 as i32,
                );
            }
            fields[23] = b',';
        } else {
            decimal(&mut fields[11..21], found[1]);
            fields[21] = b',';
            decimal(&mut fields[22..33], found[2]);
        }
    }
    /// Create a reader to retain CSV progress across logical block reads.
    pub fn reader(&self) -> DiskReader<'_> {
        DiskReader {
            disk: self,
            cursor: Cursor {
                position: None,
                raw: [0; PD_BLOCK + 1],
                len: 0,
            },
        }
    }
    pub fn read(&self, lba: u32, block: &mut [u8; BLOCK_BYTES]) {
        self.reader().read(lba, block);
    }
    fn read_block(&self, lba: u32, block: &mut [u8; BLOCK_BYTES], cursor: &mut Cursor) {
        block.fill(0);
        match lba {
            0 => {
                block[..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
                block[3..11].copy_from_slice(b"MSDOS5.0");
                put16(block, 11, BLOCK_BYTES as u16);
                block[13] = CLUSTER_BLOCKS as u8;
                put16(block, 14, FAT_START as u16);
                block[16] = 1;
                put16(block, 17, (ROOT_BLOCKS * 16) as u16);
                put16(block, 19, BLOCKS as u16);
                block[21] = 0xf8;
                put16(block, 22, FAT_BLOCKS as u16);
                put16(block, 24, 1);
                put16(block, 26, 1);
                block[38] = 0x29;
                put32(block, 39, EXTREMA_MAGIC);
                block[43..54].copy_from_slice(b"CHARGE LOG ");
                block[54..62].copy_from_slice(b"FAT12   ");
                block[510..].copy_from_slice(&[0x55, 0xaa]);
            }
            _ if (FAT_START..ROOT_START).contains(&(lba as usize)) => {
                let start = (lba as usize - FAT_START) * BLOCK_BYTES;
                let first = start * 2 / 3;
                let end = ((start + BLOCK_BYTES) * 2).div_ceil(3);
                let status = self.status_cluster();
                let last = status + RAW_CLUSTERS;
                // Each file has a contiguous chain. Walk its end markers once,
                // and visit only entries that overlap this FAT block.
                let mut ends = (0..self.nfiles)
                    .scan(1, |last, i| {
                        *last += self.len(i).div_ceil(CLUSTER_BYTES);
                        Some(*last)
                    })
                    .peekable();
                for cluster in first..end.min(last + 1) {
                    while ends.next_if(|&end| end < cluster).is_some() {}
                    let value = if cluster == 0 {
                        0xff8
                    } else if cluster == 1
                        || cluster == status
                        || cluster == last
                        || ends.peek() == Some(&cluster)
                    {
                        0xfff
                    } else {
                        (cluster + 1) as u16
                    };
                    let at = cluster + cluster / 2;
                    for (j, b) in (value << (4 * (cluster % 2)))
                        .to_le_bytes()
                        .iter()
                        .enumerate()
                    {
                        if let Some(out) = block.get_mut((at + j).wrapping_sub(start)) {
                            *out |= b;
                        }
                    }
                }
            }
            _ if (ROOT_START..FIRST_DATA).contains(&(lba as usize)) => {
                for slot in 0..16 {
                    let entry = (lba as usize - ROOT_START) * 16 + slot;
                    let at = slot * 32;
                    if entry == 0 {
                        block[..11].copy_from_slice(b"CHARGE LOG ");
                        block[11] = 8;
                        continue;
                    }
                    let i = entry - 1;
                    let (name, cluster, len) = if i < self.nfiles {
                        (self.filename(i), self.cluster(i), self.len(i))
                    } else if i == self.nfiles {
                        (*b"STATUS  TXT", self.status_cluster(), BLOCK_BYTES)
                    } else if i == self.nfiles + 1 {
                        (*b"STORAGE BIN", self.raw_cluster(), RAW_BYTES)
                    } else {
                        continue;
                    };
                    block[at..at + 11].copy_from_slice(&name);
                    block[at + 11] = 0x21;
                    put16(block, at + 24, 0x21);
                    put16(block, at + 26, cluster as u16);
                    put32(block, at + 28, len as u32);
                }
            }
            _ if lba >= FIRST_DATA as u32 && lba < BLOCKS => {
                let data = lba as usize - FIRST_DATA;
                let cluster = 2 + data / CLUSTER_BLOCKS;
                let within = (data % CLUSTER_BLOCKS) * BLOCK_BYTES;
                // Walk the contiguous CSV chains once. STATUS and STORAGE follow.
                let mut first = 2;
                for i in 0..self.nfiles {
                    let next = first + self.len(i).div_ceil(CLUSTER_BYTES);
                    if cluster >= next {
                        first = next;
                        continue;
                    }
                    let start = (cluster - first) * CLUSTER_BYTES + within;
                    let end = (start + BLOCK_BYTES).min(self.len(i));
                    let mut at = start;
                    let row_len = self.files[i].row_len();
                    // A logical block belongs to one file. Format its ten-digit
                    // session prefix and line ending once, even across split rows.
                    let mut row_buf = [0; MAX_ROW];
                    let row = &mut row_buf[..row_len];
                    decimal(&mut row[..10], self.files[i].session);
                    row[10] = b',';
                    row[row_len - 2..].copy_from_slice(b"\r\n");
                    while at < end {
                        if at < self.csv_header(i).len() {
                            let n = (self.csv_header(i).len() - at).min(end - at);
                            block[at - start..at - start + n]
                                .copy_from_slice(&self.csv_header(i)[at..at + n]);
                            at += n;
                        } else {
                            let offset = at - self.csv_header(i).len();
                            self.row_fields(cursor, i, offset / row_len, &mut row[11..row_len - 2]);
                            let within = offset % row_len;
                            let n = (row_len - within).min(end - at);
                            block[at - start..at - start + n]
                                .copy_from_slice(&row[within..within + n]);
                            at += n;
                        }
                    }
                    return;
                }
                let raw = first + 1;
                if cluster == first && within == 0 {
                    block.copy_from_slice(&self.status());
                } else if (raw..raw + RAW_CLUSTERS).contains(&cluster) {
                    let offset = (cluster - raw) * CLUSTER_BYTES + within;
                    if let Some(bytes) = self.sectors[offset / SECTOR]
                        .get(offset % SECTOR..offset % SECTOR + BLOCK_BYTES)
                    {
                        block.copy_from_slice(bytes);
                    }
                }
            }
            _ => {}
        }
    }
}
#[inline(never)]
fn decimal(out: &mut [u8], mut n: u32) {
    for b in out.iter_mut().rev() {
        *b = b'0' + (n % 10) as u8;
        n /= 10;
    }
}
fn signed_decimal(out: &mut [u8], n: i32) {
    out[0] = if n < 0 { b'-' } else { b'+' };
    decimal(&mut out[1..], n.unsigned_abs());
}
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
