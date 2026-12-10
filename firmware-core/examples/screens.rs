//! Draws the documentation screenshots using the firmware's page code from
//! `firmware/src`. Values come from meter photos where available; some screens
//! use illustrative values or states.
//!
//! `cargo run -p firmware-core --example screens --features logger --locked -- <directory>`
//! writes lossless WebPs with the release firmware's Charging Logs UI.
//!
//! `... -- snapshots <STORAGE.BIN> <directory>` redraws the page snapshots
//! saved on a meter instead, as a WebP and a text file each. Add
//! `--commit <hash>` to select only snapshots from that firmware commit.

use std::convert::Infallible;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;

use anyhow::{Context, Result};
use embedded_graphics::pixelcolor::{Rgb565, Rgb888};
use embedded_graphics::prelude::*;
use firmware_core::buttons::{
    Detail, Level, Navigation, Page, QcOffer, RippleFocus, SettingsFocus, Tab,
};
use firmware_core::calibration::{Calibration, Quantity, Step, Wizard};
use firmware_core::energy::Totals;
use firmware_core::panel::{HEIGHT, WIDTH};
use firmware_core::pd_cable::{CableReport, CableStatus};
use firmware_core::pd_cable_modes::{Discovery, Status as ModesStatus};
use firmware_core::pd_rx::{AdvertisedPdo, Advertisements};
use firmware_core::pd_sniff::{Entry, Rp};
use firmware_core::pd_spr::{EPR_OBJECTS, EprOffer, SPR_OBJECTS, Supply};
use firmware_core::pd_svids::{Progress, Store};
use firmware_core::power_history::{GraphTrace, GraphWindow, History, Sample};
use firmware_core::ripple::{self, PeakHistory, SAMPLE_COUNT, Scale, Timebase};
use firmware_core::settings::{EnergyMemory, Settings};
use firmware_core::snapshot::{self, Snapshot};
use firmware_core::spectrum::Spectrum;
use image_webp::{ColorType, WebPEncoder};
use qc_protocol::detect::{Outcome, Report};
use qc_protocol::qc2::Voltage;
use u8g2_fonts::{FontRenderer, fonts};

/// The firmware's page code. A directory path keeps `pd`'s own submodules
/// where the firmware has them. Each page here uses only some of it.
#[path = "../../firmware/src"]
#[allow(dead_code, unused_imports)]
mod firmware {
    pub mod pd;
    pub mod protocol;
    pub mod render;
    pub mod ui;
}
use firmware::pd::{Observation, Phase, SniffObservation, SprObservation};
use firmware::protocol::{Sources, identify};
use firmware::render::{Counters, system_lines};
use firmware::ui::{self, Header, MAX_OBJECTS, Meter, Peaks, Qc2, Qc3, QcMode, Reading};
use firmware::{pd, render};

/// Stand-ins for the firmware modules the page code names: the same types,
/// without the hardware around them.
mod line_adc {
    /// Internal reference in mV, as `firmware/src/line_adc.rs` sets it.
    pub const REFERENCE_MV: u16 = 1083;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct LineVoltages {
        pub dp_mv: u16,
        pub dm_mv: u16,
        pub cc1_mv: u16,
        pub cc2_mv: u16,
    }
}
#[path = "../../firmware/src/single_wire_drive/status.rs"]
#[allow(dead_code)]
mod single_wire_drive;
mod qc_drive {
    use qc_protocol::detect::{Outcome, Report, Stage};
    use qc_protocol::qc2::{Failure, Voltage};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        #[default]
        Off,
        Entering,
        Failed(Failure),
        Active(Voltage, Option<Outcome>),
        Stepping(u16),
        Detecting(Stage),
        Detected(Report),
        Scp(u8, crate::single_wire_drive::Status),
        Fcp(u8, crate::single_wire_drive::Status),
        Afc(u8, crate::single_wire_drive::Status),
    }
}
mod energy_store {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        Ready,
        Occupied,
        SaveFailed,
    }
}
mod settings_store {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[allow(dead_code)]
    pub enum Status {
        #[default]
        Saved,
        NoSpace,
        WriteFailed,
    }
}
use line_adc::LineVoltages;

#[cfg(feature = "logger")]
/// Page snapshot values read back in the order `ui::values` wrote them,
/// and the page drawn from them with the meter's own renderer.
mod values {
    use super::firmware::ui::{
        self, AvsRange, Header, Kind, Meter, Offer, Peaks, PpsRange, Protocol, Reading, Supply,
        values,
    };
    use super::line_adc::LineVoltages;
    use super::single_wire_drive::{
        Adapter as WireAdapter, Failure as Failure1, Output as WireOutput, Status as WireStatus,
    };
    use super::{Infallible, QcStatus};
    use embedded_graphics::pixelcolor::Rgb565;
    use firmware_core::buttons::{
        Detail, Level, MAX_TABS, PpsFocus, Qc2Choice, QcOffer, SettingsFocus, Tab,
    };
    use firmware_core::calibration::Calibration;
    use firmware_core::dcp::Dcp;
    use firmware_core::energy::Totals;
    use firmware_core::settings::ScpFindings;
    use firmware_core::settings::{EnergyMemory, Item, Settings};
    use firmware_core::snapshot::Reader;
    use qc_protocol::detect::{Outcome, Report, Stage};
    use qc_protocol::qc2::{Failure, Voltage};
    use ui::{Qc2, Qc3, QcMode};

    fn flag(r: &mut Reader<'_>) -> Option<bool> {
        Some(r.u8()? != 0)
    }

    fn reading(r: &mut Reader<'_>) -> Option<Option<Reading>> {
        let some = flag(r)?;
        let reading = Reading {
            mv: r.u32()?,
            ma: r.u32()? as i32,
        };
        Some(some.then_some(reading))
    }

    fn supply(r: &mut Reader<'_>) -> Option<Option<Supply>> {
        let some = flag(r)?;
        let (mv, ma) = (r.u16()?, r.u16()?);
        let kind = *[Kind::Fixed, Kind::Pps, Kind::Avs].get(usize::from(r.u8()?))?;
        Some(some.then_some(Supply { mv, ma, kind }))
    }

    /// Leaked, as the renderers take `'static` notices; the PC tool draws a
    /// few pages and exits.
    fn text(r: &mut Reader<'_>) -> Option<&'static str> {
        let text = String::from_utf8_lossy(r.text()?).into_owned();
        Some(Box::leak(text.into_boxed_str()))
    }

    fn protocol(r: &mut Reader<'_>) -> Option<Protocol> {
        let (tag, x, a, b) = (r.u8()?, r.u8()?, r.u16()?, r.u16()?);
        let option = (a != 0).then_some(a);
        Some(match tag {
            0 => Protocol::Unknown,
            1 => Protocol::TypeC { ma: a },
            2 => Protocol::PdOffer,
            3 => Protocol::Pd {
                revision: (x != 0).then_some(x),
                mv: a,
                ma: b,
            },
            4 => Protocol::Pps { mv: a, ma: b },
            5 => Protocol::Avs { mv: a, ma: b },
            6 => Protocol::Qc2 { mv: a },
            7 => Protocol::Qc3 { mv: option },
            8 => Protocol::ScpDetected,
            9 => Protocol::Scp { mv: a, ma: b },
            10 => Protocol::SingleWire,
            11 => Protocol::Fcp { mv: option },
            12 => Protocol::DrivenScp { mv: option },
            13 => Protocol::Afc { mv: a },
            14 => Protocol::Dcp(
                *[Dcp::Divider1, Dcp::Divider2, Dcp::Divider3, Dcp::Bias1V2].get(usize::from(x))?,
            ),
            15 => Protocol::Bc12,
            _ => return None,
        })
    }

    fn offer(r: &mut Reader<'_>) -> Option<Offer> {
        let mut offer = Offer::default();
        offer.session = flag(r)?;
        offer.quick_charge = flag(r)?;
        let notice = text(r)?;
        offer.pd_notice = (!notice.is_empty()).then_some(notice);
        for _ in 0..r.u8()? {
            offer.push_fixed(r.u16()?, r.u16()?);
        }
        for _ in 0..r.u8()? {
            offer.push_pps(PpsRange {
                min_mv: r.u16()?,
                max_mv: r.u16()?,
                max_ma: r.u16()?,
            });
        }
        for _ in 0..r.u8()? {
            offer.push_avs(AvsRange {
                min_mv: r.u16()?,
                max_mv: r.u16()?,
                ma_15v: r.u16()?,
                ma_20v: r.u16()?,
                pdp_w: Some(r.u16()?).filter(|w| *w != 0),
            });
        }
        offer.preview = supply(r)?;
        offer.contract = supply(r)?;
        Some(offer)
    }

    fn tab(kind: u8) -> Option<Tab> {
        Some(match kind {
            values::METER => Tab::Overview,
            values::LINES => Tab::Lines,
            values::ENERGY => Tab::Energy,
            values::FIXED => Tab::Fixed,
            values::PPS => Tab::Pps,
            values::AVS => Tab::Avs,
            values::QC2 => Tab::Qc2,
            values::QC3 => Tab::Qc3,
            values::SCP => Tab::Scp,
            values::FCP => Tab::Fcp,
            values::AFC => Tab::Afc,
            _ => return None,
        })
    }

    /// A fieldless option saved as `1 +` its value.
    fn option(r: &mut Reader<'_>) -> Option<Option<u8>> {
        Some(r.u8()?.checked_sub(1))
    }

    fn qc_mode(r: &mut Reader<'_>) -> Option<QcMode> {
        [QcMode::Plain, QcMode::Pd, QcMode::Silent]
            .get(usize::from(r.u8()?))
            .copied()
    }

    fn voltage(code: u8) -> Option<Voltage> {
        [Voltage::V5, Voltage::V9, Voltage::V12, Voltage::V20]
            .get(usize::from(code))
            .copied()
    }

    fn qc_status(r: &mut Reader<'_>) -> Option<QcStatus> {
        let (tag, x, mv) = (r.u8()?, r.u8()?, r.u16()?);
        Some(match tag {
            0 => QcStatus::Off,
            1 => QcStatus::Entering,
            2 => QcStatus::Failed(*[Failure::NotDcp, Failure::NoEntry].get(usize::from(x))?),
            3 => QcStatus::Active(
                voltage(x)?,
                match u8::try_from(mv).ok()?.checked_sub(1) {
                    None => None,
                    Some(o) => Some(
                        *[Outcome::Waiting, Outcome::Followed, Outcome::Ignored]
                            .get(usize::from(o))?,
                    ),
                },
            ),
            4 => QcStatus::Stepping(mv),
            5 => QcStatus::Detecting(Stage::Continuous),
            6 => QcStatus::Detecting(Stage::StepUp(x)),
            7 => QcStatus::Detecting(Stage::Back),
            8 => QcStatus::Detecting(Stage::Fixed(voltage(x)?)),
            _ => return None,
        })
    }

    fn qc_offer(r: &mut Reader<'_>) -> Option<QcOffer> {
        let bits = r.u8()?;
        if bits & 1 == 0 {
            return Some(QcOffer::default());
        }
        let bit = |n: u8| bits & 1 << n != 0;
        Some(super::offer_from(Report {
            v9: bit(1),
            v12: bit(2),
            v20: bit(3),
            steps: bit(4),
        }))
    }

    fn lines(r: &mut Reader<'_>) -> Option<Option<LineVoltages>> {
        let some = flag(r)?;
        let lines = LineVoltages {
            dp_mv: r.u16()?,
            dm_mv: r.u16()?,
            cc1_mv: r.u16()?,
            cc2_mv: r.u16()?,
        };
        Some(some.then_some(lines))
    }

    fn wire_error(code: u8) -> Option<single_wire_protocols::Error<Infallible>> {
        use single_wire_protocols::Error;
        [
            Error::Timing,
            Error::Timeout,
            Error::Framing,
            Error::Parity,
            Error::Crc,
            Error::Nack,
            Error::Ack,
            Error::NotScp,
            Error::NotFcp,
        ]
        .get(usize::from(code))
        .copied()
    }

    fn wire_failure(code: u8) -> Option<Failure1> {
        use single_wire_protocols::control::{ControlError, RequestError};
        Some(match (code >> 4, code & 0xf) {
            (0, kind) => *[
                Failure1::Entry,
                Failure1::DriveLevel,
                Failure1::Vbus,
                Failure1::Clock,
                Failure1::Silent,
            ]
            .get(usize::from(kind))?,
            (1, error) => Failure1::Wire(wire_error(error)?),
            (2, error) => Failure1::Control(ControlError::Wire(wire_error(error)?)),
            (3, 0) => Failure1::Control(ControlError::Request(RequestError::Range)),
            (3, 1) => Failure1::Control(ControlError::Readback),
            (3, 2) => Failure1::Control(ControlError::Protection),
            _ => return None,
        })
    }

    /// A single-wire status. The pages never draw a detected adapter or an
    /// output from it, so stand-ins fill those.
    fn wire_status(r: &mut Reader<'_>, adapter: Option<WireAdapter>) -> Option<Option<WireStatus>> {
        let (tag, failure) = (r.u8()?, r.u8()?);
        let output = WireOutput::Afc(single_wire_protocols::afc::Voltage::V5);
        Some(Some(match tag {
            0 => return Some(None),
            1 => WireStatus::Entering,
            2 => WireStatus::Reading,
            3 => WireStatus::Detected(
                adapter.unwrap_or(WireAdapter::Afc(single_wire_protocols::afc::Adapter)),
            ),
            4 | 5 => WireStatus::Output {
                output,
                applied: tag == 5,
            },
            6 => WireStatus::Stopping,
            7 => WireStatus::Stopped,
            8 => WireStatus::Failed(wire_failure(failure)?),
            _ => return None,
        }))
    }

    fn scp_adapter(r: &mut Reader<'_>) -> Option<Option<single_wire_protocols::scp::Adapter>> {
        use single_wire_protocols::scp::{Adapter, Capabilities, Modes};
        let modes = option(r)?;
        let has_cap = flag(r)?;
        let nonzero = |v: u16| (v != 0).then_some(v);
        let cap = Capabilities {
            min_mv: r.u16()?,
            max_mv: r.u16()?,
            min_ma: r.u16()?,
            max_ma: r.u16()?,
            vstep_mv: nonzero(r.u16()?),
            istep_ma: nonzero(r.u16()?),
            max_power_dw: nonzero(r.u16()?),
        };
        let Some(modes) = modes else {
            return Some(None);
        };
        Some(Some(Adapter {
            modes: *[Modes::LowVoltage, Modes::HighVoltage, Modes::Both].get(usize::from(modes))?,
            type0: None,
            type1: None,
            capabilities: has_cap.then_some(cap),
        }))
    }

    /// The FCP and AFC tabs' shared fields, after the mode, probing flag,
    /// preview and request; the status last.
    fn wire_page(r: &mut Reader<'_>) -> Option<(QcMode, bool, Option<usize>, Option<u16>)> {
        let mode = qc_mode(r)?;
        let probing = flag(r)?;
        let preview = option(r)?.map(usize::from);
        let request = Some(r.u16()?).filter(|mv| *mv != 0);
        Some((mode, probing, preview, request))
    }

    /// Draw the page one values entry of `kind` describes, under the header
    /// the meter showed; `None` for unknown or short values.
    pub fn redraw<D: ui::Target>(
        target: &mut D,
        kind: u8,
        mut r: Reader<'_>,
        level: Level,
        passthrough: bool,
    ) -> Option<()> {
        let mut tabs = [Tab::default(); MAX_TABS];
        // The probe saves the tab it shows on first.
        let shown = match kind {
            values::PROBE => Some(
                *[Tab::Qc2, Tab::Qc3, Tab::detail(Detail::Charger)].get(usize::from(r.u8()?))?,
            ),
            _ => tab(kind),
        };
        let header = match shown {
            Some(shown) => {
                let group = shown.group();
                let mut count = 0;
                for (slot, tab) in tabs.iter_mut().zip(group.available(passthrough)) {
                    *slot = tab;
                    count += 1;
                }
                Header::Tabs {
                    tabs: &tabs[..count],
                    current: tabs[..count].iter().position(|tab| tab.same(shown))?,
                    group: group.position(passthrough),
                    level,
                    passthrough,
                }
            }
            None => Header::Settings,
        };
        let r = &mut r;
        match kind {
            values::METER => {
                let meter = Meter {
                    reading: reading(r)?,
                    peaks: Peaks {
                        mv: r.u32()?,
                        ma: r.u32()?,
                        mw: r.u32()?,
                    },
                    protocol: protocol(r)?,
                    cc: Some(r.u8()?).filter(|cc| *cc != 0),
                    flipped: flag(r)?,
                    alive: Rgb565::from(embedded_graphics::pixelcolor::raw::RawU16::new(r.u16()?)),
                    pulses: r.u32()?,
                    reset_hold: r.u8()?,
                };
                ui::draw_meter(target, &header, &meter);
            }
            values::BADGE => ui::logger::draw_recording_badge(target, text(r)?),
            values::LINES => {
                let some = flag(r)?;
                let lines = LineVoltages {
                    dp_mv: r.u16()?,
                    dm_mv: r.u16()?,
                    cc1_mv: r.u16()?,
                    cc2_mv: r.u16()?,
                };
                ui::draw_lines(target, &header, some.then_some(lines));
            }
            values::ENERGY => {
                use crate::energy_store::Status;
                let totals = Totals {
                    ma_ms: r.u64()?,
                    uw_ms: r.u64()?,
                    elapsed_ms: r.u64()?,
                };
                let memory = *EnergyMemory::ALL.get(usize::from(r.u8()?))?;
                let status = *[Status::Ready, Status::Occupied, Status::SaveFailed]
                    .get(usize::from(r.u8()?))?;
                ui::draw_energy(target, &header, totals, memory, status, r.u8()?);
            }
            values::FIXED => {
                let offer = offer(r)?;
                ui::draw_fixed(target, &header, &offer, flag(r)?);
            }
            values::PPS => {
                let offer = offer(r)?;
                let focus = match r.u8()? {
                    0 => None,
                    1 => Some(PpsFocus::Voltage),
                    _ => Some(PpsFocus::Current),
                };
                ui::draw_pps(target, &header, &offer, focus, reading(r)?);
            }
            values::AVS => {
                let offer = offer(r)?;
                let adjusting = flag(r)?;
                ui::draw_avs(target, &header, &offer, adjusting, reading(r)?);
            }
            values::SETTINGS => {
                use crate::settings_store::Status;
                use firmware_core::settings::{Rotation, TimerMode};
                let settings = Settings {
                    brightness: r.u8()?,
                    rotation: *[Rotation::Auto, Rotation::Normal, Rotation::Flipped]
                        .get(usize::from(r.u8()?))?,
                    energy_memory: *EnergyMemory::ALL.get(usize::from(r.u8()?))?,
                    timer_mode: *TimerMode::ALL.get(usize::from(r.u8()?))?,
                    calibration: Calibration {
                        zero_ua: r.u32()? as i32,
                        current_ppm: r.u32()? as i32,
                        voltage_ppm: r.u32()? as i32,
                    },
                    ..Settings::default()
                };
                let focus = match r.u8()? {
                    0x80 => SettingsFocus::Brightness,
                    0x81 => SettingsFocus::Rotation,
                    0x82 => SettingsFocus::EnergyMemory,
                    0x83 => SettingsFocus::TimerMode,
                    item => SettingsFocus::Row(*Item::ALL.get(usize::from(item))?),
                };
                let status = *[Status::Saved, Status::NoSpace, Status::WriteFailed]
                    .get(usize::from(r.u8()?))?;
                ui::draw_settings(target, &header, settings, focus, status, r.u8()?);
            }
            values::QC2 => {
                let preview =
                    option(r)?.map(|code| voltage(code).map_or(Qc2Choice::Off, Qc2Choice::Volts));
                let request = option(r)?.map(voltage);
                let page = Qc2 {
                    preview,
                    request: request.flatten(),
                    mode: qc_mode(r)?,
                    status: qc_status(r)?,
                    qc: qc_offer(r)?,
                };
                ui::draw_qc2(target, &header, &page);
            }
            values::QC3 => {
                let page = Qc3 {
                    target_mv: Some(r.u16()?).filter(|mv| *mv != 0),
                    adjusting: flag(r)?,
                    mode: qc_mode(r)?,
                    status: qc_status(r)?,
                    qc: qc_offer(r)?,
                    lines: lines(r)?,
                    reading: reading(r)?,
                };
                ui::draw_qc3(target, &header, &page);
            }
            values::PROBE => {
                ui::draw_probe(target, &header, qc_status(r)?);
            }
            values::SCP => {
                let probing = flag(r)?;
                let mode = qc_mode(r)?;
                let findings = match option(r)? {
                    None => None,
                    Some(f) => Some(
                        *[
                            ScpFindings::Unverified,
                            ScpFindings::Confirmed,
                            ScpFindings::Absent,
                        ]
                        .get(usize::from(f))?,
                    ),
                };
                let mut status_reader = *r;
                r.u8()?;
                r.u8()?;
                let detected = scp_adapter(r)?;
                let status = wire_status(&mut status_reader, detected.map(WireAdapter::Scp))?;
                let selected = scp_adapter(r)?;
                let (mv, ma) = (r.u16()?, r.u16()?);
                let selection =
                    selected
                        .and_then(firmware_core::scp::Selection::new)
                        .map(|mut selection| {
                            selection.reset_to(mv, ma);
                            selection
                        });
                let focus = option(r)?.map(|f| {
                    if f == 0 {
                        PpsFocus::Voltage
                    } else {
                        PpsFocus::Current
                    }
                });
                let page = ui::Scp {
                    probing,
                    mode,
                    findings,
                    status,
                    selection,
                    focus,
                    active: flag(r)?,
                    reading: reading(r)?,
                };
                ui::draw_scp(target, &header, &page);
            }
            values::FCP => {
                let (mode, probing, preview, request) = wire_page(r)?;
                let mut status_reader = *r;
                r.u8()?;
                r.u8()?;
                let mut levels = [0; 3];
                let count = usize::from(r.u8()?);
                for level in levels.get_mut(..count)? {
                    *level = r.u16()?;
                }
                let has_power = flag(r)?;
                let power = r.u32()?;
                let adapter = match count {
                    0 => None,
                    _ => Some(single_wire_protocols::fcp::Adapter::new(
                        &levels[..count],
                        has_power.then_some(power),
                    )?),
                };
                let page = ui::Fcp {
                    mode,
                    probing,
                    preview,
                    adapter,
                    request,
                    status: wire_status(&mut status_reader, adapter.map(WireAdapter::Fcp))?,
                };
                ui::draw_fcp(target, &header, &page);
            }
            values::AFC => {
                let (mode, probing, preview, request) = wire_page(r)?;
                let status = wire_status(r, None)?;
                let page = ui::Afc {
                    mode,
                    probing,
                    preview,
                    adapter: flag(r)?.then_some(single_wire_protocols::afc::Adapter),
                    request,
                    status,
                };
                ui::draw_afc(target, &header, &page);
            }
            values::CALIBRATION => {
                use firmware_core::calibration::{Quantity, Refusal, Step, Wizard};
                let step = r.u8()?;
                let has_start = flag(r)?;
                let start = r.u32()?;
                let adjust = r.u32()? as i32;
                let refusal = option(r)?;
                let step = match step {
                    0 => Step::Zero,
                    quantity => Step::Entry {
                        quantity: *[Quantity::Current, Quantity::Voltage]
                            .get(usize::from(quantity - 1))?,
                        start: has_start.then_some(start),
                        adjust,
                    },
                };
                let refusal = match refusal {
                    None => None,
                    Some(code) => Some(
                        *[
                            Refusal::NoReading,
                            Refusal::Load,
                            Refusal::NoLoad,
                            Refusal::NoVoltage,
                            Refusal::OutOfRange,
                        ]
                        .get(usize::from(code))?,
                    ),
                };
                let wizard = Wizard {
                    step,
                    refusal,
                    ..Wizard::new(Calibration::default())
                };
                ui::draw_calibration(target, &header, &wizard, reading(r)?);
            }
            _ => return None,
        }
        Some(())
    }
}

use qc_drive::Status as QcStatus;

/// The system page's timing peaks in ms, which `render` reads from the
/// crate root (System photo).
static FRAME_MS: AtomicU32 = AtomicU32::new(6);
static BUTTON_GAP_MS: AtomicU32 = AtomicU32::new(18);

/// Each panel pixel becomes a square this many pixels wide, so the small
/// fonts stay sharp at the guides' display width.
const SCALE: u32 = 4;
/// The heartbeat dot's colour on a healthy bus (`ui`'s cyan).
const HEARTBEAT: Rgb565 = Rgb565::new(6, 54, 31);

/// Power Data Object fields (USB PD R3.2 Tables 6.9, 6.13 and 6.15): a
/// fixed object's voltage in 50 mV units at bits 19..10 and current in
/// 10 mA units at 9..0, and in the first object EPR Mode Capable at bit 23;
/// an APDO's type at bits 31..28 (PPS 1100, SPR AVS 1110); PPS maximum and
/// minimum voltage in 100 mV units at 24..17 and 15..8 and current in
/// 50 mA units at 6..0; SPR AVS maximum currents for 9-15 V and 15-20 V in
/// 10 mA units at 19..10 and 9..0.
const FIXED_MV_UNIT: u32 = 50;
const FIXED_MA_UNIT: u32 = 10;
const FIXED_FIELD: u32 = 0x3ff;
const EPR_CAPABLE: u32 = 1 << 23;
const PPS_APDO: u32 = 0b1100 << 28;
const PPS_MV_UNIT: u32 = 100;
const PPS_MA_UNIT: u32 = 50;
const AVS_APDO: u32 = 0b1110 << 28;
const AVS_MA_UNIT: u32 = 10;

const fn fixed(mv: u32, ma: u32) -> u32 {
    ((mv / FIXED_MV_UNIT) << 10) | (ma / FIXED_MA_UNIT)
}

const fn pps(min_mv: u32, max_mv: u32, ma: u32) -> u32 {
    PPS_APDO | ((max_mv / PPS_MV_UNIT) << 17) | ((min_mv / PPS_MV_UNIT) << 8) | (ma / PPS_MA_UNIT)
}

const fn avs(ma_15v: u32, ma_20v: u32) -> u32 {
    AVS_APDO | ((ma_15v / AVS_MA_UNIT) << 10) | (ma_20v / AVS_MA_UNIT)
}

/// The charger in the PD photos: its Source_Capabilities (PD Session `N6`,
/// Charger objects 1-6), and the eighth object of the EPR offer the
/// Charger photo's full scan received.
const CHARGER: [u32; 6] = [
    fixed(5_000, 3_000) | EPR_CAPABLE,
    fixed(9_000, 3_000),
    fixed(12_000, 3_000),
    fixed(15_000, 3_000),
    fixed(20_000, 5_000),
    pps(3_300, 21_000, 5_000),
];
const EPR_28V: u32 = fixed(28_000, 5_000);
/// The charger in the AVS photo: an SPR AVS range of 9-20 V, 3 A up to
/// 15 V and 5 A above. Its first object is not in the photo: every source
/// offers vSafe5V as its first object (USB PD 6.4.1), assumed at 3 A.
const AVS_CHARGER: [u32; 2] = [fixed(5_000, 3_000), avs(3_000, 5_000)];
/// PD 3.0 as the session records the charger's revision.
const PD3: u8 = 3;
/// Source_Capabilities message header (USB PD Table 6.1): data message 1,
/// from a Source and DFP, PD 3.0 (`10` at bits 7..6), its object count at
/// bits 14..12.
const SOURCE_CAPABILITIES: u16 = 1 | 1 << 5 | 0b10 << 6 | 1 << 8;
const OBJECTS_SHIFT: u16 = 12;
/// Messages the PD Sniff photo's sniffer had heard.
const SNIFFED_MESSAGES: usize = 150;

/// The USB4 cable in the Cable photo: its Discover Identity reply.
const USB4_CABLE: [u32; 5] = [
    0xFF00_A841,
    0x1C60_2E99,
    0x0000_1520,
    0x0001_0000,
    0x000A_4643,
];
/// The reply's PD revision field: 2 is PD 3.0.
const CABLE_PD3_REVISION: u8 = 2;
/// Intel's vendor ID, which identifies Thunderbolt Alt Mode.
const THUNDERBOLT_SVID: u16 = firmware_core::cable_summary::THUNDERBOLT_SVID;

/// ADC1's clock on the slower clock profile, in Hz (`ripple::Timebase`).
const RIPPLE_CLOCK_HZ: u32 = 30_000_000;
/// An internal reference count near the measured 1083 mV on a 3.3 V,
/// 12-bit scale (`line_adc::REFERENCE_MV`).
const RIPPLE_REFERENCE: u16 = 1344;
/// The ripple's frequency in Hz, a charger's switching frequency: it puts
/// the spectrum's three peaks at the Ripple photo's 27.9k, 55.7k and 83.6k
/// (issue #10's last test photo).
const RIPPLE_HZ: f32 = 27_860.0;
/// The photo's sawtooth around a mid-scale mean: its amplitude in ADC
/// counts, the shares of each period it rises and stays at the top, and
/// the span of the noise on it in counts, chosen so the page reads the
/// photo's peak-to-peak and RMS.
const RIPPLE_MEAN: f32 = 2048.0;
const RIPPLE_AMPLITUDE: f32 = 77.0;
const RIPPLE_RISE: f32 = 0.15;
const RIPPLE_TOP: f32 = 0.12;
const RIPPLE_NOISE: f32 = 6.0;

/// One mAh in mA·ms and one mWh in µW·ms, for the energy totals.
const MA_MS_PER_MAH: u64 = 3_600_000;
const UW_MS_PER_MWH: u64 = 3_600_000_000;

/// The firmware's package manifest, for its version.
const FIRMWARE_MANIFEST: &str = include_str!("../../firmware/Cargo.toml");
/// An example serial number word, not a real meter's.
const EXAMPLE_SERIAL: u32 = 12_345;

/// One frame, as the panel shows it.
/// A frame, and the snapshot it records, if any.
struct Canvas(Vec<Rgb565>, Option<Box<Snapshot>>);

impl Canvas {
    fn new() -> Self {
        Self(
            vec![Rgb565::BLACK; usize::from(WIDTH) * usize::from(HEIGHT)],
            None,
        )
    }

    /// The frame enlarged by [`SCALE`], as RGB bytes.
    fn rgb(&self) -> Vec<u8> {
        let (width, scale) = (usize::from(WIDTH), SCALE as usize);
        let mut bytes = Vec::with_capacity(self.0.len() * scale * scale * 3);
        for row in self.0.chunks(width) {
            for _ in 0..scale {
                for &pixel in row {
                    let color = Rgb888::from(pixel);
                    for _ in 0..scale {
                        bytes.extend([color.r(), color.g(), color.b()]);
                    }
                }
            }
        }
        bytes
    }
}

impl OriginDimensions for Canvas {
    fn size(&self) -> Size {
        Size::new(u32::from(WIDTH), u32::from(HEIGHT))
    }
}

impl ui::Target for Canvas {
    fn snapshot(&mut self) -> Option<&mut Snapshot> {
        self.1.as_deref_mut()
    }
}

impl DrawTarget for Canvas {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Self::Error> {
        let (width, height) = (i32::from(WIDTH), i32::from(HEIGHT));
        for Pixel(point, color) in pixels {
            if (0..width).contains(&point.x) && (0..height).contains(&point.y) {
                self.0[(point.y * width + point.x) as usize] = color;
            }
        }
        Ok(())
    }
}

/// The SVIDs the Cable photos' cable listed: Thunderbolt only (`MODES TBT`).
struct CableSvids;

impl Store for CableSvids {
    fn clear(&self) {}
    fn response(&self, _: &[u32]) -> Option<Progress> {
        None
    }
    fn at(&self, index: u16) -> Option<u16> {
        (index == 0).then_some(THUNDERBOLT_SVID)
    }
    fn contains(&self, svid: u16) -> bool {
        svid == THUNDERBOLT_SVID
    }
}

/// Draws one page.
type Draw = fn(&mut Canvas) -> Result<()>;

/// The header for `shown` with Left/Right at `level`, as the firmware
/// builds it.
fn tabs(shown: Tab, level: Level, passthrough: bool, tabs: &mut Vec<Tab>) -> Header<'_> {
    let group = shown.group();
    tabs.extend(group.available(passthrough));
    Header::Tabs {
        current: tabs.iter().position(|tab| tab.same(shown)).unwrap_or(0),
        tabs,
        group: group.position(passthrough),
        level,
        passthrough,
    }
}

/// `objects` as this meter's session received them.
fn advertisements(objects: &[u32]) -> Advertisements {
    let mut caps = Advertisements {
        objects: [AdvertisedPdo {
            raw: 0,
            fixed: None,
        }; MAX_OBJECTS],
        count: objects.len() as u8,
    };
    for (slot, &raw) in caps.objects.iter_mut().zip(objects) {
        let fixed = (raw >> 30 == 0).then(|| {
            (
                ((raw >> 10 & FIXED_FIELD) * FIXED_MV_UNIT) as u16,
                ((raw & FIXED_FIELD) * FIXED_MA_UNIT) as u16,
            )
        });
        *slot = AdvertisedPdo { raw, fixed };
    }
    caps
}

/// A sink session on CC1 that agreed `supply` at `mv` and `ma` with a
/// charger offering `objects`.
fn session(objects: &[u32], supply: Supply, mv: u16, ma: u16) -> Observation {
    let mut observation = Observation::new();
    observation.phase = Phase::Negotiating;
    observation.selected_cc = Some(1);
    observation.capabilities = Some(advertisements(objects));
    observation.spr = Some(SprObservation {
        supply,
        selected_supply: supply,
        target_mv: mv,
        target_ma: ma,
        request_ma: ma,
        selected_mv: Some(mv),
        selected_ma: Some(ma),
        peer_revision: Some(PD3),
        tx_written: true,
        tx_goodcrc: true,
        tx_sent_irq: true,
        accept_seen: true,
        psrdy_seen: true,
        contract_seen: true,
        ..SprObservation::pending()
    });
    observation
}

/// The PD photos' 5 V contract, with the PD Session photo's details.
fn five_volt_session() -> Observation {
    let mut observation = session(&CHARGER, Supply::Fixed, 5_000, 3_000);
    if let Some(spr) = observation.spr.as_mut() {
        spr.request_id = Some(7);
        spr.elapsed_ack_ms = Some(4);
        spr.elapsed_accept_ms = Some(5);
        spr.elapsed_psrdy_ms = Some(129);
        spr.vbus_live_mv = Some(5_130);
        // `CHARGER BUSY: OVERRIDDEN`.
        spr.sink_tx_cause = b'Q';
    }
    observation
}

/// The passthrough sniffer on CC1 behind a 3 A Type-C port, having heard
/// the charger repeat its offer (PD Sniff photo).
fn sniffing() -> Observation {
    let mut sniff = SniffObservation::new();
    sniff.cc = Some(1);
    sniff.rp = Some(Rp::Current3A0);
    let data: Vec<u8> = CHARGER.iter().flat_map(|pdo| pdo.to_le_bytes()).collect();
    let header = SOURCE_CAPABILITIES | (CHARGER.len() as u16) << OBJECTS_SHIFT;
    for _ in 0..SNIFFED_MESSAGES {
        sniff.log.push(Entry::classify(header, &data, &CHARGER));
    }
    sniff.caps[..CHARGER.len()].copy_from_slice(&CHARGER);
    sniff.caps_count = CHARGER.len() as u8;
    let mut observation = Observation::new();
    observation.pc13_high = Some(true);
    observation.sniff = Some(sniff);
    observation
}

/// The Quick Charge probe's findings in the QC photos: 9 V, 12 V and
/// steps, no 20 V.
fn probed() -> QcOffer {
    offer_from(Report {
        v9: true,
        v12: true,
        v20: false,
        steps: true,
    })
}

/// The offer a finished probe leaves with `report`.
fn offer_from(report: Report) -> QcOffer {
    let mut navigation = Navigation::new(Page::default(), Settings::default());
    navigation.finish_probe(report);
    navigation.update(0).0.qc
}

fn overview_page(
    canvas: &mut Canvas,
    observation: &Observation,
    reading: Reading,
    peaks: &[Reading],
    passthrough: bool,
) {
    let mut strip = Vec::new();
    let mut max = Peaks::default();
    for &peak in peaks {
        max.update(peak);
    }
    ui::draw_meter(
        canvas,
        &tabs(Tab::Overview, Level::Groups, passthrough, &mut strip),
        &Meter {
            reading: Some(reading),
            peaks: max,
            protocol: identify(&Sources {
                observation,
                lines: None,
                driven: None,
                qc: QcStatus::Off,
                findings: None,
                scp: None,
                vbus_mv: Some(reading.mv),
            }),
            cc: pd::attached_cc(observation),
            flipped: false,
            alive: HEARTBEAT,
            pulses: 0,
            reset_hold: 0,
        },
    );
}

/// Overview photo: the 5 V contract, nothing drawing current.
fn overview(canvas: &mut Canvas) -> Result<()> {
    let reading = Reading { mv: 5_130, ma: 0 };
    overview_page(canvas, &five_volt_session(), reading, &[reading], false);
    Ok(())
}

/// Passthrough Overview photo: a phone charging behind the meter, the
/// charger on the plug side (current flowing plug to receptacle is
/// negative), 2.57 W now; at most 5.07 V before the load and 3.58 W at
/// 0.71 A.
fn passthrough_overview(canvas: &mut Canvas) -> Result<()> {
    overview_page(
        canvas,
        &sniffing(),
        Reading {
            mv: 5_055,
            ma: -509,
        },
        &[
            Reading { mv: 5_070, ma: 0 },
            Reading {
                mv: 5_045,
                ma: -710,
            },
        ],
        true,
    );
    Ok(())
}

/// Lines photo.
fn lines(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_lines(
        canvas,
        &tabs(Tab::Lines, Level::Tabs, false, &mut strip),
        Some(LineVoltages {
            dp_mv: 2_500,
            dm_mv: 2_470,
            cc1_mv: 610,
            cc2_mv: 0,
        }),
    );
    Ok(())
}

/// Energy photo: 0.014 Ah and 0.073 Wh over 1:44, kept in RAM only. Half a
/// unit more keeps each value clear of the next.
fn energy(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_energy(
        canvas,
        &tabs(Tab::Energy, Level::Tabs, false, &mut strip),
        Totals {
            ma_ms: 14 * MA_MS_PER_MAH + MA_MS_PER_MAH / 2,
            uw_ms: 73 * UW_MS_PER_MWH + UW_MS_PER_MWH / 2,
            elapsed_ms: 104_000,
        },
        EnergyMemory::Off,
        energy_store::Status::Ready,
        0,
    );
    Ok(())
}

/// Graph photo: two minutes of power, a few idle seconds at 5.13 V, then a
/// load starting at 0.71 A (3.58 W) easing to 0.485 A (2.45 W) at 5.06 V.
fn graph(canvas: &mut Canvas) -> Result<()> {
    const SECONDS: u64 = 120;
    const IDLE: u64 = 14;
    let mut history = History::default();
    for second in 0..=SECONDS {
        let sample = if second < IDLE {
            Sample {
                mv: 5_130,
                ma: 0,
                mw: 0,
            }
        } else {
            let progress = (second - IDLE) as f32 / (SECONDS - IDLE) as f32;
            let ease = (1.0 - (-3.0 * progress).exp()) / (1.0 - (-3.0f32).exp());
            let ma = (710.0 - 225.0 * ease).round() as u16;
            let mv = (5_045.0 + 15.0 * ease).round() as u16;
            Sample {
                mv,
                ma,
                mw: u32::from(mv) * u32::from(ma) / 1000,
            }
        };
        history.sample(second * 1000, Some(sample));
    }
    // The next second's first reading stores the last one.
    history.sample((SECONDS + 1) * 1000, None);
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphTrace::Power,
        GraphWindow::Min2,
        None,
        0,
    );
    Ok(())
}

/// Ripple photo (issue #10): 64 mV peak-to-peak and 19.6 mV RMS at 27.9 kHz
/// on 4.880 V and 2.792 A, held at 20 us/div, automatic 20 mV/div: a
/// sawtooth rising fast and falling slowly.
fn ripple(canvas: &mut Canvas) -> Result<()> {
    let timebase = Timebase::Us20;
    let sampling = timebase
        .sampling(RIPPLE_CLOCK_HZ)
        .context("the timebase at the example clock")?;
    let period = sampling.rate_hz(RIPPLE_CLOCK_HZ) as f32 / RIPPLE_HZ;
    let mut noise = 7u32;
    let samples: [u16; SAMPLE_COUNT] = std::array::from_fn(|index| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let jitter = ((noise >> 24) as f32 / 255.0 - 0.5) * RIPPLE_NOISE;
        let phase = (index as f32 / period).fract();
        // From the bottom to the top in the rise, along the top, then
        // back down.
        let fall = RIPPLE_RISE + RIPPLE_TOP;
        let wave = if phase < RIPPLE_RISE {
            phase / RIPPLE_RISE * 2.0 - 1.0
        } else if phase < fall {
            1.0
        } else {
            1.0 - (phase - fall) / (1.0 - fall) * 2.0
        };
        (RIPPLE_MEAN + RIPPLE_AMPLITUDE * wave + jitter).round() as u16
    });
    let mut reading = ripple::analyze(&samples, timebase, sampling.window);
    PeakHistory::default().add(&mut reading);
    reading.spectrum = Spectrum::new(&samples, &mut [0.0; SAMPLE_COUNT]);
    let mut strip = Vec::new();
    ui::draw_ripple(
        canvas,
        &tabs(Tab::Ripple, Level::Page, false, &mut strip),
        &ui::Ripple {
            reading: Some(&reading),
            reference: Some(RIPPLE_REFERENCE),
            bus: Some(Reading {
                mv: 4_880,
                ma: 2_792,
            }),
            hold: true,
            timebase,
            scale: Scale::Auto,
            focus: Some(RippleFocus::Capture),
            clock_hz: Some(RIPPLE_CLOCK_HZ),
        },
    );
    Ok(())
}

/// PD Profiles photo: the charger's fixed profiles, 20 V agreed.
fn pd_profiles(canvas: &mut Canvas) -> Result<()> {
    let observation = session(&CHARGER, Supply::Fixed, 20_000, 5_000);
    let mut strip = Vec::new();
    ui::draw_fixed(
        canvas,
        &tabs(Tab::Fixed, Level::Tabs, false, &mut strip),
        &pd::offer(&observation),
        false,
    );
    Ok(())
}

/// PPS photo: 3.30 V at up to 5 A, the output reading 3.38 V.
fn pps_page(canvas: &mut Canvas) -> Result<()> {
    let position = CHARGER.len() as u8;
    let observation = session(&CHARGER, Supply::Pps(position), 3_300, 5_000);
    let mut strip = Vec::new();
    ui::draw_pps(
        canvas,
        &tabs(Tab::Pps, Level::Tabs, false, &mut strip),
        &pd::offer(&observation),
        None,
        Some(Reading { mv: 3_380, ma: 0 }),
    );
    Ok(())
}

/// AVS photo: 15 V at 3 A from a 9-20 V range, the output reading 15.08 V.
fn avs_page(canvas: &mut Canvas) -> Result<()> {
    let position = AVS_CHARGER.len() as u8;
    let observation = session(&AVS_CHARGER, Supply::Avs(position), 15_000, 3_000);
    let mut strip = Vec::new();
    ui::draw_avs(
        canvas,
        &tabs(Tab::Avs, Level::Tabs, false, &mut strip),
        &pd::offer(&observation),
        false,
        Some(Reading { mv: 15_080, ma: 0 }),
    );
    Ok(())
}

/// QC 2.0 photo: 9 V requested and followed.
fn qc2(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_qc2(
        canvas,
        &tabs(Tab::Qc2, Level::Tabs, false, &mut strip),
        &Qc2 {
            preview: None,
            request: Some(Voltage::V9),
            mode: QcMode::Plain,
            status: QcStatus::Active(Voltage::V9, Some(Outcome::Followed)),
            qc: probed(),
        },
    );
    Ok(())
}

/// SCP layout fixtures, not hardware measurements.
fn scp_fixture_adapter() -> single_wire_protocols::scp::Adapter {
    single_wire_protocols::scp::Adapter {
        modes: single_wire_protocols::scp::Modes::Both,
        type0: Some(0xb8),
        type1: None,
        capabilities: Some(single_wire_protocols::scp::Capabilities {
            min_mv: 5_500,
            max_mv: 11_000,
            min_ma: 1_000,
            max_ma: 3_000,
            vstep_mv: Some(20),
            istep_ma: Some(50),
            max_power_dw: Some(330),
        }),
    }
}

fn scp(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_scp(
        canvas,
        &tabs(Tab::Scp, Level::Tabs, false, &mut strip),
        &ui::Scp {
            probing: false,
            mode: QcMode::Plain,
            findings: Some(firmware_core::settings::ScpFindings::Confirmed),
            status: Some(single_wire_drive::Status::Detected(
                single_wire_drive::Adapter::Scp(scp_fixture_adapter()),
            )),
            selection: firmware_core::scp::Selection::new(scp_fixture_adapter()),
            focus: None,
            active: false,
            reading: None,
        },
    );
    Ok(())
}

/// FCP layout fixture, not a hardware measurement: an 18 W adapter with
/// the draft standard's 5.2 V default.
fn fcp_fixture_adapter() -> Result<single_wire_protocols::fcp::Adapter> {
    single_wire_protocols::fcp::Adapter::new(&[5_200, 9_000, 12_000], Some(18_000))
        .context("FCP fixture")
}

/// FCP photo: 9 V requested and applied.
fn fcp(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    let adapter = fcp_fixture_adapter()?;
    ui::draw_fcp(
        canvas,
        &tabs(Tab::Fcp, Level::Tabs, false, &mut strip),
        &ui::Fcp {
            mode: QcMode::Plain,
            probing: false,
            preview: None,
            adapter: Some(adapter),
            request: Some(9_000),
            status: Some(single_wire_drive::Status::Output {
                output: single_wire_drive::Output::Fcp(
                    single_wire_protocols::fcp::Output::new(adapter, 9_000)
                        .context("FCP fixture output")?,
                ),
                applied: true,
            }),
        },
    );
    Ok(())
}

/// AFC layout fixture, not a hardware capture or discovered voltage rating.
const AFC_FIXTURE: single_wire_protocols::afc::Adapter = single_wire_protocols::afc::Adapter;

/// AFC page: 9 V requested and applied.
fn afc(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_afc(
        canvas,
        &tabs(Tab::Afc, Level::Tabs, false, &mut strip),
        &ui::Afc {
            mode: QcMode::Plain,
            probing: false,
            preview: None,
            adapter: Some(AFC_FIXTURE),
            request: Some(9_000),
            status: Some(single_wire_drive::Status::Output {
                output: single_wire_drive::Output::Afc(single_wire_protocols::afc::Voltage::V9),
                applied: true,
            }),
        },
    );
    Ok(())
}

fn charger_scp(canvas: &mut Canvas) -> Result<()> {
    detail(
        canvas,
        Detail::Charger,
        false,
        [
            ui::scp_charger_lines(
                Some(firmware_core::settings::ScpFindings::Confirmed),
                scp_fixture_adapter().capabilities,
                None,
            ),
            ui::fcp_charger_lines(
                Some(firmware_core::settings::FcpFindings::detected(
                    fcp_fixture_adapter()?,
                )),
                Some(fcp_fixture_adapter()?),
                None,
            ),
        ],
        0,
    );
    Ok(())
}

/// QC 3.0 photo: stepped to 7.00 V, the output reading 7.07 V.
fn qc3(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_qc3(
        canvas,
        &tabs(Tab::Qc3, Level::Tabs, false, &mut strip),
        &Qc3 {
            target_mv: Some(7_000),
            adjusting: false,
            mode: QcMode::Plain,
            status: QcStatus::Stepping(7_000),
            qc: probed(),
            lines: Some(LineVoltages {
                dp_mv: 560,
                dm_mv: 3_090,
                cc1_mv: 0,
                cc2_mv: 0,
            }),
            reading: Some(Reading { mv: 7_070, ma: 0 }),
        },
    );
    Ok(())
}

/// A detail list opened from row `top`, as the photos show them.
fn detail<const W: usize>(
    canvas: &mut Canvas,
    page: Detail,
    passthrough: bool,
    sections: impl IntoIterator<Item = [[u8; W]; 8]>,
    top: u16,
) {
    let mut strip = Vec::new();
    ui::draw_detail(
        canvas,
        &tabs(Tab::detail(page), Level::Page, passthrough, &mut strip),
        page,
        &mut sections.into_iter(),
        top,
        true,
    );
}

/// The PD page's sections, as the firmware lists them.
fn pd_detail(canvas: &mut Canvas, observation: Observation, passthrough: bool) {
    detail(
        canvas,
        Detail::Pd,
        passthrough,
        std::iter::once(pd::lines(observation))
            .chain(pd::startup_lines(observation))
            .chain(pd::caps_lines(observation))
            .map(pd::widen)
            .chain(
                (0..pd::port_sections(observation))
                    .map(|section| pd::port_lines(observation, section)),
            ),
        0,
    );
}

/// PD Session photo.
fn pd_session(canvas: &mut Canvas) -> Result<()> {
    pd_detail(canvas, five_volt_session(), false);
    Ok(())
}

/// The DRP phone in the port check photo: its one Fixed 5V 0.5 A Source PDO
/// as captured on the wire.
const PHONE: [u32; 1] = [0x3601_9032];

/// A port check of that phone (a Galaxy S24 Ultra): its Sink_Capabilities and
/// Discover Identity ACK as the port check photos show them. The UFP VDO is
/// built from the rows they show: v1.3, Billboard only, USB 3.2 Gen 1,
/// reconfigurable alternate modes, VBUS not required, VCONN 1.5 W required.
fn scanned_port() -> Result<Observation> {
    use pd_protocol::{
        pd_partner::{Answer, PortInfo},
        pd_port::{Identity, Objects},
    };
    let bytes =
        |objects: &[u32]| -> Vec<u8> { objects.iter().flat_map(|raw| raw.to_le_bytes()).collect() };
    let mut observation = session(&PHONE, Supply::Fixed, 5_000, 500);
    let sink = Objects::decode(&bytes(&[
        0x3601_912c,
        0x0002_d0c8,
        0x8b41_90c8,
        0xc0dc_212c,
    ]))
    .context("bounded sink PDO fixture")?;
    let identity = Identity::decode(&bytes(&[
        0xff00_a041,
        0xd040_04e8,
        0,
        0x6860_0201,
        0x6200_01d1,
    ]))
    .context("identity fixture")?;
    observation
        .spr
        .as_mut()
        .context("sink session fixture")?
        .partner
        .port = Some(PortInfo {
        sink: Answer::Value(sink),
        identity: Answer::Value(identity),
    });
    Ok(observation)
}

/// The port check photos' list, shown from the first row starting with
/// `heading`.
fn port_check(canvas: &mut Canvas, heading: &str) -> Result<()> {
    let observation = scanned_port()?;
    let sections: Vec<_> = (0..pd::port_sections(observation))
        .map(|section| pd::port_lines(observation, section))
        .collect();
    let top = shown_rows(&sections)
        .position(|row| row.starts_with(heading))
        .with_context(|| format!("no {heading} row in the port check"))?;
    detail(canvas, Detail::Pd, false, sections, top as u16);
    Ok(())
}

/// First port check photo: the outcomes and what the phone accepts.
fn pd_input(canvas: &mut Canvas) -> Result<()> {
    port_check(canvas, "PORT CHECK")
}

/// Second port check photo: the phone's identity.
fn pd_input_identity(canvas: &mut Canvas) -> Result<()> {
    port_check(canvas, "DISCOVER IDENTITY")
}

/// Third port check photo: scrolled to the end, the UFP VDO.
fn pd_input_ufp(canvas: &mut Canvas) -> Result<()> {
    port_check(canvas, "USB DEVICE")
}

/// PD Sniff photo.
fn pd_sniff(canvas: &mut Canvas) -> Result<()> {
    pd_detail(canvas, sniffing(), true);
    Ok(())
}

/// Charger photo: the same charger after the full scan received its EPR
/// offer.
fn charger(canvas: &mut Canvas) -> Result<()> {
    let mut observation = five_volt_session();
    observation.scan_pd = true;
    if let Some(spr) = observation.spr.as_mut() {
        let mut objects = [0; EPR_OBJECTS];
        objects[..CHARGER.len()].copy_from_slice(&CHARGER);
        objects[SPR_OBJECTS] = EPR_28V;
        spr.epr_offer = EprOffer::Received(objects);
    }
    detail(
        canvas,
        Detail::Charger,
        false,
        charger_sections(observation),
        0,
    );
    Ok(())
}

/// The Charger page's sections, as the firmware lists them, with nothing
/// from the Quick Charge, SCP, FCP and AFC tests yet.
fn charger_sections(observation: Observation) -> Vec<[[u8; 24]; 8]> {
    let partner = pd::partner_sections(observation);
    let offer = partner.min(pd::CAPABILITY_SECTIONS);
    (0..offer)
        .map(|section| pd::partner_lines(observation, section))
        .chain(
            (0..ui::qc_charger_sections(None))
                .map(|section| ui::qc_charger_lines(None, QcMode::Pd, section)),
        )
        .chain(core::iter::once(ui::scp_charger_lines(None, None, None)))
        .chain(core::iter::once(ui::fcp_charger_lines(None, None, None)))
        .chain(core::iter::once(ui::afc_charger_lines(None, None)))
        .chain((offer..partner).map(|section| pd::partner_lines(observation, section)))
        .collect()
}

/// Battery photo: a phone powering the meter, the Charger page scrolled to
/// its battery (Apple's VID, 18.0 Wh design and last full capacity, 8.1 Wh
/// charge, charging). The sections above it were not photographed.
fn charger_battery(canvas: &mut Canvas) -> Result<()> {
    use pd_protocol::pd_partner::{
        Answer, BatteryCapabilities, BatteryStatus, Capacity, Charging, SourceExtended,
    };
    /// Source Capabilities Extended Data Block length, and its byte holding
    /// the fixed Battery count (low nibble; USB PD 3.2 Table 6.50).
    const SCEDB_LEN: usize = 24;
    const BATTERIES: usize = 22;
    let mut scedb = [0; SCEDB_LEN];
    scedb[BATTERIES] = 1;
    let mut observation = five_volt_session();
    let partner = &mut observation
        .spr
        .as_mut()
        .context("sink session fixture")?
        .partner;
    partner.source_extended =
        Answer::Value(SourceExtended::decode(&scedb).context("SCEDB fixture")?);
    partner.battery_capabilities = Answer::Value(BatteryCapabilities {
        vid: 0x05ac,
        pid: 0,
        design: Some(Capacity::DeciWattHours(180)),
        last_full: Some(Capacity::DeciWattHours(180)),
        invalid_reference: false,
    });
    partner.battery_status = Answer::Value(BatteryStatus {
        present: Capacity::DeciWattHours(81),
        battery: Some(Some(Charging::Charging)),
        invalid_reference: false,
    });
    let sections = charger_sections(observation);
    let top = shown_rows(&sections)
        .position(|row| row == "BATTERY")
        .context("no BATTERY row on the Charger page")?;
    detail(canvas, Detail::Charger, false, sections, top as u16);
    Ok(())
}

/// The Cable photos' list: the USB4 cable's E-marker, read under PD 3.0,
/// and its SVID list, Thunderbolt only. Shown from the first row starting
/// with `heading`.
fn cable_page(canvas: &mut Canvas, heading: &str) -> Result<()> {
    let mut objects = [0; 7];
    objects[..USB4_CABLE.len()].copy_from_slice(&USB4_CABLE);
    let mut observation = Observation::new();
    observation.spr = Some(SprObservation {
        cable_report: Some(CableReport {
            status: CableStatus::Identity,
            objects,
            count: USB4_CABLE.len() as u8,
            revision: CABLE_PD3_REVISION,
            next_tx_id: 0,
            last_rx_id: None,
        }),
        cable_modes: Discovery {
            status: ModesStatus::Ack,
            count: 1,
            ..Discovery::EMPTY
        },
        peer_revision: Some(PD3),
        ..SprObservation::pending()
    });
    let sections: Vec<_> = (0..pd::cable_sections(observation))
        .map(|section| {
            let svid =
                pd::cable_svid_index(observation, section).and_then(|index| CableSvids.at(index));
            pd::cable_lines(observation, section, svid, &CableSvids, true)
        })
        .collect();
    let top = shown_rows(&sections)
        .position(|row| row.starts_with(heading))
        .with_context(|| format!("no {heading} row on the Cable page"))?;
    detail(canvas, Detail::Cable, false, sections, top as u16);
    Ok(())
}

/// The rows a detail list shows, in order: `ui::draw_detail` leaves out
/// blank ones.
fn shown_rows<const W: usize>(sections: &[[[u8; W]; 8]]) -> impl Iterator<Item = String> + '_ {
    sections
        .iter()
        .flatten()
        .map(|row| String::from_utf8_lossy(row).trim_end().to_owned())
        .filter(|row| !row.is_empty())
}

/// First Cable photo: the summary.
fn cable(canvas: &mut Canvas) -> Result<()> {
    cable_page(canvas, "CABLE SUMMARY")
}

/// Second Cable photo: scrolled to the raw identity.
fn cable_details(canvas: &mut Canvas) -> Result<()> {
    cable_page(canvas, "E-MARKER DETAILS")
}

/// System photo: no I2C faults, with an example temperature.
fn system(canvas: &mut Canvas) -> Result<()> {
    let counters = Counters {
        step: 0,
        sr: 0,
        cr1: 0,
        cr4: 0,
        stack_peak: 0,
        stack_size: 0,
        reg_failures: 0,
        errors: 0,
        reads: 1_334,
        reset_flags: 0,
        serial: Some(EXAMPLE_SERIAL),
        temperature: Some(25),
    };
    detail(
        canvas,
        Detail::System,
        false,
        system_lines(counters, false, firmware_version()?),
        0,
    );
    Ok(())
}

/// The firmware's version, from its manifest's first `version` line.
fn firmware_version() -> Result<&'static str> {
    FIRMWARE_MANIFEST
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .map(|version| version.trim_matches('"'))
        .context("no version in firmware/Cargo.toml")
}

/// Settings photo: full brightness, automatic rotation, the energy memory
/// interval being changed at 30 s.
fn settings(canvas: &mut Canvas) -> Result<()> {
    let settings = Settings {
        brightness: 4,
        energy_memory: EnergyMemory::Seconds30,
        ..Settings::default()
    };
    ui::draw_settings(
        canvas,
        &Header::Settings,
        settings,
        SettingsFocus::EnergyMemory,
        settings_store::Status::Saved,
        0,
    );
    Ok(())
}

/// Charging Logs menu with recording enabled.
#[cfg(feature = "logger")]
fn charging_logs(canvas: &mut Canvas) -> Result<()> {
    use firmware_core::buttons::LogFocus;

    ui::logger::draw_menu(
        canvas,
        &Header::Settings,
        LogFocus::Recording,
        true,
        "RECORDING",
        settings_store::Status::Saved,
        0,
    );
    Ok(())
}

/// Passthrough Overview with an active recording, as drawn after the meter page.
#[cfg(feature = "logger")]
fn recording_overview(canvas: &mut Canvas) -> Result<()> {
    passthrough_overview(canvas)?;
    ui::logger::draw_recording_badge(canvas, "REC");
    Ok(())
}

/// No photo yet: the current step, a reference meter reading 2.000 A while
/// this one reads 2.016 A.
fn calibration(canvas: &mut Canvas) -> Result<()> {
    let live = Reading {
        mv: 5_040,
        ma: 2_016,
    };
    let wizard = Wizard {
        step: Step::Entry {
            quantity: Quantity::Current,
            start: Some(live.ma.unsigned_abs()),
            adjust: -16,
        },
        ..Wizard::new(Calibration::default())
    };
    ui::draw_calibration(canvas, &Header::Settings, &wizard, Some(live));
    Ok(())
}

fn save(directory: &Path, name: &str, canvas: &Canvas) -> Result<()> {
    let path = directory.join(format!("{name}.webp"));
    let file = File::create(&path).with_context(|| format!("creating {}", path.display()))?;
    WebPEncoder::new(BufWriter::new(file))
        .encode(
            &canvas.rgb(),
            u32::from(WIDTH) * SCALE,
            (canvas.0.len() / usize::from(WIDTH)) as u32 * SCALE,
            ColorType::Rgb8,
        )
        .with_context(|| format!("encoding {}", path.display()))
}

/// Detail pages by their snapshot index (`Detail as u8`).
const DETAILS: [Detail; 4] = [Detail::Pd, Detail::Charger, Detail::Cable, Detail::System];

/// Detail list layout, measured from `draw_detail`: rows start below the
/// header at this y, are this many pixels apart, and this many fit on screen.
const LIST_TOP: usize = 25;
const LIST_PITCH: usize = 12;
const LIST_ROWS: usize = 8;
/// The scrollbar starts at this x; the full page leaves it out.
const SCROLLBAR_X: usize = 233;

/// The firmware's fonts (`ui.rs`). A snapshot names each string's font by
/// its bounding box, which differs between these.
const FONTS: [FontRenderer; 7] = [
    FontRenderer::new::<fonts::u8g2_font_inb19_mn>(),
    FontRenderer::new::<fonts::u8g2_font_inb27_mn>(),
    FontRenderer::new::<fonts::u8g2_font_t0_16b_mr>(),
    FontRenderer::new::<fonts::u8g2_font_t0_14b_mr>(),
    FontRenderer::new::<fonts::u8g2_font_6x13_mr>(),
    FontRenderer::new::<fonts::u8g2_font_profont12_mr>(),
    FontRenderer::new::<fonts::u8g2_font_NokiaSmallPlain_tr>(),
];
/// Character width the text layout assumes, as the list font's.
const TEXT_COLUMN: i32 = 6;

/// One snapshot as pictures and text: the screen as the meter showed it, and
/// for a detail list also the whole page as one tall picture.
fn redraw(saved: &firmware_core::snapshot::Saved<'_>) -> Result<(Canvas, Option<Canvas>, String)> {
    let header = format!(
        "firmware {}, uptime {} s\n",
        String::from_utf8_lossy(saved.version),
        saved.uptime_s
    );
    match DETAILS.get(usize::from(saved.page)) {
        Some(&page) => {
            let (shown, full, rows) = redraw_detail(saved, page)?;
            Ok((shown, Some(full), header + &rows))
        }
        None => {
            let (shown, text) = redraw_values(saved)?.map_or_else(|| redraw_text(saved), Ok)?;
            Ok((shown, None, header + "\n" + &text))
        }
    }
}

/// A page saved as values, drawn by the meter's own renderer, and its
/// strings laid out as text; `None` when the snapshot has no values.
#[cfg(feature = "logger")]
fn redraw_values(saved: &firmware_core::snapshot::Saved<'_>) -> Result<Option<(Canvas, String)>> {
    use firmware_core::snapshot::{Entry, LEVEL_SHIFT, NOT_DETAIL, PASSTHROUGH, Saved};
    let level = [Level::Groups, Level::Tabs, Level::Page]
        .get(usize::from(saved.flags >> LEVEL_SHIFT & 3))
        .copied()
        .unwrap_or(Level::Page);
    let mut canvas = Canvas::new();
    let mut strings = Box::new(Snapshot::EMPTY);
    strings.start(NOT_DETAIL, 0, 0, 0, "");
    strings.keep_text();
    canvas.1 = Some(strings);
    let mut found = false;
    for entry in saved.entries() {
        if let Entry::Values(kind, reader) = entry {
            values::redraw(
                &mut canvas,
                kind,
                reader,
                level,
                saved.flags & PASSTHROUGH != 0,
            )
            .with_context(|| format!("unknown or short page values, kind {kind}"))?;
            found = true;
        }
    }
    if !found {
        return Ok(None);
    }
    let strings = canvas.1.take().context("no strings")?;
    let raw: Vec<u8> = strings.chunks(usize::MAX).flatten().copied().collect();
    let (_, text) = redraw_text(&Saved::parse(&raw).context("bad strings")?)?;
    Ok(Some((canvas, text)))
}

#[cfg(not(feature = "logger"))]
fn redraw_values(_: &firmware_core::snapshot::Saved<'_>) -> Result<Option<(Canvas, String)>> {
    Ok(None)
}

/// Every string the page drew, in the meter's fonts on a blank screen, and
/// laid out as text by baseline.
fn redraw_text(saved: &firmware_core::snapshot::Saved<'_>) -> Result<(Canvas, String)> {
    use embedded_graphics::pixelcolor::raw::RawU16;
    use u8g2_fonts::types::{FontColor, HorizontalAlignment, VerticalPosition};
    let mut canvas = Canvas::new();
    let mut lines: std::collections::BTreeMap<i16, Vec<(i32, String)>> = Default::default();
    for text in saved.texts() {
        let font = FONTS
            .iter()
            .find(|font| {
                let size = font.get_font_bounding_box(VerticalPosition::Baseline).size;
                (size.width, size.height) == (u32::from(text.font.0), u32::from(text.font.1))
            })
            .context("unknown snapshot font")?
            .clone()
            .with_ignore_unknown_chars(true);
        let align = match text.align {
            0 => HorizontalAlignment::Left,
            1 => HorizontalAlignment::Center,
            _ => HorizontalAlignment::Right,
        };
        let content = String::from_utf8_lossy(text.text);
        let position = Point::new(i32::from(text.x), i32::from(text.y));
        let area = font
            .render_aligned(
                content.as_ref(),
                position,
                VerticalPosition::Baseline,
                align,
                FontColor::Transparent(Rgb565::from(RawU16::new(text.color))),
                &mut canvas,
            )
            .ok()
            .flatten();
        let left = area.map_or(position.x, |area| area.top_left.x);
        lines
            .entry(text.y)
            .or_default()
            .push((left, content.trim().to_owned()));
    }
    let mut text = String::new();
    for mut line in lines.into_values() {
        line.sort();
        let mut row = String::new();
        for (left, content) in line.into_iter().filter(|(_, c)| !c.is_empty()) {
            let column = (left.max(0) / TEXT_COLUMN) as usize;
            let pad = column
                .saturating_sub(row.chars().count())
                .max(usize::from(!row.is_empty()));
            row.extend(std::iter::repeat_n(' ', pad));
            row.push_str(&content);
        }
        text.push_str(row.trim_end());
        text.push('\n');
    }
    Ok((canvas, text))
}

/// A detail list as the meter showed it, the whole list as one tall
/// picture, and its rows as text.
fn redraw_detail(
    saved: &firmware_core::snapshot::Saved<'_>,
    page: Detail,
) -> Result<(Canvas, Canvas, String)> {
    use firmware_core::snapshot::{LEVEL_SHIFT, PASSTHROUGH, SCROLLING};
    let level = match saved.flags >> LEVEL_SHIFT & 3 {
        0 => Level::Groups,
        1 => Level::Tabs,
        _ => Level::Page,
    };
    // Rebuild the sections `draw_detail` drew. A section whose title row was
    // blank continues in a fresh section after a blank title.
    let mut sections: Vec<[[u8; ui::WIDE_COLUMNS]; 8]> = Vec::new();
    let mut used = 8;
    let mut text = String::new();
    for (start, row) in saved.rows() {
        if start || used == 8 {
            sections.push([[b' '; ui::WIDE_COLUMNS]; 8]);
            used = usize::from(!start);
        }
        let line = &mut sections.last_mut().context("no section")?[used];
        let n = row.len().min(ui::WIDE_COLUMNS);
        line[..n].copy_from_slice(&row[..n]);
        used += 1;
        text.push_str(if start { "\n" } else { "  " });
        text.push_str(&String::from_utf8_lossy(row));
        text.push('\n');
    }
    let draw = |top: u16, scrolling: bool| {
        let mut canvas = Canvas::new();
        let mut strip = Vec::new();
        ui::draw_detail(
            &mut canvas,
            &tabs(
                Tab::detail(page),
                level,
                saved.flags & PASSTHROUGH != 0,
                &mut strip,
            ),
            page,
            &mut sections.iter().copied(),
            top,
            scrolling,
        );
        canvas
    };
    let shown = draw(saved.top, saved.flags & SCROLLING != 0);

    // The whole page: the header, then each screenful's list rows in turn.
    let width = usize::from(WIDTH);
    let rows = saved.rows().count();
    let mut full = draw(0, false).0;
    full.truncate(LIST_TOP * width);
    full.resize(
        (LIST_TOP + rows * LIST_PITCH + LIST_PITCH / 2) * width,
        Rgb565::BLACK,
    );
    for first in (0..rows).step_by(LIST_ROWS) {
        let screen = draw(first as u16, false);
        let count = (rows - first).min(LIST_ROWS) * LIST_PITCH;
        for y in 0..count {
            let from = (LIST_TOP + y) * width;
            let to = (LIST_TOP + first * LIST_PITCH + y) * width;
            full[to..to + SCROLLBAR_X].copy_from_slice(&screen.0[from..from + SCROLLBAR_X]);
        }
    }
    Ok((shown, Canvas(full, None), text))
}

/// This tool's commit, as the firmware records it after its version
/// (`firmware/src/logger/snapshot.rs`); empty outside a git checkout.
const COMMIT: &str = git_version::git_version!(
    args = ["--always", "--abbrev=12", "--exclude=*", "--dirty=+"],
    fallback = ""
);

/// The commit a snapshot's firmware was built from, if it recorded a clean
/// one; older firmware saved only its version. Read straight from the raw
/// header, whose bytes up to the version stay the same in every format, so
/// it also works for formats this tool cannot draw.
fn clean_commit(raw: &[u8]) -> Option<&str> {
    let (&len, version) = raw.get(snapshot::VERSION_AT..)?.split_first()?;
    let version = std::str::from_utf8(version.get(..usize::from(len))?).ok()?;
    let (_, commit) = version.split_once(' ')?;
    // Git uses at least 12 digits for our build IDs, and up to 64 for SHA-256.
    ((12..=64).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(commit)
}

/// Assemble journal chunks in recording order. An incomplete snapshot keeps
/// its number but cannot absorb chunks from the next snapshot.
fn snapshot_raws<'a>(chunks: impl Iterator<Item = (usize, &'a [u8])>) -> Vec<Option<Vec<u8>>> {
    use firmware_core::charging_log as log;
    let mut raws = Vec::new();
    for (index, packed) in chunks {
        if index == 0 {
            raws.push(Some(Vec::new()));
        }
        let Some(slot) = raws.last_mut() else {
            continue;
        };
        let Some(bytes) = slot else { continue };
        let mut out = [0; log::PD_BLOCK + 1];
        match log::unpack(packed, &mut out) {
            Some(raw)
                if bytes.len() == index * log::PD_BLOCK
                    && (1..=log::PD_BLOCK).contains(&raw.len())
                    && bytes.len() + raw.len() <= snapshot::BYTES =>
            {
                bytes.extend_from_slice(raw);
            }
            _ => *slot = None,
        }
    }
    raws
}

/// Redraw snapshots with this checkout's page code. `only` limits the
/// selection without changing the numbering or choosing any code to execute.
fn snapshots(storage: &Path, directory: &Path, only: Option<&str>) -> Result<()> {
    use firmware_core::charging_log as log;
    use firmware_core::snapshot::Saved;
    let bytes = std::fs::read(storage).with_context(|| format!("reading {}", storage.display()))?;
    std::fs::create_dir_all(directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    let segment = |sector: &[u8]| u32::from_le_bytes(sector[8..12].try_into().unwrap_or_default());
    let mut sectors: Vec<&[u8]> = bytes
        .as_chunks::<{ log::SECTOR }>()
        .0
        .iter()
        .map(|sector| &sector[..])
        .filter(|sector| log::snapshots(sector))
        .collect();
    sectors.sort_by_key(|sector| segment(sector));
    let raws = snapshot_raws(sectors.into_iter().flat_map(log::snapshot_chunks));
    let mut drawn = 0;
    for (number, raw) in raws.iter().enumerate() {
        let name = format!("snapshot_{:03}", number + 1);
        let commit = raw.as_deref().and_then(clean_commit);
        if only.is_some_and(|only| commit != Some(only)) {
            continue;
        }
        if let Some(commit) = commit.filter(|&commit| commit != COMMIT) {
            eprintln!(
                "{name}: firmware commit {commit} differs; use its trusted checkout for an exact redraw"
            );
        }
        let Some(saved) = raw.as_deref().and_then(Saved::parse) else {
            eprintln!("{name}: damaged or unknown format, skipped");
            continue;
        };
        // A damaged snapshot can hold values the meter never shows, which
        // the page code may not handle; skip it and keep the others.
        let redrawn = std::panic::catch_unwind(|| redraw(&saved));
        let Ok(Ok((canvas, full, text))) = redrawn else {
            eprintln!("{name}: damaged, skipped");
            continue;
        };
        save(directory, &name, &canvas)?;
        if let Some(full) = full {
            save(directory, &format!("{name}_full"), &full)?;
        }
        let path = directory.join(format!("{name}.txt"));
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        drawn += 1;
    }
    println!("{drawn} snapshots redrawn");
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let first = args
        .next()
        .context("usage: screens <output directory> | snapshots <STORAGE.BIN> <directory>")?;
    if first == "snapshots" {
        let (Some(storage), Some(directory)) = (args.next(), args.next()) else {
            anyhow::bail!("usage: screens snapshots <STORAGE.BIN> <directory>");
        };
        let only = match (args.next().as_deref(), args.next(), args.next()) {
            (None, None, None) => None,
            (Some("--commit"), Some(commit), None) => Some(commit),
            _ => anyhow::bail!(
                "usage: screens snapshots <STORAGE.BIN> <directory> [--commit <hash>]"
            ),
        };
        return snapshots(Path::new(&storage), Path::new(&directory), only.as_deref());
    }
    let directory = PathBuf::from(first);
    let pages: &[(&str, Draw)] = &[
        ("overview_screen", overview),
        ("lines_screen", lines),
        ("energy_screen", energy),
        ("graph_screen", graph),
        ("ripple_screen", ripple),
        ("pd_profiles_screen", pd_profiles),
        ("pps_screen", pps_page),
        ("avs_screen", avs_page),
        ("qc2_screen", qc2),
        ("qc3_screen", qc3),
        ("scp_screen", scp),
        ("charger_scp_screen", charger_scp),
        ("fcp_screen", fcp),
        ("afc_screen", afc),
        ("pd_session_screen", pd_session),
        ("pd_input_screen", pd_input),
        ("pd_input_identity_screen", pd_input_identity),
        ("pd_input_ufp_screen", pd_input_ufp),
        ("charger_screen", charger),
        ("charger_battery_screen", charger_battery),
        ("cable_screen", cable),
        ("cable_details_screen", cable_details),
        ("system_screen", system),
        ("settings_screen", settings),
        #[cfg(feature = "logger")]
        ("charging_logs_screen", charging_logs),
        ("calibration_screen", calibration),
        ("passthrough_overview_screen", passthrough_overview),
        #[cfg(feature = "logger")]
        ("recording_overview_screen", recording_overview),
        ("pd_sniff_screen", pd_sniff),
    ];
    for &(name, draw) in pages {
        let mut canvas = Canvas::new();
        draw(&mut canvas)?;
        save(&directory, name, &canvas)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use firmware_core::settings::ScpFindings;
    use firmware_core::snapshot::{NOT_DETAIL, SCROLLING, Saved};
    use pd_protocol::{pd_partner::Answer, pd_port::Identity};

    // A missing chunk or unfinished write must not consume the next snapshot.
    #[test]
    fn snapshot_export_recovers_after_missing_chunks() {
        use firmware_core::charging_log as log;
        let mut snap = Box::new(Snapshot::EMPTY);
        snap.start(Detail::Charger as u8, 0, 0, 1, "test");
        for _ in 0..2 {
            snap.section(&[[b'A'; 40]; 8]);
        }
        let mut sector = log::snapshot_header(0).map(u32::to_le_bytes).concat();
        for (index, raw) in snap.chunks(log::PD_BLOCK).enumerate() {
            let mut words = [0; log::PD_BLOCK_WORDS];
            let n = log::seal_snapshot(raw, index as u32, &mut words).unwrap();
            sector.extend(words[..n].iter().flat_map(|word| word.to_le_bytes()));
        }
        let chunks: Vec<_> = log::snapshot_chunks(&sector).collect();
        let raws = snapshot_raws(
            [chunks[0], chunks[2], chunks[0]]
                .into_iter()
                .chain(chunks.iter().copied()),
        );
        assert_eq!(raws.len(), 3);
        assert!(raws[0].is_none()); // Middle chunk was lost.
        assert!(Saved::parse(raws[1].as_deref().unwrap()).is_none()); // No end marker.
        assert_eq!(
            Saved::parse(raws[2].as_deref().unwrap())
                .unwrap()
                .rows()
                .count(),
            16
        );
    }

    // A snapshot must redraw the exact pixels the meter showed, or the PC
    // pictures would silently disagree with the screen.
    #[test]
    fn snapshot_redraws_the_page_pixel_for_pixel() {
        let observation = five_volt_session();
        let (page, top) = (Detail::Charger, 2);
        let mut shown = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(page as u8, SCROLLING | 2 << 2, top, 7, "test");
        shown.1 = Some(snapshot);
        let mut strip = Vec::new();
        ui::draw_detail(
            &mut shown,
            &tabs(Tab::detail(page), Level::Page, false, &mut strip),
            page,
            &mut charger_sections(observation).into_iter(),
            top,
            true,
        );
        let snapshot = shown.1.take().unwrap();
        let raw: Vec<u8> = snapshot.chunks(256).flatten().copied().collect();
        let (redrawn, _, text) = redraw(&Saved::parse(&raw).unwrap()).unwrap();
        assert!(shown.0 == redrawn.0);
        assert!(text.contains("uptime 7 s"));
    }

    // Any page's snapshot must keep every string it drew where it drew it.
    // The PC picture has only the text, so compare the text pixels: each
    // lit pixel of the redraw must be lit in the same colour on the meter.
    #[test]
    fn snapshot_redraws_every_page_text() {
        let pages: &[(&str, Draw)] = &[("graph", graph), ("ripple", ripple)];
        for &(name, draw) in pages {
            let mut shown = Canvas::new();
            let mut snapshot = Box::new(Snapshot::EMPTY);
            snapshot.start(NOT_DETAIL, 0, 0, 1, "test");
            shown.1 = Some(snapshot);
            draw(&mut shown).unwrap();
            let snapshot = shown.1.take().unwrap();
            let raw: Vec<u8> = snapshot.chunks(256).flatten().copied().collect();
            let saved = Saved::parse(&raw).unwrap();
            assert!(saved.texts().count() > 3, "{name}: too few strings");
            let (redrawn, full, _) = redraw(&saved).unwrap();
            assert!(full.is_none());
            let lit = redrawn.0.iter().filter(|p| **p != Rgb565::BLACK).count();
            let matching = redrawn
                .0
                .iter()
                .zip(&shown.0)
                .filter(|(r, s)| **r != Rgb565::BLACK && r == s)
                .count();
            assert!(lit > 100 && matching == lit, "{name}: {matching} of {lit}");
        }
    }

    // A page saved as values must redraw the exact pixels the meter showed,
    // or the PC pictures would silently disagree with the screen.
    #[test]
    fn snapshot_values_redraw_the_page_pixel_for_pixel() {
        let pages: &[(&str, Draw)] = &[
            ("overview", overview),
            ("passthrough overview", passthrough_overview),
            ("recording overview", recording_overview),
            ("lines", lines),
            ("energy", energy),
            ("pd profiles", pd_profiles),
            ("pps", pps_page),
            ("avs", avs_page),
            ("settings", settings),
            ("qc2", qc2),
            ("qc2 choosing", qc2_choosing),
            ("qc2 no dcp", qc2_failed),
            ("qc2 pd mode", qc2_pd_mode),
            ("qc3", qc3),
            ("qc3 untested", qc3_untested),
            ("probe", probe),
            ("probe no qc", probe_failed),
            ("scp", scp),
            ("scp output", scp_output),
            ("scp failed", scp_failed),
            ("scp probing", scp_probing),
            ("fcp", fcp),
            ("fcp choosing", fcp_choosing),
            ("fcp failed", fcp_failed),
            ("afc", afc),
            ("afc untested", afc_untested),
            ("calibration", calibration),
            ("calibration zero", calibration_zero),
        ];
        for &(name, draw) in pages {
            let mut shown = Canvas::new();
            let mut snapshot = Box::new(Snapshot::EMPTY);
            let passthrough = name == "passthrough overview" || name == "recording overview";
            let level = match name {
                "overview" | "passthrough overview" | "recording overview" => 0,
                _ => 1,
            };
            snapshot.start(NOT_DETAIL, u8::from(passthrough) | level << 2, 0, 1, "test");
            shown.1 = Some(snapshot);
            draw(&mut shown).unwrap();
            let snapshot = shown.1.take().unwrap();
            let raw: Vec<u8> = snapshot.chunks(256).flatten().copied().collect();
            let (redrawn, _, text) = redraw(&Saved::parse(&raw).unwrap()).unwrap();
            assert!(shown.0 == redrawn.0, "{name}: pixels differ");
            assert!(text.lines().count() > 3, "{name}: no text");
        }
    }

    fn qc2_page(canvas: &mut Canvas, page: Qc2) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_qc2(
            canvas,
            &tabs(Tab::Qc2, Level::Tabs, false, &mut strip),
            &page,
        );
        Ok(())
    }

    fn qc2_choosing(canvas: &mut Canvas) -> Result<()> {
        qc2_page(
            canvas,
            Qc2 {
                preview: Some(firmware_core::buttons::Qc2Choice::Off),
                request: Some(Voltage::V12),
                mode: QcMode::Silent,
                status: QcStatus::Active(Voltage::V12, Some(Outcome::Ignored)),
                qc: probed(),
            },
        )
    }

    fn qc2_failed(canvas: &mut Canvas) -> Result<()> {
        qc2_page(
            canvas,
            Qc2 {
                preview: None,
                request: Some(Voltage::V9),
                mode: QcMode::Plain,
                status: QcStatus::Failed(qc_protocol::qc2::Failure::NotDcp),
                qc: QcOffer::default(),
            },
        )
    }

    fn qc2_pd_mode(canvas: &mut Canvas) -> Result<()> {
        qc2_page(
            canvas,
            Qc2 {
                preview: None,
                request: None,
                mode: QcMode::Pd,
                status: QcStatus::Off,
                qc: QcOffer::default(),
            },
        )
    }

    fn qc3_untested(canvas: &mut Canvas) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_qc3(
            canvas,
            &tabs(Tab::Qc3, Level::Tabs, false, &mut strip),
            &Qc3 {
                target_mv: None,
                adjusting: true,
                mode: QcMode::Plain,
                status: QcStatus::Entering,
                qc: QcOffer::default(),
                lines: None,
                reading: None,
            },
        );
        Ok(())
    }

    fn probe(canvas: &mut Canvas) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_probe(
            canvas,
            &tabs(Tab::Qc3, Level::Tabs, false, &mut strip),
            QcStatus::Detecting(qc_protocol::detect::Stage::StepUp(2)),
        );
        Ok(())
    }

    fn probe_failed(canvas: &mut Canvas) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_probe(
            canvas,
            &tabs(Tab::Qc2, Level::Tabs, false, &mut strip),
            QcStatus::Failed(qc_protocol::qc2::Failure::NoEntry),
        );
        Ok(())
    }

    fn scp_page(canvas: &mut Canvas, page: ui::Scp) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_scp(
            canvas,
            &tabs(Tab::Scp, Level::Tabs, false, &mut strip),
            &page,
        );
        Ok(())
    }

    fn scp_output(canvas: &mut Canvas) -> Result<()> {
        let mut selection = firmware_core::scp::Selection::new(scp_fixture_adapter())
            .context("SCP fixture selection")?;
        selection.reset_to(9_000, 2_000);
        scp_page(
            canvas,
            ui::Scp {
                probing: false,
                mode: QcMode::Plain,
                findings: Some(ScpFindings::Confirmed),
                status: Some(single_wire_drive::Status::Output {
                    output: single_wire_drive::Output::Scp(selection.output()),
                    applied: true,
                }),
                selection: Some(selection),
                focus: Some(firmware_core::buttons::PpsFocus::Current),
                active: true,
                reading: Some(Reading {
                    mv: 9_020,
                    ma: 1_480,
                }),
            },
        )
    }

    fn scp_failed(canvas: &mut Canvas) -> Result<()> {
        scp_page(
            canvas,
            ui::Scp {
                probing: false,
                mode: QcMode::Plain,
                findings: Some(ScpFindings::Unverified),
                status: Some(single_wire_drive::Status::Failed(
                    single_wire_drive::Failure::Wire(single_wire_protocols::Error::Crc),
                )),
                selection: None,
                focus: None,
                active: false,
                reading: None,
            },
        )
    }

    fn scp_probing(canvas: &mut Canvas) -> Result<()> {
        scp_page(
            canvas,
            ui::Scp {
                probing: true,
                mode: QcMode::Plain,
                findings: None,
                status: Some(single_wire_drive::Status::Reading),
                selection: None,
                focus: None,
                active: false,
                reading: None,
            },
        )
    }

    fn fcp_page(canvas: &mut Canvas, page: ui::Fcp) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_fcp(
            canvas,
            &tabs(Tab::Fcp, Level::Tabs, false, &mut strip),
            &page,
        );
        Ok(())
    }

    fn fcp_choosing(canvas: &mut Canvas) -> Result<()> {
        let adapter = single_wire_protocols::fcp::Adapter::new(&[5_000, 9_000], Some(18_500))
            .context("FCP adapter")?;
        fcp_page(
            canvas,
            ui::Fcp {
                mode: QcMode::Plain,
                probing: false,
                preview: Some(1),
                adapter: Some(adapter),
                request: Some(5_000),
                status: Some(single_wire_drive::Status::Output {
                    output: single_wire_drive::Output::Fcp(
                        single_wire_protocols::fcp::Output::new(adapter, 5_000)
                            .context("FCP output")?,
                    ),
                    applied: false,
                }),
            },
        )
    }

    fn fcp_failed(canvas: &mut Canvas) -> Result<()> {
        use single_wire_protocols::control::{ControlError, RequestError};
        fcp_page(
            canvas,
            ui::Fcp {
                mode: QcMode::Plain,
                probing: false,
                preview: None,
                adapter: None,
                request: None,
                status: Some(single_wire_drive::Status::Failed(
                    single_wire_drive::Failure::Control(ControlError::Request(RequestError::Power)),
                )),
            },
        )
    }

    fn afc_untested(canvas: &mut Canvas) -> Result<()> {
        let mut strip = Vec::new();
        ui::draw_afc(
            canvas,
            &tabs(Tab::Afc, Level::Tabs, false, &mut strip),
            &ui::Afc {
                mode: QcMode::Plain,
                probing: false,
                preview: None,
                adapter: None,
                request: None,
                status: Some(single_wire_drive::Status::Failed(
                    single_wire_drive::Failure::Silent,
                )),
            },
        );
        Ok(())
    }

    fn calibration_zero(canvas: &mut Canvas) -> Result<()> {
        let wizard = Wizard {
            refusal: Some(firmware_core::calibration::Refusal::Load),
            ..Wizard::new(Calibration::default())
        };
        ui::draw_calibration(
            canvas,
            &Header::Settings,
            &wizard,
            Some(Reading { mv: 5_000, ma: 120 }),
        );
        Ok(())
    }

    // Moving the serial must preserve the stock format for erased, short and
    // full-width serial words, without truncating identification data.
    #[test]
    fn system_info_preserves_serial_format() {
        for (serial, expected) in [
            (None, "SERIAL: -"),
            (Some(0), "SERIAL: 100000"),
            (Some(12_345), "SERIAL: 112345"),
            (Some(u32::MAX), "SERIAL: 14294967295"),
        ] {
            let counters = Counters {
                step: 0,
                sr: 0,
                cr1: 0,
                cr4: 0,
                stack_peak: 0,
                stack_size: 0,
                reg_failures: 0,
                errors: 0,
                reads: 0,
                reset_flags: 0,
                serial,
                temperature: None,
            };
            let info = system_lines(counters, false, "0.11.0")[0];
            assert_eq!(core::str::from_utf8(&info[1]).unwrap().trim_end(), expected);
            assert_eq!(
                core::str::from_utf8(&info[2]).unwrap().trim_end(),
                "VERSION: 0.11.0"
            );
            assert_eq!(
                core::str::from_utf8(&info[3]).unwrap().trim_end(),
                "METER TEMP: ---C"
            );
        }
    }

    fn port_text(observation: Observation) -> String {
        String::from_utf8(
            (0..pd::port_sections(observation))
                .flat_map(|section| pd::port_lines(observation, section).into_iter().flatten())
                .collect(),
        )
        .unwrap()
    }

    fn set_identity(observation: &mut Observation, identity: Answer<Identity>) {
        let port = observation.spr.as_mut().unwrap().partner.port.as_mut();
        port.unwrap().identity = identity;
    }

    // UI-boundary regressions from a real port check capture (a DRP phone as
    // source): received claims are shown decoded, and absent or unknown
    // Product Type VDO layouts never produce USB claims.
    #[test]
    fn port_check_shows_the_received_sink_pdos_and_identity() {
        let mut observation = scanned_port().unwrap();
        let text = port_text(observation);
        for expected in [
            "SINK PDOS:OK",
            "IDENTITY:OK",
            "1 FIX 5.00V 3.00A (15W)",
            "3 VAR 5.0-9.0V 2.00A (18W)",
            "4 PPS 3.3-11.0V 2.20A (24.2W)",
            "VID:04E8 PID:6860",
            "BCD:0201 XID:00000000",
            "UFP:PERIPHERAL",
            "USB DEVICE:Y HOST:Y",
            "MODAL:N CONN:RECEPTACLE",
            "PARTNER:DRP",
            "SOURCE: DRP USB SUSPEND USB DATA",
            "SINK: DRP HIGHER CAP USB DATA DRD",
            "FRS:NONE",
            "DFP:NONE",
            "SPEED:USB3.2 GEN1",
            "USB2:N BB:Y 3.2:N 4:N",
            "ALT MODES: RECONFIG",
            "VBUS REQ:N VCONN:Y",
            "VCONN POWER:1.5W",
        ] {
            assert!(text.contains(expected), "missing: {expected}");
        }
        assert_eq!(pd::port_sections(observation), 5);
        for (objects, sections, ufp) in [
            (vec![0xff00_a041, 0xd040_04e8, 0, 0x6860_0201], 4, false),
            (
                vec![0xff00_a041, 0x5100_0000, 0, 0, 0x6d00_0003, 0, 0x4700_0005],
                5,
                true,
            ),
            (vec![0xff00_8041, 0x5100_0000, 0, 0, 0x6d00_0003], 4, false),
        ] {
            let bytes: Vec<u8> = objects.into_iter().flat_map(u32::to_le_bytes).collect();
            set_identity(
                &mut observation,
                Answer::Value(Identity::decode(&bytes).unwrap()),
            );
            let text = port_text(observation);
            assert_eq!(pd::port_sections(observation), sections);
            assert_eq!(text.contains("SPEED:USB4 GEN3"), ufp);
            if ufp {
                assert!(text.contains("USB2:Y BB:N 3.2:Y 4:Y"));
                assert!(text.contains("ALT MODES:NONE"));
            }
        }
        set_identity(&mut observation, Answer::Nak);
        observation
            .spr
            .as_mut()
            .unwrap()
            .partner
            .port
            .as_mut()
            .unwrap()
            .sink = Answer::NotSent;
        let text = port_text(observation);
        assert!(text.contains("SINK PDOS:NOT DRP"));
        assert!(text.contains("IDENTITY:NAK"));
        assert_eq!(pd::port_sections(observation), 4);
        set_identity(&mut observation, Answer::Timeout);
        assert!(port_text(observation).contains("IDENTITY:NO REPLY"));
    }

    #[test]
    fn charger_keeps_pd_query_tabs_and_asks_for_pd_without_an_offer() {
        let mut observation = Observation::new();
        observation.spr = Some(SprObservation::pending());
        observation.phase = Phase::NoCapabilities;
        assert_eq!(pd::partner_sections(observation), 5);
        for section in pd::CAPABILITY_SECTIONS..pd::CAPABILITY_SECTIONS + 3 {
            let rows = pd::partner_lines(observation, section);
            let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
            assert!(text.contains("CHARGER MUST SUPPORT PD"));
            assert!(!text.contains("WAITING"));
        }
        // A real PD offer must still expose its identity/status sections.
        assert_eq!(pd::partner_sections(five_volt_session()), 5);
    }

    // A successful exchange is not an applied output: the overview must
    // not display an AFC contract until the trigger verifies measured VBUS.
    #[test]
    fn afc_badge_requires_verified_output_and_charger_info_only_claims_detection() {
        let observation = Observation::new();
        let mut sources = Sources {
            observation: &observation,
            lines: None,
            driven: None,
            qc: QcStatus::Off,
            findings: None,
            scp: None,
            vbus_mv: Some(5_000),
        };
        for voltage in single_wire_protocols::afc::Voltage::ALL {
            for applied in [false, true] {
                sources.qc = QcStatus::Afc(
                    1,
                    single_wire_drive::Status::Output {
                        output: single_wire_drive::Output::Afc(voltage),
                        applied,
                    },
                );
                assert_eq!(
                    identify(&sources)
                        == ui::Protocol::Afc {
                            mv: voltage.millivolts()
                        },
                    applied
                );
            }
        }
        for status in [
            single_wire_drive::Status::Detected(single_wire_drive::Adapter::Afc(
                single_wire_protocols::afc::Adapter,
            )),
            single_wire_drive::Status::Stopping,
            single_wire_drive::Status::Failed(single_wire_drive::Failure::Vbus),
        ] {
            sources.qc = QcStatus::Afc(1, status);
            assert!(!matches!(identify(&sources), ui::Protocol::Afc { .. }));
        }
        let rows =
            ui::afc_charger_lines(Some(firmware_core::settings::AfcFindings::Detected), None);
        let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
        assert!(text.contains("AFC DETECTED"));
        assert!(text.contains("5V EXCHANGE CHECKED"));
        assert!(text.contains("9V NOT TESTED"));
        assert!(!text.contains("VOUT:"));
    }

    #[test]
    fn scp_display_distinguishes_evidence_from_an_output_contract() {
        for (findings, expected) in [
            (None, "NOT TESTED YET"),
            (Some(ScpFindings::Unverified), "SUPPORT NOT DETERMINED"),
            (Some(ScpFindings::Confirmed), "RATINGS NOT AVAILABLE"),
            (Some(ScpFindings::Absent), "NO SCP"),
        ] {
            let rows = ui::scp_charger_lines(findings, None, None);
            let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
            assert!(!text.contains("EXPERIMENTAL"));
            assert!(text.contains(expected));
            assert!(!text.contains("NOT SUPPORTED"));
        }
        let rows = ui::scp_charger_lines(
            Some(ScpFindings::Confirmed),
            super::scp_fixture_adapter().capabilities,
            None,
        );
        let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
        assert!(text.contains("RATED V:"));
        assert!(text.contains("RATED I:"));
        assert!(!text.contains("RATINGS NOT AVAILABLE"));

        let observation = Observation::new();
        let mut sources = Sources {
            observation: &observation,
            lines: None,
            driven: None,
            qc: QcStatus::Off,
            findings: None,
            scp: Some(ScpFindings::Confirmed),
            vbus_mv: Some(5_000),
        };
        assert_eq!(identify(&sources), ui::Protocol::ScpDetected);
        sources.vbus_mv = Some(9_000);
        assert_ne!(identify(&sources), ui::Protocol::ScpDetected);
        let pd = five_volt_session();
        sources.observation = &pd;
        sources.vbus_mv = Some(5_000);
        assert!(matches!(identify(&sources), ui::Protocol::Pd { .. }));
    }
}
