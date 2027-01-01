//! Page snapshot values: the inputs a page renderer drew from, saved so a PC
//! can call the same renderer and get the same pixels. Each `record_*` runs
//! at the start of its renderer while a snapshot is taken; the logger build
//! links this module into the upper code region. The PC tool reads them back
//! in the same order.

use super::*;
use firmware_core::buttons::SettingsFocus;
use firmware_core::energy::Totals;
use firmware_core::lines::LineVoltages;
use firmware_core::settings::{EnergyMemory, Settings};
use firmware_core::snapshot::{Snapshot, Values};

/// Value kinds: which renderer drew from the fields after them.
pub const METER: u8 = 1;
pub const BADGE: u8 = 2;
pub const LINES: u8 = 3;
pub const ENERGY: u8 = 4;
pub const FIXED: u8 = 5;
pub const PPS: u8 = 6;
pub const AVS: u8 = 7;
pub const SETTINGS: u8 = 8;
/// Kinds `ui::control_values` records.
pub const QC2: u8 = 9;
pub const QC3: u8 = 10;
pub const PROBE: u8 = 11;
pub const SCP: u8 = 12;
pub const FCP: u8 = 13;
pub const AFC: u8 = 14;
pub const CALIBRATION: u8 = 15;

pub(super) fn reading(values: &mut Values, reading: Option<Reading>) {
    let Reading { mv, ma } = reading.unwrap_or_default();
    values.u8(reading.is_some() as u8).u32(mv).u32(ma as u32);
}

fn supply(values: &mut Values, supply: Option<Supply>) {
    let Supply { mv, ma, kind } = supply.unwrap_or_default();
    values
        .u8(supply.is_some() as u8)
        .u16(mv)
        .u16(ma)
        .u8(kind as u8);
}

/// A protocol as a tag, a small field and two 16-bit fields; `None` options
/// are 0, which no reported revision or output voltage is.
fn protocol(values: &mut Values, protocol: Protocol) {
    let (tag, x, a, b) = match protocol {
        Protocol::Unknown => (0, 0, 0, 0),
        Protocol::TypeC { ma } => (1, 0, ma, 0),
        Protocol::PdOffer => (2, 0, 0, 0),
        Protocol::Pd { revision, mv, ma } => (3, revision.unwrap_or(0), mv, ma),
        Protocol::Pps { mv, ma } => (4, 0, mv, ma),
        Protocol::Avs { mv, ma } => (5, 0, mv, ma),
        Protocol::Qc2 { mv } => (6, 0, mv, 0),
        Protocol::Qc3 { mv } => (7, 0, mv.unwrap_or(0), 0),
        Protocol::ScpDetected => (8, 0, 0, 0),
        Protocol::Scp { mv, ma } => (9, 0, mv, ma),
        Protocol::SingleWire => (10, 0, 0, 0),
        Protocol::Fcp { mv } => (11, 0, mv.unwrap_or(0), 0),
        Protocol::DrivenScp { mv } => (12, 0, mv.unwrap_or(0), 0),
        Protocol::Afc { mv } => (13, 0, mv, 0),
        Protocol::Dcp(dcp) => (14, dcp as u8, 0, 0),
        Protocol::Bc12 => (15, 0, 0, 0),
        Protocol::PdTraffic => (16, 0, 0, 0),
    };
    values.u8(tag).u8(x).u16(a).u16(b);
}

#[inline(never)]
pub fn record_meter(snapshot: &mut Snapshot, meter: &Meter) {
    let mut values = Values::new(METER);
    reading(&mut values, meter.reading);
    values
        .u32(meter.peaks.mv)
        .u32(meter.peaks.ma)
        .u32(meter.peaks.mw);
    protocol(&mut values, meter.protocol);
    values
        .u8(meter.cc.unwrap_or(0))
        .u8(meter.flipped as u8)
        .u16(meter.alive.into_storage())
        .u32(meter.pulses)
        .u8(meter.reset_hold);
    snapshot.values(&values);
}

#[inline(never)]
pub fn record_badge(snapshot: &mut Snapshot, badge: &str) {
    snapshot.values(Values::new(BADGE).text(badge));
}

#[inline(never)]
pub fn record_lines(snapshot: &mut Snapshot, lines: Option<LineVoltages>) {
    let l = lines.unwrap_or_default();
    snapshot.values(
        Values::new(LINES)
            .u8(lines.is_some() as u8)
            .u16(l.dp_mv)
            .u16(l.dm_mv)
            .u16(l.cc1_mv)
            .u16(l.cc2_mv),
    );
}

#[inline(never)]
pub fn record_energy(
    snapshot: &mut Snapshot,
    totals: Totals,
    memory: EnergyMemory,
    save_status: firmware_core::energy_store::Status,
    reset_hold: u8,
) {
    snapshot.values(
        Values::new(ENERGY)
            .u64(totals.ma_ms)
            .u64(totals.uw_ms)
            .u64(totals.elapsed_ms)
            .u8(memory as u8)
            .u8(save_status as u8)
            .u8(reset_hold),
    );
}

/// An offer, then the page's own fields after it.
#[inline(never)]
pub fn record_offer(snapshot: &mut Snapshot, kind: u8, offer: &Offer, page: &[u8]) {
    let mut values = Values::new(kind);
    values
        .u8(offer.session as u8)
        .u8(offer.quick_charge as u8)
        .text(offer.pd_notice.unwrap_or(""))
        .u8(offer.fixed_count as u8);
    for profile in offer.fixed() {
        values.u16(profile.mv).u16(profile.ma);
    }
    values.u8(offer.pps_count as u8);
    for range in offer.pps() {
        values.u16(range.min_mv).u16(range.max_mv).u16(range.max_ma);
    }
    values.u8(offer.avs_count as u8);
    for range in offer.avs() {
        values
            .u16(range.min_mv)
            .u16(range.max_mv)
            .u16(range.ma_15v)
            .u16(range.ma_20v)
            .u16(range.pdp_w.unwrap_or(0));
    }
    supply(&mut values, offer.preview);
    supply(&mut values, offer.contract);
    values.bytes(page);
    snapshot.values(&values);
}

/// A PPS or AVS page's own fields: the focus byte and the live reading.
#[inline(never)]
pub fn record_selector(
    snapshot: &mut Snapshot,
    kind: u8,
    offer: &Offer,
    focus: u8,
    live: Option<Reading>,
) {
    // `Values::new` puts `focus` first, before the reading.
    let mut page = Values::new(focus);
    reading(&mut page, live);
    record_offer(snapshot, kind, offer, page.as_bytes());
}

#[inline(never)]
pub fn record_settings(
    snapshot: &mut Snapshot,
    settings: Settings,
    focus: SettingsFocus,
    save_status: firmware_core::settings::SaveStatus,
    reset_hold: u8,
) {
    let focus = match focus {
        SettingsFocus::Row(item) => item as u8,
        SettingsFocus::Brightness => 0x80,
        SettingsFocus::Rotation => 0x81,
        SettingsFocus::EnergyMemory => 0x82,
        SettingsFocus::TimerMode => 0x83,
        SettingsFocus::ScreenTimeout => 0x84,
        // Drawn by their own pages, not the settings list.
        _ => return,
    };
    let calibration = settings.calibration;
    snapshot.values(
        Values::new(SETTINGS)
            .u8(settings.brightness)
            .u8(settings.rotation as u8)
            .u8(settings.energy_memory as u8)
            .u8(settings.timer_mode as u8)
            .u8(settings.screen_timeout as u8)
            .u32(calibration.zero_ua as u32)
            .u32(calibration.current_ppm as u32)
            .u32(calibration.voltage_ppm as u32)
            .u8(focus)
            .u8(save_status as u8)
            .u8(reset_hold),
    );
}
