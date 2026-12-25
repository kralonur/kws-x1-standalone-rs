//! The self-unpacking release: one application image holding the unpacker
//! and two raw LZMA2 streams, the upper region's then the main firmware's.
//!
//! ```text
//! APP_BASE: unpacker ++ upper stream ++ main stream   (Packed::data -> upper stream)
//! ```
//!
//! On its first boot the unpacker inflates both streams and checks their
//! lengths and hashes, then writes the upper region and finally the main
//! firmware over itself, sector by sector, from RAM. The main firmware's
//! sectors are erased only below the stream bytes still to be read
//! ([`main_erase_margin`]); `firmware-pack` runs the same [`inflate_sectors`]
//! to prove that before packing.

use lzma_rust2::{Action, Lzma2Stream, Status};

use crate::{APP_BASE, ImageError, SECTOR_BYTES};

/// One region in the image: its inflated length and hash
/// ([`crate::region_hash`]) and its compressed stream's length, in bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stream {
    pub len: u32,
    pub hash: u32,
    pub packed: u32,
}

/// The unpacker's record, filled in by `firmware-pack`: where the upper
/// stream starts (the main stream follows it) and both streams.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Packed {
    pub magic: [u32; 2],
    pub data: u32,
    pub upper: Stream,
    pub main: Stream,
}

/// Marks the unpacker's record for `firmware-pack`; random, unique.
pub const PACKED_MAGIC: [u32; 2] = [0x554e_504b, 0x6a09_e667];
/// Unfilled fields identify the BL + B.W filter to the packer. Older
/// unpackers used all ones for the BL-only filter. Mismatched builds fail
/// to find the placeholder, without changing the installed record or USB ABI.
pub const PACKED_UNSET: u32 = u32::from_le_bytes(*b"BW01");
/// `upper.packed` of a USB install image: the region arrives over USB.
pub const UPPER_OVER_USB: u32 = 1 << 31;
/// Inflated output is handed over in flash-sector chunks.
pub const CHUNK_BYTES: usize = SECTOR_BYTES as usize;
/// LZMA2 sliding dictionary size in bytes (64 KiB).
pub const DICT_BYTES: u32 = 64 * 1024;
/// Unpacker working buffer size in bytes: one 8 KiB sector buffer plus 80 KiB
/// for the 64 KiB LZMA2 dictionary and 12 KiB literal probability model.
pub const WINDOW_BYTES: usize = 88 * 1024;

/// One chunk of inflated output: its offset in the region, its bytes (a full
/// sector except possibly the last) and the stream bytes consumed so far.
pub struct Chunk<'a> {
    pub offset: usize,
    pub bytes: &'a [u8],
    pub consumed: usize,
}

// Thumb-2 wide instructions start with 11101, 11110 or 11111 (ARMv7-M
// ARM A5.1). For BL T1 and B T4 with both J bits set, the two low
// 11-bit fields together hold a signed halfword offset. Bit 14 of the
// second halfword selects BL vs B.W; the suffix mask leaves it intact.
const WIDE_PREFIX: u16 = 0xe800;
const BRANCH_PREFIX: u16 = 0xf000;
const BRANCH_SUFFIX: u16 = 0xb800;
const FIELD_BITS: u32 = 11;
const FIELD_MASK: u16 = (1 << FIELD_BITS) - 1;

/// Normalize nearby BL and unconditional B.W offsets within each sector.
/// Add the instruction's region offset modulo 2^22 and store the low field
/// first for compression. The inverse reverses the fields and subtracts.
/// The unchanged prefix and suffix ensure identical scanning through data.
pub fn filter_thumb_bl(bytes: &mut [u8], base_offset: usize, encode: bool) {
    for (index, sector) in bytes.chunks_mut(CHUNK_BYTES).enumerate() {
        let sector_offset = base_offset + index * CHUNK_BYTES;
        let mut remaining = sector;
        let mut pc = (sector_offset / 2) as u32;
        while let Some(word) = remaining.first_chunk_mut::<4>() {
            let first = u16::from_le_bytes([word[0], word[1]]);
            let second = u16::from_le_bytes([word[2], word[3]]);
            if first & !FIELD_MASK == BRANCH_PREFIX && second & BRANCH_SUFFIX == BRANCH_SUFFIX {
                let (hi, lo) = if encode {
                    (first, second)
                } else {
                    (second, first)
                };
                let offset =
                    (u32::from(hi & FIELD_MASK) << FIELD_BITS) | u32::from(lo & FIELD_MASK);
                let converted = if encode {
                    offset.wrapping_add(pc)
                } else {
                    offset.wrapping_sub(pc)
                };
                let hi = (converted >> FIELD_BITS) as u16 & FIELD_MASK;
                let lo = converted as u16 & FIELD_MASK;
                let (a, b) = if encode { (lo, hi) } else { (hi, lo) };
                word[..2].copy_from_slice(&(BRANCH_PREFIX | a).to_le_bytes());
                word[2..].copy_from_slice(&((second & !FIELD_MASK) | b).to_le_bytes());
            }
            let width = if first >= WIDE_PREFIX { 4 } else { 2 };
            remaining = &mut remaining[width..];
            pc += (width / 2) as u32;
        }
    }
}

#[cfg(target_os = "none")]
mod arena {
    use core::{
        alloc::{GlobalAlloc, Layout},
        cell::UnsafeCell,
        ptr::null_mut,
    };

    struct Bump {
        start: UnsafeCell<usize>,
        end: UnsafeCell<usize>,
    }

    // SAFETY: `unpacker` disables interrupts at entry (`main`), and `firmware`
    // never calls `inflate_sectors` or allocates on the heap.
    unsafe impl Sync for Bump {}

    #[global_allocator]
    static ALLOCATOR: Bump = Bump {
        start: UnsafeCell::new(0),
        end: UnsafeCell::new(0),
    };

    pub(super) struct Scope;

    impl Scope {
        pub(super) fn new(bytes: &mut [u8]) -> Self {
            let range = bytes.as_mut_ptr_range();
            // SAFETY: single-threaded execution in `unpacker` with interrupts off.
            unsafe {
                *ALLOCATOR.start.get() = range.start as usize;
                *ALLOCATOR.end.get() = range.end as usize;
            }
            Self
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            // SAFETY: single-threaded execution in `unpacker` with interrupts off.
            unsafe {
                *ALLOCATOR.start.get() = 0;
                *ALLOCATOR.end.get() = 0;
            }
        }
    }

    unsafe impl GlobalAlloc for Bump {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let start = unsafe { *self.start.get() };
            let end = unsafe { *self.end.get() };
            let aligned = start.next_multiple_of(layout.align());
            let Some(next) = aligned.checked_add(layout.size()) else {
                return null_mut();
            };
            if start == 0 || next > end {
                return null_mut();
            }
            unsafe { *self.start.get() = next };
            aligned as *mut u8
        }

        unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
    }
}

/// Inflate the raw LZMA2 `stream`, handing `sink` each chunk in order;
/// `sink` returning false stops with [`ImageError::Stopped`]. Returns the
/// inflated length.
pub fn inflate_sectors(
    stream: &[u8],
    window: &mut [u8; WINDOW_BYTES],
    mut sink: impl FnMut(Chunk) -> bool,
) -> Result<usize, ImageError> {
    inflate(stream, window, &mut sink)
}

// Keep one copy of the decoder loop for verification and both flash regions.
fn inflate(
    stream: &[u8],
    window: &mut [u8; WINDOW_BYTES],
    sink: &mut dyn FnMut(Chunk) -> bool,
) -> Result<usize, ImageError> {
    let (sector, arena) = window.split_at_mut(CHUNK_BYTES);
    #[cfg(target_os = "none")]
    let _scope = arena::Scope::new(arena);
    #[cfg(not(target_os = "none"))]
    let _ = arena;
    let mut decoder = Lzma2Stream::new_mem_limit(DICT_BYTES, u32::MAX);
    let (mut read, mut flushed, mut filled) = (0, 0, 0);
    loop {
        let result = decoder
            .process(&stream[read..], &mut sector[filled..], Action::Finish)
            .map_err(|_| ImageError::BadStream)?;
        read += result.bytes_consumed;
        filled += result.bytes_produced;
        let done = result.status == Status::StreamEnd;
        if !done && result.bytes_consumed == 0 && result.bytes_produced == 0 {
            return Err(ImageError::BadStream);
        }
        if filled == CHUNK_BYTES || (done && filled > 0) {
            filter_thumb_bl(&mut sector[..filled], flushed, false);
            let chunk = Chunk {
                offset: flushed,
                bytes: &sector[..filled],
                consumed: read,
            };
            if !sink(chunk) {
                return Err(ImageError::Stopped);
            }
            flushed += filled;
            filled = 0;
        }
        if done {
            if read != stream.len() {
                return Err(ImageError::BadStream);
            }
            return Ok(flushed);
        }
    }
}

/// How far the main firmware's sector ends below unread main stream bytes,
/// or `None` if erasing would overlap them. Once the whole stream has been
/// consumed there is no overlap, even if its last byte was in this sector.
pub fn main_erase_margin(packed: &Packed, chunk_offset: usize, consumed: usize) -> Option<usize> {
    let sector_end = APP_BASE as usize + chunk_offset + CHUNK_BYTES;
    let unread = packed.data as usize + packed.upper.packed as usize + consumed;
    unread
        .checked_sub(sector_end)
        .or_else(|| (consumed == packed.main.packed as usize).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_branches_to_the_same_target_share_fields_but_keep_the_link_bit() {
        // BL +1 and B.W -1 (in halfwords) at the start of the second
        // sector both normalize to 0x1001, stored low field first.
        let original = [0x00, 0xf0, 0x01, 0xf8, 0xff, 0xf7, 0xff, 0xbf];
        let mut code = original;
        filter_thumb_bl(&mut code, CHUNK_BYTES, true);
        assert_eq!(code, [0x01, 0xf0, 0x02, 0xf8, 0x01, 0xf0, 0x02, 0xb8]);
        filter_thumb_bl(&mut code, CHUNK_BYTES, false);
        assert_eq!(code, original);
    }

    #[test]
    fn the_last_sector_cannot_erase_a_byte_the_decoder_still_needs() {
        let packed = Packed {
            magic: PACKED_MAGIC,
            data: APP_BASE + CHUNK_BYTES as u32,
            upper: Stream {
                len: 0,
                hash: 0,
                packed: 0,
            },
            main: Stream {
                len: CHUNK_BYTES as u32 + 4,
                hash: 0,
                packed: 64,
            },
        };
        assert_eq!(main_erase_margin(&packed, 0, 0), Some(0));
        assert_eq!(main_erase_margin(&packed, CHUNK_BYTES, 63), None);
        assert_eq!(main_erase_margin(&packed, CHUNK_BYTES, 64), Some(0));
    }
}
