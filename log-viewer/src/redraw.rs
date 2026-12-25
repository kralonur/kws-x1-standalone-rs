//! Shared snapshot redraw engine used by both the CLI `screens` tool and the
//! browser WASM log viewer.

use std::convert::Infallible;
use std::io::Write;

use anyhow::{Context, Result};
use embedded_graphics::pixelcolor::{Rgb565, Rgb888};
use embedded_graphics::prelude::*;
use firmware_core::buttons::{Detail, Level, Navigation, Page, QcOffer, Tab};
use firmware_core::panel::{HEIGHT, WIDTH};
use firmware_core::settings::Settings;
use firmware_core::snapshot::{self, Saved, Snapshot};
use image_webp::{ColorType, WebPEncoder};
use qc_protocol::detect::Report;
use u8g2_fonts::{FontRenderer, fonts};

use crate::firmware::ui::{self, Header};

/// Each panel pixel becomes a square this many pixels wide, so the small
/// fonts stay sharp at display width.
pub const SCALE: u32 = 4;

/// Detail pages by their snapshot index (`Detail as u8`).
pub const DETAILS: [Detail; 4] = [Detail::Pd, Detail::Charger, Detail::Cable, Detail::System];

/// Detail list layout, as `draw_detail` uses it: rows start below the
/// header at this y, are this many pixels apart, and this many fit on screen.
const LIST_TOP: usize = ui::LIST_TOP as usize;
const LIST_PITCH: usize = ui::LIST_PITCH as usize;
const LIST_ROWS: usize = ui::LIST_ROWS as usize;
/// The scrollbar starts at this x; the full page leaves it out.
const SCROLLBAR_X: usize = ui::SCROLLBAR_X as usize;

/// The firmware's fonts (`ui.rs`). A snapshot names each string's font by
/// its bounding box, which differs between these. ProFont 12, which older
/// firmware used for `PLAIN`, has t0 12 bold's box, so it redraws in t0.
const FONTS: [FontRenderer; 7] = [
    FontRenderer::new::<fonts::u8g2_font_inb19_mn>(),
    FontRenderer::new::<fonts::u8g2_font_inb27_mn>(),
    FontRenderer::new::<fonts::u8g2_font_t0_16b_mr>(),
    FontRenderer::new::<fonts::u8g2_font_t0_14b_mr>(),
    FontRenderer::new::<fonts::u8g2_font_6x13_mr>(),
    FontRenderer::new::<fonts::u8g2_font_t0_12b_mr>(),
    FontRenderer::new::<fonts::u8g2_font_NokiaSmallPlain_tr>(),
];

/// Character width the text layout assumes, as the list font's.
const TEXT_COLUMN: i32 = 6;

/// This build's commit, as the firmware records it after its version
/// (`firmware/src/logger/snapshot.rs`); empty outside a git checkout.
pub const COMMIT: &str = git_version::git_version!(
    args = ["--always", "--abbrev=12", "--exclude=*", "--dirty=+"],
    fallback = ""
);

/// A frame, and the snapshot it records, if any.
pub struct Canvas(pub Vec<Rgb565>, pub Option<Box<Snapshot>>);

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    pub fn new() -> Self {
        Self(
            vec![Rgb565::BLACK; usize::from(WIDTH) * usize::from(HEIGHT)],
            None,
        )
    }

    /// The frame enlarged by [`SCALE`], as RGB bytes.
    pub fn rgb(&self) -> Vec<u8> {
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

    pub fn scaled_dimensions(&self) -> (u32, u32) {
        (
            u32::from(WIDTH) * SCALE,
            (self.0.len() / usize::from(WIDTH)) as u32 * SCALE,
        )
    }

    /// Encode this frame as a lossless WebP into `writer`.
    pub fn write_webp<W: Write>(&self, writer: W) -> Result<()> {
        let (width, height) = self.scaled_dimensions();
        WebPEncoder::new(writer)
            .encode(&self.rgb(), width, height, ColorType::Rgb8)
            .context("encoding webp")
    }

    /// Encode this frame as a lossless WebP byte vector.
    #[allow(dead_code)]
    pub fn to_webp(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_webp(&mut out)?;
        Ok(out)
    }
}

impl OriginDimensions for Canvas {
    fn size(&self) -> Size {
        Size::new(u32::from(WIDTH), u32::from(HEIGHT))
    }
}

impl ui::Target for Canvas {
    fn background(&self, index: usize) -> Rgb565 {
        self.0[index]
    }

    fn snapshot(&mut self) -> Option<&mut Snapshot> {
        self.1.as_deref_mut()
    }
}

impl DrawTarget for Canvas {
    type Color = Rgb565;
    type Error = Infallible;

    fn fill_solid(
        &mut self,
        area: &embedded_graphics::primitives::Rectangle,
        rgb: Rgb565,
    ) -> Result<(), Self::Error> {
        ui::fill_panel(&mut self.0[..], area, rgb);
        Ok(())
    }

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

/// The offer a finished probe leaves with `report`.
pub fn offer_from(report: Report) -> QcOffer {
    let mut navigation = Navigation::new(Page::default(), Settings::default());
    navigation.finish_probe(report);
    navigation.update(0).0.qc
}

/// The header for `shown` with Left/Right at `level`, as the firmware
/// builds it.
pub fn tabs(shown: Tab, level: Level, passthrough: bool, tabs: &mut Vec<Tab>) -> Header<'_> {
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

/// Page snapshot values read back in the order `ui::values` wrote them,
/// and the page drawn from them with the meter's own renderer.
mod values {
    use std::collections::BTreeSet;
    use std::sync::{Mutex, OnceLock};

    use crate::firmware::ui::{
        self, AvsRange, Header, Kind, Meter, Offer, Peaks, PpsRange, Protocol, Qc2, Qc3, QcMode,
        Reading, Supply, values,
    };
    use crate::line_adc::LineVoltages;
    use crate::qc_drive::Status as QcStatus;
    use crate::single_wire_drive::{
        Adapter as WireAdapter, Failure as Failure1, Output as WireOutput, Status as WireStatus,
    };
    use embedded_graphics::pixelcolor::Rgb565;
    use firmware_core::buttons::{
        Detail, Level, MAX_TABS, PpsFocus, Qc2Choice, QcOffer, SettingsFocus, Tab,
    };
    use firmware_core::calibration::Calibration;
    use firmware_core::dcp::Dcp;
    use firmware_core::energy::Totals;
    use firmware_core::settings::{EnergyMemory, Item, ScpFindings, Settings};
    use firmware_core::snapshot::Reader;
    use qc_protocol::detect::{Outcome, Report, Stage};
    use qc_protocol::qc2::{Failure, Voltage};
    use std::convert::Infallible;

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

    /// Interned static strings for notices passed to `ui::*` renderers so
    /// repeated redraws in a long-lived browser session stay bounded.
    fn text(r: &mut Reader<'_>) -> Option<&'static str> {
        static STRINGS: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
        let text = String::from_utf8_lossy(r.text()?).into_owned();
        let mut set = STRINGS
            .get_or_init(|| Mutex::new(BTreeSet::new()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(&existing) = set.get(text.as_str()) {
            return Some(existing);
        }
        let leaked: &'static str = Box::leak(text.into_boxed_str());
        set.insert(leaked);
        Some(leaked)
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
            16 => Protocol::PdUnheard { mv: a },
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
            9 => QcStatus::AtTarget(voltage(x)?),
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
                    // Earlier snapshots may point to the removed seventh row.
                    6 => SettingsFocus::Row(Item::ChargingLogs),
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
                // Before 12 V, snapshots stored only the presence flag,
                // and row 2 meant OFF. Keep those snapshots at two levels.
                const LEGACY_LEVEL_COUNT: usize = 2;
                let (mode, probing, preview, request) = wire_page(r)?;
                let status = wire_status(r, None)?;
                let detected = flag(r)?;
                let count = r.u8().map_or(LEGACY_LEVEL_COUNT, usize::from);
                let page = ui::Afc {
                    mode,
                    probing,
                    preview,
                    levels: detected.then_some(ui::AFC_LEVELS_MV.get(..count)?),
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

    #[allow(dead_code)]
    pub fn kind_name(kind: u8) -> &'static str {
        match kind {
            values::METER => "Overview",
            values::BADGE => "Overview",
            values::LINES => "Lines",
            values::ENERGY => "Energy",
            values::FIXED => "PD Profiles",
            values::PPS => "PPS",
            values::AVS => "AVS",
            values::SETTINGS => "Settings",
            values::QC2 => "QC2",
            values::QC3 => "QC3",
            values::PROBE => "QC Probe",
            values::SCP => "SCP",
            values::FCP => "FCP",
            values::AFC => "AFC",
            values::CALIBRATION => "Calibration",
            _ => "Page",
        }
    }
}

/// Human-readable name for a saved snapshot's page.
#[allow(dead_code)]
pub fn page_name(saved: &Saved<'_>) -> &'static str {
    if let Some(&detail) = DETAILS.get(usize::from(saved.page)) {
        return match detail {
            Detail::Pd => "PD Info",
            Detail::Charger => "Charger Info",
            Detail::Cable => "Cable Info",
            Detail::System => "System Info",
        };
    }
    for entry in saved.entries() {
        if let snapshot::Entry::Values(kind, _) = entry {
            return values::kind_name(kind);
        }
    }
    "Screen"
}

/// One snapshot as pictures and text: the screen as the meter showed it, and
/// for a detail list also the whole page as one tall picture.
pub fn redraw(saved: &Saved<'_>) -> Result<(Canvas, Option<Canvas>, String)> {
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
fn redraw_values(saved: &Saved<'_>) -> Result<Option<(Canvas, String)>> {
    use firmware_core::snapshot::{Entry, LEVEL_SHIFT, NOT_DETAIL, PASSTHROUGH};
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

/// Every string the page drew, in the meter's fonts on a blank screen, and
/// laid out as text by baseline.
fn redraw_text(saved: &Saved<'_>) -> Result<(Canvas, String)> {
    use embedded_graphics::pixelcolor::raw::RawU16;
    use u8g2_fonts::types::{HorizontalAlignment, VerticalPosition};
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
        let (left, _) = ui::draw_text_run(
            &mut canvas,
            &font,
            content.as_ref(),
            position,
            align,
            Rgb565::from(RawU16::new(text.color)),
        );
        if i32::from(text.y) != ui::HINT_BASELINE {
            lines
                .entry(text.y)
                .or_default()
                .push((left, content.trim().to_owned()));
        }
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
fn redraw_detail(saved: &Saved<'_>, page: Detail) -> Result<(Canvas, Canvas, String)> {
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

/// The version string recorded in a snapshot's raw header (`"<semver>"` or
/// `"<semver> <commit>"`). Read straight from `VERSION_AT`, whose offset stays
/// fixed across formats, so it also works for formats this tool cannot draw.
pub fn raw_version(raw: &[u8]) -> Option<&str> {
    let (&len, version) = raw.get(snapshot::VERSION_AT..)?.split_first()?;
    std::str::from_utf8(version.get(..usize::from(len))?).ok()
}

/// The commit a snapshot's firmware was built from, if it recorded a clean
/// one; older firmware saved only its version. Read straight from the raw
/// header, whose bytes up to the version stay the same in every format, so
/// it also works for formats this tool cannot draw.
pub fn clean_commit(raw: &[u8]) -> Option<&str> {
    let (_, commit) = raw_version(raw)?.split_once(' ')?;
    // Git uses at least 12 digits for our build IDs, and up to 64 for SHA-256.
    ((12..=64).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(commit)
}

/// Assemble journal chunks in recording order. An incomplete snapshot keeps
/// its number but cannot absorb chunks from the next snapshot.
pub fn snapshot_raws<'a>(chunks: impl Iterator<Item = (usize, &'a [u8])>) -> Vec<Option<Vec<u8>>> {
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

#[test]
fn solid_rectangles_match_the_reference_pixel_path() {
    use embedded_graphics::primitives::Rectangle;
    for (x, y, w, h) in [
        (0, 0, 240, 135),
        (0, 0, 0, 120),
        (20, 13, 7, 0),
        (239, 134, 1, 1),
        (-3, -5, 9, 7),
        (-1, 10, 1, 100),
        (239, -4, 1, 155),
        (5, 38, 1, 96),
        (20, 134, 280, 2),
        (240, 135, 2, 2),
        (200, 15, 12, 120),
        (59, 21, 31, 9),
    ] {
        let rect = Rectangle::new(Point::new(x, y), Size::new(w, h));
        let mut reference = Canvas::new();
        let mut actual = Canvas::new();
        reference
            .draw_iter(rect.points().map(|p| Pixel(p, Rgb565::CYAN)))
            .unwrap();
        actual.fill_solid(&rect, Rgb565::CYAN).unwrap();
        assert_eq!(reference.0, actual.0, "{rect:?}");
    }
}
