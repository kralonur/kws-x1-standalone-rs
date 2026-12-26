//! Parse a meter's `STORAGE.BIN` into structured storage status, charging log
//! sessions (VI extrema + PD events), and redrawn page snapshots.

use std::{str::FromStr, sync::OnceLock};

use anyhow::{Context, Result, bail};
use firmware_core::charging_log as log;
use firmware_core::pd_spr::{Advertised, advertised};
use firmware_core::snapshot::{Saved, TRUNCATED};
use fusb302_pd::pd_rx::{Sop, sop_from_code};
use pd_inspect::pd_partner::Revision;
use pd_message::extended::ExtendedHeader;
use pd_message::header::{ControlType, DataType, ExtendedType};
use pd_message::vdm::VdmHeader;
use pd_message::{Header as PdHeader, MessageType, SpecRevision};
use serde::Serialize;

use crate::redraw::{self, COMMIT, Canvas};

/// Firmware semver version compiled into this viewer (read from `firmware/Cargo.toml`).
pub const FIRMWARE_VERSION: &str = env!("FIRMWARE_VERSION");

/// Per-sector status summary matching `STATUS.TXT`.
#[derive(Clone, Debug, Serialize)]
pub struct SectorInfo {
    pub index: usize,
    pub kind: &'static str,
    pub first_session: u32,
    pub slots: usize,
    pub free: bool,
}

/// One 1-second VI extrema sample from `VIxxxx02.CSV`.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ViRow {
    pub elapsed_ms: u32,
    pub avg_mv: u32,
    pub avg_ma: i32,
    pub min_mv: u32,
    pub peak_ma: i32,
}

/// One raw row from `PDxxxx01.CSV`.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PdRow {
    pub elapsed_ms: u32,
    pub tag: u32,
    pub raw_u32: u32,
}

impl PdRow {
    fn packet_id(self) -> u32 {
        self.tag >> log::PD_PACKET_ID_SHIFT
    }

    fn kind(self) -> u32 {
        self.tag & 0xff
    }

    fn is_marker(self) -> bool {
        self.tag == log::PD_DROP_TAG || self.kind() == log::PD_STOP_KIND
    }
}

/// Consecutive PD CSV rows grouped into a single PD packet or marker event.
#[derive(Clone, Debug, Serialize)]
pub struct PdPacket {
    pub elapsed_ms: u32,
    pub packet_id: u32,
    pub sop: &'static str,
    pub message: String,
    pub summary: String,
    pub words: Vec<u32>,
}

/// Metadata for one charging log session exported from the journal.
#[derive(Clone, Debug, Serialize)]
pub struct LogSessionSummary {
    pub session: u32,
    pub stream: &'static str,
    pub filename: String,
    pub row_count: usize,
    pub packet_count: usize,
    pub duration_ms: u32,
    pub csv_bytes: usize,
}

/// Metadata + text for one snapshot slot (images fetched separately as bytes).
#[derive(Clone, Debug, Serialize)]
pub struct SnapshotSummary {
    pub index: usize,
    pub name: String,
    pub status: &'static str,
    pub page_name: &'static str,
    pub version: String,
    pub commit: Option<String>,
    pub version_matches: bool,
    pub warning: Option<String>,
    pub uptime_s: u32,
    pub truncated: bool,
    pub has_full: bool,
    pub width: u32,
    pub height: u32,
    pub full_width: Option<u32>,
    pub full_height: Option<u32>,
    pub text: String,
}

/// Top-level summary returned to JS when a `STORAGE.BIN` is loaded.
#[derive(Clone, Debug, Serialize)]
pub struct StorageSummary {
    pub firmware_version: &'static str,
    pub tool_commit: String,
    pub bytes: usize,
    pub sector_count: usize,
    pub free_sectors: usize,
    pub latest_session: u32,
    pub max_sessions: u32,
    pub status_txt: String,
    pub sectors: Vec<SectorInfo>,
    pub snapshots: Vec<SnapshotSummary>,
    pub sessions: Vec<LogSessionSummary>,
}

struct StoredSnapshot {
    summary: SnapshotSummary,
    screen: Option<Canvas>,
    full: Option<Canvas>,
    screen_webp: Option<Vec<u8>>,
    full_webp: Option<Vec<u8>>,
}

struct StoredViSession {
    summary: LogSessionSummary,
    csv: String,
    rows: Vec<ViRow>,
}

struct StoredPdSession {
    summary: LogSessionSummary,
    csv: String,
    rows: Vec<PdRow>,
    packets: OnceLock<Vec<PdPacket>>,
}

/// Parsed `STORAGE.BIN` held in memory for fast querying and lazy WebP encoding.
pub struct Archive {
    bytes: usize,
    latest_session: u32,
    status_txt: String,
    sectors: Vec<SectorInfo>,
    snapshots: Vec<StoredSnapshot>,
    vi_sessions: Vec<StoredViSession>,
    pd_sessions: Vec<StoredPdSession>,
}

impl Archive {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(log::SECTOR) {
            bail!(
                "expected STORAGE.BIN in 8,192-byte sectors (typically 40,960 bytes), got {} bytes",
                bytes.len()
            );
        }
        let raw_sectors: Vec<&[u8]> = bytes
            .as_chunks::<{ log::SECTOR }>()
            .0
            .iter()
            .map(|sector| &sector[..])
            .collect();
        let blank = [0xff; log::SECTOR];
        let disk_sectors: [&[u8]; log::SECTORS] =
            core::array::from_fn(|i| raw_sectors.get(i).copied().unwrap_or(&blank));

        let disk = log::Disk::new(disk_sectors);
        let mut latest_session = 0;
        let sectors = raw_sectors
            .iter()
            .enumerate()
            .map(|(i, sector)| {
                // Older archives can have more sectors than the virtual disk.
                let (slots, latest) = disk
                    .sector_stats(i)
                    .unwrap_or_else(|| (log::committed_slots(sector), log::latest_session(sector)));
                latest_session = latest_session.max(latest);
                let free = if i < log::SECTORS {
                    log::sector_free(disk_sectors, i)
                } else {
                    sector.iter().all(|&b| b == u8::MAX)
                };
                let kind = if free {
                    "FREE"
                } else if log::valid_header(sector).is_some() {
                    match log::stream(sector) {
                        Some(log::Stream::Pd) => "PD SEL2",
                        Some(log::Stream::Extrema) => "VI SEL2",
                        None if log::snapshots(sector) => "SNAPSHT",
                        None => "PD OLD",
                    }
                } else {
                    "UNKNOWN"
                };
                SectorInfo {
                    index: i + 1,
                    kind,
                    first_session: log::valid_header(sector).unwrap_or(0),
                    slots,
                    free,
                }
            })
            .collect();

        let mut status_txt = String::new();
        let mut vi_sessions = Vec::new();
        let mut pd_sessions = Vec::new();

        for (filename, csv) in read_disk_files(&disk) {
            if filename == "STATUS.TXT" {
                status_txt = csv;
                status_txt.truncate(status_txt.trim_end().len());
                continue;
            }
            let session = parse_session_from_csv(&csv)
                .or_else(|| parse_session_from_filename(&filename))
                .unwrap_or(0);
            if filename.starts_with("VI") {
                let rows = parse_vi_csv(&csv);
                let duration_ms = rows.last().map_or(0, |r| r.elapsed_ms);
                vi_sessions.push(StoredViSession {
                    summary: LogSessionSummary {
                        session,
                        stream: "vi",
                        filename,
                        row_count: rows.len(),
                        packet_count: 0,
                        duration_ms,
                        csv_bytes: csv.len(),
                    },
                    csv,
                    rows,
                });
            } else if filename.starts_with("PD") || filename.starts_with("LOG") {
                let rows = parse_pd_csv(&csv);
                let duration_ms = rows.last().map_or(0, |r| r.elapsed_ms);
                pd_sessions.push(StoredPdSession {
                    summary: LogSessionSummary {
                        session,
                        stream: "pd",
                        filename,
                        row_count: rows.len(),
                        packet_count: pd_packet_groups(&rows).count(),
                        duration_ms,
                        csv_bytes: csv.len(),
                    },
                    csv,
                    rows,
                    packets: OnceLock::new(),
                });
            }
        }

        let snapshots = extract_snapshots(&raw_sectors);

        Ok(Self {
            bytes: bytes.len(),
            latest_session,
            status_txt,
            sectors,
            snapshots,
            vi_sessions,
            pd_sessions,
        })
    }

    pub fn summary(&self) -> StorageSummary {
        let mut sessions: Vec<LogSessionSummary> = self
            .vi_sessions
            .iter()
            .map(|s| s.summary.clone())
            .chain(self.pd_sessions.iter().map(|s| s.summary.clone()))
            .collect();
        sessions.sort_by_key(|s| (s.session, s.stream));

        StorageSummary {
            firmware_version: FIRMWARE_VERSION,
            tool_commit: COMMIT.to_owned(),
            bytes: self.bytes,
            sector_count: self.sectors.len(),
            free_sectors: self.sectors.iter().filter(|s| s.free).count(),
            latest_session: self.latest_session,
            max_sessions: log::MAX_SESSIONS,
            status_txt: self.status_txt.clone(),
            sectors: self.sectors.clone(),
            snapshots: self.snapshots.iter().map(|s| s.summary.clone()).collect(),
            sessions,
        }
    }

    pub fn snapshot_webp(&mut self, index: usize, full: bool) -> Result<Vec<u8>> {
        let snap = self
            .snapshots
            .get_mut(index)
            .with_context(|| format!("snapshot {index} out of range"))?;
        if full {
            if let Some(cached) = &snap.full_webp {
                return Ok(cached.clone());
            }
            let canvas = snap
                .full
                .as_ref()
                .context("this snapshot has no full tall view")?;
            let encoded = canvas.to_webp()?;
            snap.full_webp = Some(encoded.clone());
            Ok(encoded)
        } else {
            if let Some(cached) = &snap.screen_webp {
                return Ok(cached.clone());
            }
            let canvas = snap
                .screen
                .as_ref()
                .context("this snapshot could not be rendered")?;
            let encoded = canvas.to_webp()?;
            snap.screen_webp = Some(encoded.clone());
            Ok(encoded)
        }
    }

    pub fn vi_rows(&self, session: u32) -> Option<&[ViRow]> {
        self.vi_sessions
            .iter()
            .find(|s| s.summary.session == session)
            .map(|s| s.rows.as_slice())
    }

    pub fn pd_packets(&self, session: u32) -> Option<&[PdPacket]> {
        self.pd_sessions
            .iter()
            .find(|s| s.summary.session == session)
            .map(|s| {
                s.packets
                    .get_or_init(|| decode_pd_packets(&s.rows))
                    .as_slice()
            })
    }

    pub fn pd_rows(&self, session: u32) -> Option<&[PdRow]> {
        self.pd_sessions
            .iter()
            .find(|s| s.summary.session == session)
            .map(|s| s.rows.as_slice())
    }

    pub fn csv_text(&self, filename: &str) -> Option<&str> {
        self.vi_sessions
            .iter()
            .find(|s| s.summary.filename == filename)
            .map(|s| s.csv.as_str())
            .or_else(|| {
                self.pd_sessions
                    .iter()
                    .find(|s| s.summary.filename == filename)
                    .map(|s| s.csv.as_str())
            })
    }
}

fn extract_snapshots(raw_sectors: &[&[u8]]) -> Vec<StoredSnapshot> {
    let segment = |sector: &[u8]| u32::from_le_bytes(sector[8..12].try_into().unwrap_or_default());
    let mut snap_sectors: Vec<&[u8]> = raw_sectors
        .iter()
        .copied()
        .filter(|sector| log::snapshots(sector))
        .collect();
    snap_sectors.sort_by_key(|sector| segment(sector));
    let raws = redraw::snapshot_raws(snap_sectors.into_iter().flat_map(log::snapshot_chunks));

    raws.iter()
        .enumerate()
        .map(|(index, raw)| {
            let name = format!("snapshot_{:03}", index + 1);
            let raw_version = raw.as_deref().and_then(redraw::raw_version);
            let saved_semver = raw_version
                .and_then(|v| v.split_whitespace().next())
                .filter(|v| !v.is_empty());
            let commit = raw
                .as_deref()
                .and_then(redraw::clean_commit)
                .map(str::to_owned);
            let version_matches = saved_semver.is_some_and(|v| v == FIRMWARE_VERSION);
            let mut warning = saved_semver.and_then(|v| {
                (v != FIRMWARE_VERSION).then(|| {
                    format!(
                        "Saved by firmware {v} (viewer is {FIRMWARE_VERSION}); layout may differ."
                    )
                })
            });

            let Some(saved) = raw.as_deref().and_then(Saved::parse) else {
                let damaged_warning = saved_semver
                    .filter(|&v| v != FIRMWARE_VERSION)
                    .map_or_else(
                        || "Damaged or unsupported snapshot format; skipped.".to_owned(),
                        |v| {
                            format!(
                                "Saved by firmware {v} (viewer is {FIRMWARE_VERSION}); snapshot format is unsupported."
                            )
                        },
                    );
                return StoredSnapshot {
                    summary: SnapshotSummary {
                        index,
                        name,
                        status: "damaged",
                        page_name: "Damaged",
                        version: raw_version.unwrap_or_default().to_owned(),
                        commit,
                        version_matches,
                        warning: Some(damaged_warning),
                        uptime_s: 0,
                        truncated: false,
                        has_full: false,
                        width: 0,
                        height: 0,
                        full_width: None,
                        full_height: None,
                        text: String::new(),
                    },
                    screen: None,
                    full: None,
                    screen_webp: None,
                    full_webp: None,
                };
            };

            let version = String::from_utf8_lossy(saved.version).into_owned();
            let page_name = redraw::page_name(&saved);
            let truncated = saved.flags & TRUNCATED != 0;

            let rendered = std::panic::catch_unwind(|| redraw::redraw(&saved));
            match rendered {
                Ok(Ok((screen, full, text))) => {
                    let (width, height) = screen.scaled_dimensions();
                    let full_dims = full.as_ref().map(Canvas::scaled_dimensions);
                    StoredSnapshot {
                        summary: SnapshotSummary {
                            index,
                            name,
                            status: "ok",
                            page_name,
                            version,
                            commit,
                            version_matches,
                            warning,
                            uptime_s: saved.uptime_s,
                            truncated,
                            has_full: full.is_some(),
                            width,
                            height,
                            full_width: full_dims.map(|(w, _)| w),
                            full_height: full_dims.map(|(_, h)| h),
                            text,
                        },
                        screen: Some(screen),
                        full,
                        screen_webp: None,
                        full_webp: None,
                    }
                }
                _ => {
                    if warning.is_none() {
                        warning = Some(
                            "Snapshot payload was damaged and could not be redrawn.".to_owned(),
                        );
                    }
                    StoredSnapshot {
                        summary: SnapshotSummary {
                            index,
                            name,
                            status: "damaged",
                            page_name,
                            version,
                            commit,
                            version_matches,
                            warning,
                            uptime_s: saved.uptime_s,
                            truncated,
                            has_full: false,
                            width: 0,
                            height: 0,
                            full_width: None,
                            full_height: None,
                            text: String::new(),
                        },
                        screen: None,
                        full: None,
                        screen_webp: None,
                        full_webp: None,
                    }
                }
            }
        })
        .collect()
}

/// Read only the status and CSV files from the charging log's virtual FAT12 disk.
fn read_disk_files(disk: &log::Disk<'_>) -> impl Iterator<Item = (String, String)> {
    let mut disk = disk.reader();
    let mut block = [0u8; log::BLOCK_BYTES];
    disk.read(0, &mut block);
    let cluster_blocks = u32::from(block[13]).max(1);
    let fat = u32::from(u16::from_le_bytes([block[14], block[15]]));
    let root = fat + u32::from(block[16]) * u32::from(u16::from_le_bytes([block[22], block[23]]));
    let root_blocks = (u16::from_le_bytes([block[17], block[18]]) as usize * 32)
        .div_ceil(log::BLOCK_BYTES) as u32;
    let data = root + root_blocks;

    let mut entries = Vec::new();
    for lba in root..data {
        disk.read(lba, &mut block);
        for entry in block.as_chunks::<32>().0 {
            if entry[0] == 0 || entry[0] == 0xe5 || entry[11] & 0x08 != 0 {
                continue;
            }
            let stem = std::str::from_utf8(&entry[..8]).unwrap_or("").trim_end();
            let ext = std::str::from_utf8(&entry[8..11]).unwrap_or("").trim_end();
            if ext != "CSV" && (stem, ext) != ("STATUS", "TXT") {
                continue;
            }
            let name = format!("{stem}.{ext}");
            let first_cluster = u32::from(u16::from_le_bytes([entry[26], entry[27]]));
            let size = u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]) as usize;
            entries.push((name, first_cluster, size));
        }
    }

    let mut fat_block = [0; log::BLOCK_BYTES];
    let mut fat_lba = None;
    entries.into_iter().map(move |(name, mut cluster, size)| {
        let mut remaining = size.div_ceil(log::BLOCK_BYTES) as u32;
        let mut bytes = Vec::with_capacity(size);
        while remaining != 0 && (2..0xff8).contains(&cluster) {
            let first = data + (cluster - 2) * cluster_blocks;
            let count = remaining.min(cluster_blocks);
            for lba in first..first + count {
                disk.read(lba, &mut block);
                let len = (size - bytes.len()).min(log::BLOCK_BYTES);
                bytes.extend_from_slice(&block[..len]);
            }
            remaining -= count;
            if remaining == 0 {
                break;
            }
            let offset = cluster as usize * 3 / 2;
            let [lo, hi] = [offset, offset + 1].map(|i| {
                let lba = fat + (i / log::BLOCK_BYTES) as u32;
                if fat_lba != Some(lba) {
                    disk.read(lba, &mut fat_block);
                    fat_lba = Some(lba);
                }
                fat_block[i % log::BLOCK_BYTES]
            });
            cluster = (u32::from(u16::from_le_bytes([lo, hi])) >> (cluster % 2 * 4)) & 0xfff;
        }
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());
        (name, text)
    })
}

// The meter emits unpadded or zero-padded numbers. Only pay for trimming
// on the fallback path for CSVs with whitespace around a field.
fn csv_number<T: FromStr>(field: &str) -> Option<T> {
    field.parse().or_else(|_| field.trim().parse()).ok()
}

fn parse_session_from_csv(csv: &str) -> Option<u32> {
    csv_number(csv.lines().nth(1)?.split(',').next()?)
}

fn parse_session_from_filename(name: &str) -> Option<u32> {
    name.get(2..6)?.parse().ok()
}

pub fn parse_vi_csv(csv: &str) -> Vec<ViRow> {
    let mut rows = Vec::new();
    for line in csv.lines().skip(1) {
        let mut fields = line.split(',');
        let (Some(_session), Some(at), Some(avg_mv), Some(avg_ma), Some(min_mv), Some(peak_ma)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        if let (Some(elapsed_ms), Some(avg_mv), Some(avg_ma), Some(min_mv), Some(peak_ma)) = (
            csv_number(at),
            csv_number(avg_mv),
            csv_number(avg_ma),
            csv_number(min_mv),
            csv_number(peak_ma),
        ) {
            rows.push(ViRow {
                elapsed_ms,
                avg_mv,
                avg_ma,
                min_mv,
                peak_ma,
            });
        }
    }
    rows
}

pub fn parse_pd_csv(csv: &str) -> Vec<PdRow> {
    let mut rows = Vec::new();
    for line in csv.lines().skip(1) {
        let mut fields = line.split(',');
        let (Some(_session), Some(at), Some(tag), Some(raw)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if let (Some(elapsed_ms), Some(tag), Some(raw_u32)) =
            (csv_number(at), csv_number(tag), csv_number(raw))
        {
            rows.push(PdRow {
                elapsed_ms,
                tag,
                raw_u32,
            });
        }
    }
    rows
}

// Headers (kind zero) start a packet even if the ID repeats. Markers stand alone.
fn pd_packet_groups(rows: &[PdRow]) -> impl Iterator<Item = &[PdRow]> {
    rows.chunk_by(|prev, next| {
        next.kind() != 0
            && prev.packet_id() == next.packet_id()
            && !prev.is_marker()
            && !next.is_marker()
    })
}

/// Group PD CSV word rows into packets and decode USB PD headers and offers
/// via `fusb302-pd`, `pd-message`, and `firmware-core::pd_spr`.
pub fn decode_pd_packets(rows: &[PdRow]) -> Vec<PdPacket> {
    pd_packet_groups(rows).map(decode_pd_packet).collect()
}

fn decode_pd_packet(group: &[PdRow]) -> PdPacket {
    let row = group[0]; // chunk_by never yields an empty group.
    let words: Vec<_> = group.iter().map(|r| r.raw_u32).collect();
    let (sop, message, summary) = if row.tag == log::PD_DROP_TAG {
        (
            "-",
            "RX Dropped".to_owned(),
            format!("{} events dropped", row.raw_u32),
        )
    } else if row.kind() == log::PD_STOP_KIND {
        (
            "-",
            "RX Stopped".to_owned(),
            format!("0x{:08x}", row.raw_u32),
        )
    } else {
        let word0 = row.raw_u32;
        let header = PdHeader(word0 as u16);
        let sop_code = ((word0 >> log::PD_SOP_SHIFT) & log::PD_SOP_MASK) as u8;
        let sop = sop_from_code(sop_code);
        let name = match sop {
            Ok(Sop::Partner) => "SOP",
            Ok(Sop::Cable) => "SOP'",
            Ok(Sop::CableDoublePrime) => "SOP''",
            Ok(Sop::Debug) => "SOP'_Dbg",
            Ok(Sop::DebugDoublePrime) => "SOP''_Dbg",
            Err(_) => "SOP?",
        };
        let msg_type = header.message_type();
        let message = match msg_type {
            // The web page filters by this name.
            MessageType::Control(ControlType::GoodCrc) => "GoodCRC".to_owned(),
            MessageType::Control(kind) => format!("{kind:?}"),
            MessageType::Data(kind) => format!("{kind:?}"),
            MessageType::Extended(kind) => format!("{kind:?}"),
        };
        (
            name,
            message,
            decode_pd_summary(header, sop.ok(), &words[1..]),
        )
    };
    PdPacket {
        elapsed_ms: row.elapsed_ms,
        packet_id: row.packet_id(),
        sop,
        message,
        summary,
        words,
    }
}

fn format_pdo(pdo: u32) -> String {
    match advertised(pdo) {
        Advertised::Fixed { mv, ma } => {
            format!("{:.1}V/{:.2}A", mv as f32 / 1000.0, ma as f32 / 1000.0)
        }
        Advertised::Pps {
            min_mv,
            max_mv,
            max_ma,
        } => format!(
            "PPS {:.1}-{:.1}V/{:.2}A",
            min_mv as f32 / 1000.0,
            max_mv as f32 / 1000.0,
            max_ma as f32 / 1000.0
        ),
        Advertised::Avs {
            min_mv,
            max_mv,
            ma_15v,
            ma_20v,
        } => format!(
            "SPR AVS {:.1}-{:.1}V ({:.2}A@15V/{:.2}A@20V)",
            min_mv as f32 / 1000.0,
            max_mv as f32 / 1000.0,
            ma_15v as f32 / 1000.0,
            ma_20v as f32 / 1000.0
        ),
        Advertised::EprAvs {
            min_mv,
            max_mv,
            pdp_w,
        } => format!(
            "EPR AVS {:.1}-{:.1}V/{pdp_w}W",
            min_mv as f32 / 1000.0,
            max_mv as f32 / 1000.0
        ),
        Advertised::Other => format!("0x{pdo:08x}"),
    }
}

// PD R3.3 V1.0 Table 6.60: SOP Status Present Input is byte 1 after the
// two-byte Extended Header. Cable Status has a different layout (Table 6.61).
fn status_vconn_powered(objects: &[u32]) -> bool {
    // Older SDBs end at byte 4 (Temperature Status); later fields are optional.
    const MIN_STATUS_BYTES: usize = 5;
    const VCONN_POWERED: u8 = 1 << 5;
    let Some(&first) = objects.first() else {
        return false;
    };
    let ext = ExtendedHeader(first as u16);
    !ext.request_chunk()
        && ext.chunk_number() == 0
        && ext.data_size() >= MIN_STATUS_BYTES
        && ext.data_size() + 2 <= size_of_val(objects)
        && first.to_le_bytes()[3] & VCONN_POWERED != 0
}

// PD R3.3 V1.0 Table 6.25: multiple Alert events can be set together.
const ALERT_EVENTS: &[(u32, &str)] = &[
    (1 << 31, "Extended Alert"),
    (1 << 30, "OVP"),
    (1 << 29, "Source Input Change"),
    (1 << 28, "Operating Condition Change"),
    (1 << 27, "OTP"),
    (1 << 26, "OCP"),
    (1 << 25, "Battery Status Change"),
    (1 << 15, "Update Power Capabilities"),
    (1 << 14, "Update Informational Capabilities"),
    (1 << 13, "Update Revision"),
    (1 << 12, "Update Discovery"),
];

fn decode_pd_summary(header: PdHeader, sop: Option<Sop>, objects: &[u32]) -> String {
    let revision = header.revision();
    let rev = match revision {
        Some(SpecRevision::Rev2) => "2.0",
        Some(SpecRevision::Rev3) => "3.x",
        None => "?",
    };
    let msg_id = header.message_id();
    let msg_type = header.message_type();
    let pd3 = revision == Some(SpecRevision::Rev3) && header.object_count() == objects.len();
    if pd3
        && matches!(sop, Some(Sop::Partner))
        && matches!(msg_type, MessageType::Extended(ExtendedType::Status))
        && status_vconn_powered(objects)
    {
        return format!("PD {rev} #{msg_id}: VCONN powered");
    }
    if let MessageType::Data(kind) = msg_type
        && !objects.is_empty()
    {
        match kind {
            DataType::SourceCapabilities | DataType::SinkCapabilities => {
                let parts: Vec<String> = objects.iter().copied().map(format_pdo).collect();
                return format!("PD {rev} #{msg_id}: {}", parts.join(", "));
            }
            DataType::Request | DataType::EprRequest => {
                let rdo = objects[0];
                // Object Position (Table 6.19), also when it is not a valid one.
                let pos = rdo >> 28;
                return format!("PD {rev} #{msg_id}: PDO #{pos} (0x{rdo:08x})");
            }
            DataType::Alert if pd3 && objects.len() == 1 => {
                let events: Vec<_> = ALERT_EVENTS
                    .iter()
                    .filter_map(|&(mask, name)| (objects[0] & mask != 0).then_some(name))
                    .collect();
                if !events.is_empty() {
                    return format!("PD {rev} #{msg_id}: {}", events.join(", "));
                }
            }
            DataType::Revision if pd3 && objects.len() == 1 => {
                // PD R3.3 V1.0 Table 6.31: exact revision, not the header's 3.x.
                let r = Revision::decode(objects[0]);
                return format!(
                    "PD {rev} #{msg_id}: R{}.{} V{}.{}",
                    r.major, r.minor, r.version_major, r.version_minor
                );
            }
            DataType::VendorDefined => {
                let svid = VdmHeader(objects[0]).svid();
                return format!("PD {rev} #{msg_id}: SVID 0x{svid:04x}");
            }
            _ => {}
        }
    }
    format!("PD {rev} #{msg_id} ({} obj)", objects.len())
}

#[cfg(test)]
mod tests {
    use super::{Archive, PdRow, decode_pd_packets};
    use firmware_core::buttons::Detail;
    use firmware_core::charging_log as log;
    use firmware_core::snapshot::Snapshot;

    fn put(dst: &mut [u8], words: [u32; 4]) {
        for (b, w) in dst[..16].as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *b = w.to_le_bytes();
        }
    }

    // "Hide GoodCRC" on the web page compares this exact name.
    #[test]
    fn goodcrc_keeps_the_name_that_the_web_page_filters() {
        let packets = decode_pd_packets(&[PdRow {
            elapsed_ms: 0,
            tag: 1 << log::PD_PACKET_ID_SHIFT,
            raw_u32: 0x0081 | (7 << log::PD_SOP_SHIFT),
        }]);
        assert_eq!(packets[0].message, "GoodCRC");
        assert_eq!(packets[0].summary, "PD 3.x #0 (0 obj)");
    }

    // A repeated header or a standalone marker must split even equal packet IDs.
    #[test]
    fn pd_packet_boundaries_preserve_markers_and_orphan_words() {
        let rows = [0, 1, 0, log::PD_DROP_TAG, 1, log::PD_STOP_KIND, 2].map(|tag| PdRow {
            elapsed_ms: 0,
            tag,
            raw_u32: tag,
        });
        let packets = decode_pd_packets(&rows);
        assert_eq!(packets.len(), 6);
        assert_eq!(packets[0].words, [0, 1]);
        assert_eq!(packets[2].message, "RX Dropped");
        assert_eq!(packets[4].message, "RX Stopped");
    }

    // Verify end-to-end parsing of a synthetic STORAGE.BIN containing
    // VI extrema, compressed PD packets, and a detail snapshot.
    #[test]
    fn archive_parses_logs_and_redraws_snapshot_webp() {
        let mut sectors = [[0xffu8; log::SECTOR]; log::SECTORS];

        // Fill the VI sector so CSV reads cross multiple FAT clusters and end mid-block.
        put(&mut sectors[0], log::header(1, 0, false));
        let (records, _) = sectors[0][log::HEADER..].as_chunks_mut::<{ log::RECORD }>();
        let vi_count = records.len();
        for (i, record) in records.iter_mut().enumerate() {
            let elapsed_ms = (i as u32 + 1) * 1000;
            put(
                record,
                log::extrema_record(elapsed_ms, 9000, 1500, 8950, 1620),
            );
        }

        // Sector 1: PD events session 1 (SOP token 7, PD 3.x SourceCapabilities with 2 PDOs)
        put(&mut sectors[1], log::header(1, 0, true));
        let mut pd = log::PdBlock::new(1);
        let word0 = 0x2181 | (7 << log::PD_SOP_SHIFT);
        assert!(pd.push(
            1500,
            1 << log::PD_PACKET_ID_SHIFT,
            &[word0, 0x0001_9096, 0x0002_d096]
        ));
        let mut words = [0; log::PD_BLOCK_WORDS];
        let n = pd.seal(&mut words).unwrap();
        for (dst, w) in sectors[1][log::HEADER..log::HEADER + 4 * n]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(words)
        {
            *dst = w.to_le_bytes();
        }

        // Sector 2: Snapshot
        let mut snap = Box::new(Snapshot::EMPTY);
        snap.start(Detail::Charger as u8, 0, 0, 42, "0.13.1");
        let mut section = [[b' '; 24]; 8];
        section[0][..7].copy_from_slice(b"CHARGER");
        section[1][..9].copy_from_slice(b"5V  3.00A");
        snap.section(&section);
        put(&mut sectors[2], log::snapshot_header(0));
        let mut at = log::HEADER;
        for (idx, chunk) in snap.chunks(log::PD_BLOCK).enumerate() {
            let mut blk = [0; log::PD_BLOCK_WORDS];
            let len = log::seal_snapshot(chunk, idx as u32, &mut blk).unwrap();
            for (dst, w) in sectors[2][at..at + 4 * len]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(blk)
            {
                *dst = w.to_le_bytes();
            }
            at += 4 * len;
        }

        let mut archive = Archive::parse(sectors.as_flattened()).unwrap();
        let summary = archive.summary();
        assert_eq!(summary.free_sectors, 2);
        assert_eq!(summary.sessions.len(), 2);
        let pd = &summary.sessions[0];
        assert_eq!((pd.stream, pd.packet_count, pd.row_count), ("pd", 1, 3));
        assert_eq!(archive.csv_text(&pd.filename).unwrap().len(), pd.csv_bytes);
        assert_eq!(summary.snapshots.len(), 1);
        assert_eq!(summary.snapshots[0].status, "ok");
        assert_eq!(summary.snapshots[0].page_name, "Charger Info");
        assert!(summary.snapshots[0].has_full);

        let webp = archive.snapshot_webp(0, false).unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");

        let full_webp = archive.snapshot_webp(0, true).unwrap();
        assert_eq!(&full_webp[..4], b"RIFF");

        let vi = archive.vi_rows(1).unwrap();
        assert_eq!(vi.len(), vi_count);
        for (i, row) in vi.iter().enumerate() {
            assert_eq!(row.elapsed_ms, (i as u32 + 1) * 1000);
        }
        assert!(archive.csv_text("VI000102.CSV").unwrap().ends_with("\r\n"));
        assert_eq!((vi[0].avg_mv, vi[0].peak_ma), (9000, 1620));

        let pd_packets = archive.pd_packets(1).unwrap();
        assert_eq!(pd_packets.len(), 1);
        assert_eq!(pd_packets[0].sop, "SOP");
        assert_eq!(pd_packets[0].message, "SourceCapabilities");
        assert!(pd_packets[0].summary.contains("PD 3.x"));
        assert!(pd_packets[0].summary.contains("5.0V/1.50A"));
        assert!(pd_packets[0].summary.contains("9.0V/1.50A"));
    }
}
