//! Generate a synthetic journal with the current logger and page renderers.
//! Charging traffic is simulated. The Charger and Cable fixtures recreate
//! scan results without using a meter export as an input.

use std::{cell::RefCell, fs, path::Path};

use anyhow::{Context, Result, ensure};
use firmware_core::charging_log as log;
use firmware_core::settings::{AfcFindings, FcpFindings, QcFindings, ScpFindings, Settings};
use firmware_core::snapshot::{self, Snapshot};
use log_viewer::storage::FIRMWARE_VERSION;
use pd_inspect::pd_cable::{self, Response};
use pd_inspect::pd_cable_modes::{Discovery, Extended, Status as DiscoveryStatus};
use pd_inspect::pd_partner::{Answer, PartnerInfo, Revision, SourceExtended, Status};
use pd_inspect::pd_svids::{Store, Svids};
use pd_message::header::{ControlType, DataType};
use pd_message::rdo::{ObjectPosition, Rdo, RequestFlags};
use pd_message::units::Milliamps;
use pd_message::{DataRole, Header, MAX_DATA_OBJECTS, MessageType, PowerRole, SpecRevision};
use qc_protocol::detect::Report;
use serde::Deserialize;
use single_wire_protocols::scp::{Capabilities, Step};

use super::{
    CableReport, CableStatus, Canvas, Detail, EPR_CAPABLE, Entry, Level, Observation, Reading, Rp,
    SPR_OBJECTS, SniffObservation, Supply, cable_sections, charger_scan, charger_sections, detail,
    fixed, overview_page, pd_detail, pps, session,
};

/// The demo contains a single charging session.
const SESSION: u32 = 1;
/// The journal's SOP token for a port partner, as decoded by `sop_from_code`.
const PARTNER_SOP: u32 = 7;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    session: ChargingSession,
    charger: Charger,
    cable: Cable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChargingSession {
    request_position: u8,
    request_ma: u16,
    negotiation_ms: [u32; 4],
    sample_interval_ms: u32,
    snapshot_sample: usize,
    min_dip_mv: u16,
    peak_margin_ma: i16,
    samples_mv_ma: Vec<(u16, i16)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Charger {
    spr_fixed_mv_ma: Vec<(u32, u32)>,
    pps_min_max_mv_ma: Option<[u32; 3]>,
    epr_fixed_mv_ma: Option<(u32, u32)>,
    pd_revision: [u8; 4],
    source_extended_bytes: Vec<u8>,
    source_status_bytes: Vec<u8>,
    #[serde(with = "QcReport")]
    quick_charge: Report,
    #[serde(with = "ScpRatings")]
    scp: Capabilities,
    fcp: Option<FcpRatings>,
    afc_detected: bool,
}

#[derive(Deserialize)]
#[serde(remote = "Report", deny_unknown_fields)]
struct QcReport {
    v9: bool,
    v12: bool,
    v20: bool,
    steps: bool,
}

#[derive(Deserialize)]
#[serde(remote = "Capabilities", deny_unknown_fields)]
struct ScpRatings {
    min_mv: u16,
    max_mv: u16,
    min_ma: u16,
    max_ma: u16,
    #[serde(deserialize_with = "decoded_step")]
    vstep_mv: Step,
    #[serde(deserialize_with = "decoded_step")]
    istep_ma: Step,
    max_power_dw: Option<u16>,
}

fn decoded_step<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Step, D::Error> {
    Ok(Step::Decoded(Option::<u16>::deserialize(d)?.unwrap_or(0)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FcpRatings {
    max_mv: u16,
    max_power_mw: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cable {
    pd_revision_code: u8,
    identity_vdos: Vec<String>,
    svid_vdos: Vec<String>,
    manufacturer_header: String,
    manufacturer_id_bytes: [u8; 4],
}

pub(super) fn write(path: &Path) -> Result<()> {
    let example: Example = serde_json::from_str(include_str!("example-storage.json"))
        .context("parsing example-storage.json")?;
    let charger = &example.charger;
    let demo = &example.session;
    ensure!(
        demo.snapshot_sample < demo.samples_mv_ma.len(),
        "snapshot_sample must index samples_mv_ma"
    );
    ensure!(
        charger
            .spr_fixed_mv_ma
            .first()
            .is_some_and(|&(mv, _)| mv == 5_000),
        "the first SPR profile must be fixed 5 V"
    );
    let current = demo
        .request_position
        .checked_sub(1)
        .and_then(|index| charger.spr_fixed_mv_ma.get(usize::from(index)))
        .context("request_position must select a fixed SPR profile")?
        .1;
    ensure!(
        demo.request_ma > 0 && u32::from(demo.request_ma) <= current,
        "request_ma must fit the selected profile"
    );

    let mut pdos: Vec<_> = charger
        .spr_fixed_mv_ma
        .iter()
        .map(|&(mv, ma)| fixed(mv, ma))
        .collect();
    if let Some([min, max, ma]) = charger.pps_min_max_mv_ma {
        pdos.push(pps(min, max, ma));
    }
    ensure!(pdos.len() <= SPR_OBJECTS, "too many SPR profiles");
    if charger.epr_fixed_mv_ma.is_some() {
        pdos[0] |= EPR_CAPABLE;
    }
    let (pd, observation) = pd_sector(demo, &pdos)?;
    let mut storage = Vec::with_capacity(log::SECTORS * log::SECTOR);
    for mut sector in [
        vi_sector(demo)?,
        pd,
        snapshot_sector(&example, &pdos, observation)?,
    ] {
        ensure!(
            sector.len() <= log::SECTOR,
            "example journal sector is full"
        );
        sector.resize(log::SECTOR, u8::MAX);
        storage.extend(sector);
    }
    ensure!(
        storage.len() <= log::SECTORS * log::SECTOR,
        "example journal is full"
    );
    storage.resize(log::SECTORS * log::SECTOR, u8::MAX);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    fs::write(path, storage).with_context(|| format!("writing {}", path.display()))
}

fn append(sector: &mut Vec<u8>, words: &[u32]) {
    sector.extend(words.iter().flat_map(|word| word.to_le_bytes()));
}

fn vi_sector(demo: &ChargingSession) -> Result<Vec<u8>> {
    let mut sector = Vec::new();
    append(&mut sector, &log::header(SESSION, 0, false));
    for (index, &(mv, ma)) in demo.samples_mv_ma.iter().enumerate() {
        let at = demo
            .sample_interval_ms
            .checked_mul(index as u32)
            .context("sample timestamp overflows")?;
        let record = log::extrema_record(
            at,
            mv,
            ma,
            mv.saturating_sub(demo.min_dip_mv),
            ma.saturating_add(demo.peak_margin_ma),
        );
        append(&mut sector, &record);
    }
    Ok(sector)
}

fn pd_sector(demo: &ChargingSession, pdos: &[u32]) -> Result<(Vec<u8>, Observation)> {
    let source = |kind, id| {
        Header::new(
            kind,
            id,
            PowerRole::Source,
            DataRole::Dfp,
            SpecRevision::Rev3,
        )
    };
    let caps =
        source(MessageType::Data(DataType::SourceCapabilities), 0).with_object_count(pdos.len());
    let request = Header::new(
        MessageType::Data(DataType::Request),
        0,
        PowerRole::Sink,
        DataRole::Ufp,
        SpecRevision::Rev3,
    )
    .with_object_count(1);
    let position = usize::from(demo.request_position)
        .checked_sub(1)
        .and_then(ObjectPosition::from_index)
        .context("request_position must be a PDO position")?;
    let rdo = Rdo::fixed(
        position,
        Milliamps(demo.request_ma.into()),
        RequestFlags::default(),
    );
    let accept = source(MessageType::Control(ControlType::Accept), 1);
    let ready = source(MessageType::Control(ControlType::PsRdy), 2);
    let packets: [(Header, &[u32]); 4] = [
        (caps, pdos),
        (request, &[rdo.0]),
        (accept, &[]),
        (ready, &[]),
    ];
    let mut block = log::PdBlock::new(SESSION);
    let mut sniff = SniffObservation::new();
    sniff.cc = Some(1);
    sniff.rp = Some(Rp::Current3A0);
    sniff.caps[..pdos.len()].copy_from_slice(pdos);
    sniff.caps_count = pdos.len() as u8;
    for (i, (at, (header, objects))) in demo.negotiation_ms.into_iter().zip(packets).enumerate() {
        let words = [u32::from(header.0) | (PARTNER_SOP << log::PD_SOP_SHIFT)];
        let words = [words.as_slice(), objects].concat();
        let tag = (i as u32 + 1) << log::PD_PACKET_ID_SHIFT;
        ensure!(block.push(at, tag, &words), "example PD block is full");
        let body: Vec<_> = objects.iter().flat_map(|word| word.to_le_bytes()).collect();
        let entry = Entry::classify(header.0, &body, pdos);
        if let Some(supply) = entry.supply {
            sniff.request = Some((entry.header, supply));
        }
        sniff.log.push(entry);
    }
    let mut observation = Observation::new();
    observation.pc13_high = Some(true);
    observation.sniff = Some(sniff);
    let mut sector = Vec::new();
    append(&mut sector, &log::header(SESSION, 0, true));
    let mut words = [0; log::PD_BLOCK_WORDS];
    let len = block
        .seal(&mut words)
        .context("compressing example PD block")?;
    append(&mut sector, &words[..len]);
    Ok((sector, observation))
}

fn draw_charger(canvas: &mut Canvas, charger: &Charger, pdos: &[u32]) -> Result<()> {
    let epr = charger.epr_fixed_mv_ma.map(|(mv, ma)| fixed(mv, ma));
    let mut observation = charger_scan(pdos, epr);
    let [major, minor, version_major, version_minor] = charger.pd_revision;
    observation.spr.as_mut().context("charger scan")?.partner = PartnerInfo {
        revision: Answer::Value(Revision {
            major,
            minor,
            version_major,
            version_minor,
        }),
        source_extended: Answer::Value(
            SourceExtended::decode(&charger.source_extended_bytes)
                .context("invalid source_extended_bytes")?,
        ),
        manufacturer: Answer::NotSupported,
        source_info: Answer::NotSupported,
        status: Answer::Value(
            Status::decode(&charger.source_status_bytes).context("invalid source_status_bytes")?,
        ),
        status_reads: 1,
        ..PartnerInfo::PENDING
    };
    let findings = Settings {
        qc_findings: Some(QcFindings::Detected(charger.quick_charge)),
        scp_findings: Some(ScpFindings::Confirmed),
        scp_ratings: Some(charger.scp),
        fcp_findings: charger.fcp.as_ref().map(|fcp| FcpFindings::Detected {
            max_mv: fcp.max_mv,
            max_power_mw: fcp.max_power_mw,
        }),
        afc_findings: charger.afc_detected.then_some(AfcFindings::Detected),
        ..Settings::default()
    };
    detail(
        canvas,
        Detail::Charger,
        false,
        charger_sections(observation, findings),
        0,
    );
    Ok(())
}

fn decode_vdos(words: &[String]) -> Result<[u32; MAX_DATA_OBJECTS]> {
    ensure!(
        words.len() <= MAX_DATA_OBJECTS,
        "too many VDOs in one message"
    );
    let mut decoded = [0; MAX_DATA_OBJECTS];
    for (word, out) in words.iter().zip(&mut decoded) {
        *out = u32::from_str_radix(word, 16).with_context(|| format!("invalid VDO: {word}"))?;
    }
    Ok(decoded)
}

fn draw_cable(canvas: &mut Canvas, cable: &Cable, pdos: &[u32]) -> Result<()> {
    let mut observation = session(pdos, Supply::Fixed, 5_000, 3_000);
    let spr = observation.spr.as_mut().context("cable scan")?;
    let objects = decode_vdos(&cable.identity_vdos).context("identity_vdos")?;
    let count = cable.identity_vdos.len();
    ensure!(
        matches!(
            pd_cable::decode(&objects[..count], cable.pd_revision_code),
            Ok(Response::Identity(_))
        ),
        "identity_vdos must contain a cable Discover Identity ACK"
    );
    spr.cable_report = Some(CableReport {
        status: CableStatus::Identity,
        objects,
        count: count as u8,
        revision: cable.pd_revision_code,
    });

    let svids = RefCell::new(Svids::EMPTY);
    let svid_objects = decode_vdos(&cable.svid_vdos).context("svid_vdos")?;
    let progress = svids
        .response(&svid_objects[..cable.svid_vdos.len()])
        .context("invalid Discover SVIDs reply")?;
    let mut discovery = Discovery {
        status: progress.status,
        count: progress.count,
        svid_objects,
        svid_count: cable.svid_vdos.len() as u8,
        manufacturer: Extended {
            status: DiscoveryStatus::Ack,
            header: u16::from_str_radix(&cable.manufacturer_header, 16)
                .context("invalid manufacturer_header")?,
            count: cable.manufacturer_id_bytes.len() as u8,
            ..Extended::EMPTY
        },
        ..Discovery::EMPTY
    };
    discovery.manufacturer.data[..cable.manufacturer_id_bytes.len()]
        .copy_from_slice(&cable.manufacturer_id_bytes);
    spr.cable_modes = discovery;

    detail(
        canvas,
        Detail::Cable,
        false,
        cable_sections(observation, &svids),
        0,
    );
    Ok(())
}

fn snapshot_sector(example: &Example, pdos: &[u32], observation: Observation) -> Result<Vec<u8>> {
    let demo = &example.session;
    let peaks: Vec<_> = demo.samples_mv_ma[..=demo.snapshot_sample]
        .iter()
        .map(|&(mv, ma)| Reading {
            mv: mv.into(),
            ma: ma.into(),
        })
        .collect();
    let current = peaks[demo.snapshot_sample];
    let version = format!("{FIRMWARE_VERSION} (synthetic)");
    let mut sector = Vec::new();
    append(&mut sector, &log::snapshot_header(0));
    let detail_flags = snapshot::SCROLLING | ((Level::Page as u8) << snapshot::LEVEL_SHIFT);
    for (page, flags) in [
        (snapshot::NOT_DETAIL, snapshot::PASSTHROUGH),
        (Detail::Pd as u8, snapshot::PASSTHROUGH | detail_flags),
        (Detail::Charger as u8, detail_flags),
        (Detail::Cable as u8, detail_flags),
    ] {
        let mut snap = Box::new(Snapshot::EMPTY);
        snap.start(
            page,
            flags,
            0,
            demo.snapshot_sample as u32 * demo.sample_interval_ms / 1_000,
            &version,
        );
        let mut canvas = Canvas::new();
        canvas.1 = Some(snap);
        match page {
            snapshot::NOT_DETAIL => overview_page(&mut canvas, &observation, current, &peaks, true),
            page if page == Detail::Pd as u8 => pd_detail(&mut canvas, observation, true),
            page if page == Detail::Charger as u8 => {
                draw_charger(&mut canvas, &example.charger, pdos)?
            }
            _ => draw_cable(&mut canvas, &example.cable, pdos)?,
        }
        let snapshot = canvas.1.context("rendering example snapshot")?;
        let mut words = [0; log::PD_BLOCK_WORDS];
        for (i, raw) in snapshot.chunks(log::PD_BLOCK).enumerate() {
            let len = log::seal_snapshot(raw, i as u32, &mut words)
                .context("compressing example snapshot")?;
            append(&mut sector, &words[..len]);
        }
    }
    Ok(sector)
}
