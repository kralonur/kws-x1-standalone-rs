//! Draws the documentation screenshots using the firmware's page code via
//! `log-viewer`. Values come from meter photos where available; some screens
//! use illustrative values or states.
//!
//! `cargo run -p log-viewer --example screens --locked -- <directory>`
//! writes the Lite gallery. Append `--charging-logs` for the optional full UI.
//!
//! `... -- snapshots <STORAGE.BIN> <directory>` redraws the page snapshots
//! saved on a meter instead, as a WebP and a text file each. Add
//! `--commit <hash>` to select only snapshots from that firmware commit.
//!
//! `... -- example-storage <file>` generates the viewer's synthetic demo.

#[path = "screens/example_storage.rs"]
mod example_storage;

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result};
use embedded_graphics::pixelcolor::Rgb565;
use firmware_core::buttons::{Detail, Level, QcOffer, RippleFocus, SettingsFocus, Tab};
use firmware_core::calibration::{Calibration, Quantity, Step, Wizard};
use firmware_core::energy::Totals;
use firmware_core::pd_cable::{CableReport, CableStatus};
use firmware_core::pd_cable_modes::{Discovery, Status as ModesStatus};
use firmware_core::pd_rx::{AdvertisedPdo, Advertisements};
use firmware_core::pd_sniff::{Entry, Rp};
use firmware_core::pd_spr::{EPR_OBJECTS, EprOffer, SPR_OBJECTS, Supply};
use firmware_core::pd_svids::{Progress, Store};
use firmware_core::power_history::{GraphTrace, GraphWindow, History, Sample};
use firmware_core::ripple::{self, PeakHistory, SAMPLE_COUNT, Scale, Timebase};
use firmware_core::settings::{EnergyMemory, Settings};
use firmware_core::spectrum::Spectrum;
use log_viewer::firmware::pd;
use log_viewer::firmware::pd::{Observation, Phase, SniffObservation, SprObservation};
use log_viewer::firmware::protocol::{Sources, identify};
use log_viewer::firmware::render::{Counters, system_lines};
use log_viewer::firmware::ui::{
    self, GraphView, Header, MAX_OBJECTS, Meter, Peaks, Qc2, Qc3, QcMode, Reading,
};
use log_viewer::line_adc::LineVoltages;
use log_viewer::qc_drive::Status as QcStatus;
use log_viewer::redraw::{COMMIT, Canvas, clean_commit, offer_from, redraw, snapshot_raws, tabs};
use log_viewer::{BUTTON_GAP_MS, FRAME_MS, energy_store, settings_store, single_wire_drive};
use qc_protocol::detect::{Outcome, Report};
use qc_protocol::qc2::Voltage;

/// The system page's timing peaks in ms for the System photo.
const SYSTEM_FRAME_MS: u32 = 6;
const SYSTEM_BUTTON_GAP_MS: u32 = 18;

/// The heartbeat dot's colour on a healthy bus (`ui`'s cyan).
const HEARTBEAT: Rgb565 = Rgb565::new(6, 54, 31);

/// Power Data Object fields (USB PD Tables 6.8, 6.10, 6.13 and 6.15): a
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
/// offers vSafe5V as its first object (USB PD §6.4.1.1), assumed at 3 A.
const AVS_CHARGER: [u32; 2] = [fixed(5_000, 3_000), avs(3_000, 5_000)];
/// PD 3.x as the session records the charger's revision.
const PD3: u8 = 3;
/// Source_Capabilities message header (USB PD Table 6.2): data message 1,
/// from a Source and DFP, PD 3.x (`10` at bits 7..6), its object count at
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
/// The reply's PD revision field: 2 is PD 3.x.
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
        GraphView {
            trace: GraphTrace::Power,
            window: GraphWindow::Min2,
            focus: None,
            reset_hold: 0,
        },
        history.newest_ms(GraphWindow::Min2),
    );
    Ok(())
}

// Two hours of synthetic readings with an early peak, a gap and a taper.
fn two_hour_history() -> History {
    let mut history = History::default();
    for second in 0..7200u32 {
        let mv = 15_000;
        let ma = match second {
            120 => 3000,
            0..=1499 => 2400,
            _ => 2400 - (second - 1500) * 23 / 57,
        };
        let sample = Sample {
            mv,
            ma: ma as u16,
            mw: ma * 15,
        };
        history.sample(
            u64::from(second) * 1000,
            (!(3000..3150).contains(&second)).then_some(sample),
        );
    }
    history.sample(7_200_000, None);
    history
}

fn stats(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_stats(
        canvas,
        &tabs(Tab::Stats, Level::Tabs, false, &mut strip),
        &two_hour_history(),
        GraphWindow::Hour2,
    );
    Ok(())
}

fn graph_seconds(canvas: &mut Canvas, window: GraphWindow) -> Result<()> {
    let mut history = History::default();
    for n in 0..300u64 {
        let ma = match n {
            50 | 215 | 279 => 3000,
            226..=254 => 1050,
            _ => 400 + ((n / 4) % 5) as u16 * 25,
        };
        history.sample(
            n * 100,
            Some(Sample {
                mv: 15000,
                ma,
                mw: u32::from(ma) * 15,
            }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Power,
            window,
            focus: None,
            reset_hold: 0,
        },
        history.newest_ms(window),
    );
    Ok(())
}

fn graph_volts(canvas: &mut Canvas) -> Result<()> {
    let mut history = History::default();
    for i in 0..50u64 {
        let mv = match i {
            0..=9 => 5000,
            10..=18 => 9000,
            19..=31 => 12000,
            32..=43 => 15000,
            _ => 9000,
        };
        history.sample(
            i * 200,
            Some(Sample {
                mv,
                ma: 1000,
                mw: u32::from(mv),
            }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Voltage,
            window: GraphWindow::Sec10,
            focus: None,
            reset_hold: 0,
        },
        history.newest_ms(GraphWindow::Sec10),
    );
    Ok(())
}

fn graph_current(canvas: &mut Canvas) -> Result<()> {
    let mut history = History::default();
    for i in 0..=120 {
        let ma = if i < 40 {
            500
        } else if i < 75 {
            3000
        } else {
            1245
        };
        history.sample(
            i * 1000,
            Some(Sample {
                mv: 9000,
                ma,
                mw: u32::from(ma) * 9,
            }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Current,
            window: GraphWindow::Min2,
            focus: None,
            reset_hold: 0,
        },
        120_000,
    );
    Ok(())
}

fn graph_ten_seconds(canvas: &mut Canvas) -> Result<()> {
    graph_seconds(canvas, GraphWindow::Sec10)
}

fn graph_thirty_seconds(canvas: &mut Canvas) -> Result<()> {
    graph_seconds(canvas, GraphWindow::Sec30)
}

fn three_hour_history() -> History {
    let mut history = History::default();
    for second in 0..10_800u64 {
        let ma = match second {
            120..=149 => 3000,
            0..=2399 => 2200,
            4800..=4859 => 2500,
            _ => 2200 - (second - 2400) as u16 / 4,
        };
        history.sample(
            second * 1000,
            Some(Sample {
                mv: 15000,
                ma,
                mw: u32::from(ma) * 15,
            }),
        );
    }
    history.sample(
        10_800_000,
        Some(Sample {
            mv: 15000,
            ma: 101,
            mw: 1515,
        }),
    );
    history
}

fn csv_graph(canvas: &mut Canvas) -> Result<()> {
    use firmware_core::{
        charging_log::{SECTOR, SECTORS},
        csv_lite::{Disk, Recorder},
    };
    let mut flash = vec![[255_u8; SECTOR]; SECTORS];
    let mut rec = Recorder::default();
    rec.toggle(0, core::array::from_fn(|i| &flash[i][..]));
    for i in 0..=360 {
        if (245..=254).contains(&i) {
            continue;
        }
        let ma = match i {
            0..=20 => 20 + i * 20,
            21..=105 => 420 + (i * 7 % 13),
            106..=315 => 420 - (i - 105) * 17 / 10,
            _ => 22,
        };
        rec.sample(u64::from(i) * 3000, 5000, ma, |j, p, words| {
            for (dst, word) in flash[j][p..p + 8]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(words)
            {
                dst.copy_from_slice(&word.to_le_bytes());
            }
            true
        });
    }
    let disk = Disk::new(core::array::from_fn(|i| &flash[i][..]));
    ui::draw_csv_curve(
        canvas,
        &tabs(Tab::Graph, Level::Page, false, &mut Vec::new()),
        &disk,
        GraphTrace::Power,
    );
    Ok(())
}

fn csv_mark<const OVERVIEW: bool, const STALLED: bool>(canvas: &mut Canvas) -> Result<()> {
    if OVERVIEW {
        overview(canvas)?;
    } else {
        csv_graph(canvas)?;
    }
    ui::logger::csv_recording(canvas, OVERVIEW, STALLED);
    Ok(())
}

fn graph_auto_mixed(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    let mut history = History::default();
    for i in 0..=450 {
        let ma = if i % 10 == 2 { 700 } else { 200 };
        history.sample(
            i * 200,
            Some(Sample {
                mv: 5000,
                ma,
                mw: u32::from(ma) * 5,
            }),
        );
    }
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Power,
            window: GraphWindow::Auto,
            focus: None,
            reset_hold: 0,
        },
        90000,
    );
    Ok(())
}

fn graph_auto<const SECONDS: u64>(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    let mut history = History::default();
    for i in 0..=SECONDS * 5 {
        let fraction = i * 1000 / (SECONDS * 5);
        let ma = match fraction {
            0..=49 => 30 + fraction * 10,
            50..=330 => 530 + (i * 13 % 15),
            331..=344 => 715,
            _ => 530 - (fraction - 345) * 7 / 10,
        };
        history.sample(
            i * 200,
            Some(Sample {
                mv: 5000,
                ma: ma as u16,
                mw: ma as u32 * 5,
            }),
        );
    }
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Power,
            window: GraphWindow::Auto,
            focus: None,
            reset_hold: 0,
        },
        SECONDS * 1000,
    );
    Ok(())
}

fn graph_three_hours(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &three_hour_history(),
        GraphView {
            trace: GraphTrace::Power,
            window: GraphWindow::Hour3,
            focus: None,
            reset_hold: 0,
        },
        10_800_000,
    );
    Ok(())
}

fn scope_graph(
    canvas: &mut Canvas,
    window: GraphWindow,
    focus: Option<firmware_core::buttons::GraphFocus>,
) -> Result<()> {
    use firmware_core::power_history::{Cursors, Frozen};
    let (history, trace, now) = if window == GraphWindow::Hour3 {
        (three_hour_history(), GraphTrace::Power, 10_800_000)
    } else {
        let mut h = History::default();
        for i in 0..150u64 {
            let loss = match i {
                0..=45 => 0,
                46..=53 => 130,
                54..=100 => 65,
                101..=105 => 100,
                _ => 35,
            };
            let mv = 5050 - loss + (i * 73 % 17) as u16;
            h.sample(
                i * 200,
                Some(Sample {
                    mv,
                    ma: 1000,
                    mw: mv.into(),
                }),
            );
        }
        (h, GraphTrace::Voltage, 29_800)
    };
    let mut frozen = Frozen::default();
    let mut cursors = Cursors::default();
    cursors.start();
    (cursors.a, cursors.b) = if trace == GraphTrace::Power {
        // Same historical blocks as in the 360-block view, now followed
        // by 600 one-second averages instead of 20 more blocks.
        (935, 622)
    } else {
        (120, 98)
    };
    if focus == Some(firmware_core::buttons::GraphFocus::History) {
        cursors.history = Some(GraphWindow::Min5);
        cursors.a = 779;
    }
    frozen.update(&history, window, trace, Some(cursors), now);
    let mut strip = Vec::new();
    ui::draw_scope(
        canvas,
        &tabs(
            Tab::Graph,
            if focus.is_some() {
                Level::Page
            } else {
                Level::Tabs
            },
            false,
            &mut strip,
        ),
        &history,
        GraphView {
            trace,
            window,
            focus,
            reset_hold: 0,
        },
        now,
        ui::GraphTools {
            live: history.live(),
            zoom: trace == GraphTrace::Voltage,
            cursors: focus.map(|_| (&frozen, cursors)),
        },
    );
    Ok(())
}
fn cursor_a(canvas: &mut Canvas) -> Result<()> {
    scope_graph(
        canvas,
        GraphWindow::Sec30,
        Some(firmware_core::buttons::GraphFocus::CursorA),
    )
}
fn cursor_b(canvas: &mut Canvas) -> Result<()> {
    scope_graph(
        canvas,
        GraphWindow::Sec30,
        Some(firmware_core::buttons::GraphFocus::CursorB),
    )
}
fn cursor_long(canvas: &mut Canvas) -> Result<()> {
    scope_graph(
        canvas,
        GraphWindow::Hour3,
        Some(firmware_core::buttons::GraphFocus::CursorB),
    )
}
fn historical_peak(canvas: &mut Canvas) -> Result<()> {
    scope_graph(
        canvas,
        GraphWindow::Hour3,
        Some(firmware_core::buttons::GraphFocus::History),
    )
}
fn voltage_zoom(canvas: &mut Canvas) -> Result<()> {
    scope_graph(canvas, GraphWindow::Sec30, None)
}
#[cfg(feature = "instruments")]
fn lab_page<const P: usize>(canvas: &mut Canvas) -> Result<()> {
    use firmware_core::lab::{Controls, Panel, Session};
    let mut session = Session::default();
    let controls = Controls {
        panel: [
            Panel::Session,
            Panel::Energy,
            Panel::Events,
            Panel::Settings,
        ][P],
        edit: if P == 3 { 3 } else { 0 },
        ..Default::default()
    };
    for t in 0..=2500 {
        let ma = if t < 900 {
            1400
        } else if t < 2300 {
            550
        } else {
            22
        };
        session.sample(
            t * 100 + 100,
            Some(firmware_core::power_history::Sample {
                mv: if t < 900 { 9000 } else { 5000 },
                ma,
                mw: u32::from(ma) * if t < 900 { 9 } else { 5 },
            }),
            controls.config,
            false,
        );
    }
    let mut strip = Vec::new();
    ui::lab::draw(
        canvas,
        &tabs(Tab::Stats, Level::Page, false, &mut strip),
        &session,
        controls,
        true,
    );
    Ok(())
}
#[cfg(feature = "instruments")]
fn lab_notice(canvas: &mut Canvas) -> Result<()> {
    overview(canvas)?;
    ui::lab::alert(canvas, false);
    Ok(())
}
#[cfg(feature = "instruments")]
fn lab_trigger(canvas: &mut Canvas) -> Result<()> {
    ripple_example(canvas, Tab::Ripple, Some(RippleFocus::Level))
}
#[cfg(feature = "instruments")]
fn lab_zoom<const POWER: bool>(canvas: &mut Canvas) -> Result<()> {
    let mut history = History::default();
    for i in 0..=600u64 {
        let ma = 540 + (i % 90) as u16 / 4;
        history.sample(
            i * 100,
            Some(Sample {
                mv: 5000,
                ma,
                mw: u32::from(ma) * 5,
            }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_scope(
        canvas,
        &tabs(Tab::Graph, Level::Page, false, &mut strip),
        &history,
        GraphView {
            trace: if POWER {
                GraphTrace::Power
            } else {
                GraphTrace::Current
            },
            window: GraphWindow::Auto,
            focus: Some(firmware_core::buttons::GraphFocus::Trace),
            reset_hold: 0,
        },
        60000,
        ui::GraphTools {
            live: history.live(),
            zoom: true,
            cursors: None,
        },
    );
    Ok(())
}
// Same simulated session for the four views. Startup at zero and a
// power change 75 s ago stay in AUTO but must not flatten DETAIL.
#[cfg(feature = "instruments")]
fn detail_graph<const N: u8>(canvas: &mut Canvas) -> Result<()> {
    use GraphWindow::*;
    use firmware_core::buttons::GraphFocus;
    let (trace, window, focus) = match N {
        0 => (GraphTrace::Power, Auto, None),
        1 => (GraphTrace::Power, Detail60, None),
        2 => (GraphTrace::Current, Detail30, Some(GraphFocus::Trace)),
        _ => (GraphTrace::Voltage, Detail10, Some(GraphFocus::Window)),
    };
    let mut history = History::default();
    for i in 0..=2400u64 {
        let ma = if i < 18 {
            0
        } else if i < 2025 {
            1570
        } else {
            1480 - ((i - 2025) / 7) as u16 + ((i * 37 + i / 5) % 9) as u16
        };
        let mv = 9040 + ((i * 41 + i / 8) % 11) as u16;
        history.sample(
            i * 200,
            Some(Sample {
                mv,
                ma,
                mw: u32::from(mv) * u32::from(ma) / 1000,
            }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_scope(
        canvas,
        &tabs(
            Tab::Graph,
            if focus.is_some() {
                Level::Page
            } else {
                Level::Tabs
            },
            false,
            &mut strip,
        ),
        &history,
        GraphView {
            trace,
            window,
            focus,
            reset_hold: 0,
        },
        480000,
        ui::GraphTools {
            live: history.live(),
            zoom: true,
            cursors: None,
        },
    );
    Ok(())
}
fn voltage_dips(canvas: &mut Canvas) -> Result<()> {
    let mut d = firmware_core::dips::Detector::default();
    for i in 0..30 {
        d.sample(
            i * 100,
            Some(if (20..=23).contains(&i) { 4210 } else { 5020 }),
        );
    }
    let mut strip = Vec::new();
    ui::draw_dips(
        canvas,
        &tabs(Tab::Stats, Level::Page, false, &mut strip),
        &d,
    );
    Ok(())
}
fn graph_two_hours(canvas: &mut Canvas) -> Result<()> {
    let history = two_hour_history();
    let mut strip = Vec::new();
    ui::draw_graph(
        canvas,
        &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
        &history,
        GraphView {
            trace: GraphTrace::Power,
            window: GraphWindow::Hour2,
            focus: None,
            reset_hold: 0,
        },
        history.newest_ms(GraphWindow::Hour2),
    );
    Ok(())
}

/// Ripple photo (issue #10): 64 mV peak-to-peak and 19.6 mV RMS at 27.9 kHz
/// on 4.880 V and 2.792 A, held at 20 us/div, automatic 20 mV/div: a
/// sawtooth rising fast and falling slowly.
fn ripple_example(canvas: &mut Canvas, tab: Tab, focus: Option<RippleFocus>) -> Result<()> {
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
    let mut fft = firmware_core::spectrum::Options::default();
    if tab == Tab::Spectrum && focus.is_some() {
        fft.hold = true;
        fft.average = firmware_core::spectrum::Average::Eight;
        let mut filter = firmware_core::spectrum::Filter::default();
        let other = std::array::from_fn(|i| samples[i * 2 % SAMPLE_COUNT]);
        filter.capture(&other, &mut [0.; SAMPLE_COUNT], timebase, fft);
        for _ in 0..12 {
            reading.spectrum = filter.capture(&samples, &mut [0.; SAMPLE_COUNT], timebase, fft);
        }
    } else {
        reading.spectrum = Spectrum::new(&samples, &mut [0.0; SAMPLE_COUNT]);
    }
    let mut strip = Vec::new();
    #[cfg(feature = "instruments")]
    let draw = ui::draw_configured;
    #[cfg(not(feature = "instruments"))]
    let draw = ui::draw_ripple;
    draw(
        canvas,
        &tabs(
            tab,
            if focus.is_some() {
                Level::Page
            } else {
                Level::Tabs
            },
            false,
            &mut strip,
        ),
        &ui::Ripple {
            digits: None,
            fft,
            spectrum: tab == Tab::Spectrum,
            reading: Some(&reading),
            reference: Some(RIPPLE_REFERENCE),
            bus: Some(Reading {
                mv: 4_880,
                ma: 2_792,
            }),
            hold: !fft.hold,
            timebase,
            scale: Scale::Auto,
            focus,
            clock_hz: Some(RIPPLE_CLOCK_HZ),
        },
        #[cfg(feature = "instruments")]
        if focus == Some(RippleFocus::Level) {
            ripple::Trigger {
                edge: ripple::Edge::Fall,
                mv: 15,
                single: true,
                generation: 1,
            }
        } else {
            Default::default()
        },
    );
    Ok(())
}

fn ripple(canvas: &mut Canvas) -> Result<()> {
    ripple_example(canvas, Tab::Ripple, None)
}

fn ripple_edit(canvas: &mut Canvas) -> Result<()> {
    ripple_example(canvas, Tab::Ripple, Some(RippleFocus::Capture))
}

fn fft_peak(canvas: &mut Canvas) -> Result<()> {
    ripple_example(canvas, Tab::Spectrum, Some(RippleFocus::Peak))
}
fn ripple_fft(canvas: &mut Canvas) -> Result<()> {
    ripple_example(canvas, Tab::Spectrum, None)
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

/// AFC layout fixture: 9 V requested and applied.
fn afc(canvas: &mut Canvas) -> Result<()> {
    let mut strip = Vec::new();
    ui::draw_afc(
        canvas,
        &tabs(Tab::Afc, Level::Tabs, false, &mut strip),
        &ui::Afc {
            mode: QcMode::Plain,
            probing: false,
            preview: None,
            levels: Some(ui::AFC_LEVELS_MV),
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
        std::iter::once(pd::lines(&observation))
            .chain(pd::startup_lines(&observation))
            .map(pd::widen)
            .chain(pd::caps_lines(&observation))
            .chain(
                (0..pd::port_sections(&observation))
                    .map(|section| pd::port_lines(&observation, section)),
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
    let sections: Vec<_> = (0..pd::port_sections(&observation))
        .map(|section| pd::port_lines(&observation, section))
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

/// A charger scan that read the SPR offer and optionally an EPR profile.
fn charger_scan(pdos: &[u32], epr: Option<u32>) -> Observation {
    let mut observation = session(pdos, Supply::Fixed, 5_000, 3_000);
    observation.scan_pd = true;
    if let (Some(spr), Some(epr)) = (observation.spr.as_mut(), epr) {
        let mut objects = [0; EPR_OBJECTS];
        objects[..pdos.len()].copy_from_slice(pdos);
        objects[SPR_OBJECTS] = epr;
        spr.epr_offer = EprOffer::Received(objects);
    }
    observation
}

/// Charger photo: the same charger after the full scan received its EPR
/// offer.
fn charger(canvas: &mut Canvas) -> Result<()> {
    let observation = charger_scan(&CHARGER, Some(EPR_28V));
    detail(
        canvas,
        Detail::Charger,
        false,
        charger_sections(observation, Settings::default()),
        0,
    );
    Ok(())
}

#[cfg(feature = "pd-only")]
fn charger_mode<const TEST: bool>(canvas: &mut Canvas) -> Result<()> {
    let mut obs = charger_scan(&CHARGER, Some(EPR_28V));
    obs.scan_pd = !TEST;
    obs.cable_test = TEST;
    obs.listen = Some(Default::default());
    obs.reset_flags = 1;
    let mut strip = Vec::new();
    ui::draw_detail_mode(
        canvas,
        &tabs(Tab::detail(Detail::Charger), Level::Tabs, false, &mut strip),
        Detail::Charger,
        &mut charger_sections(obs, Settings::default()).into_iter(),
        0,
        false,
        TEST,
    );
    Ok(())
}

// A fixture reconstructed from the BPB029 label and screen, not a wire capture.
fn belkin(canvas: &mut Canvas, top: u16) -> Result<()> {
    let objects = [
        fixed(5_000, 3_000),
        fixed(9_000, 3_000),
        fixed(12_000, 3_000),
        fixed(15_000, 3_000),
        fixed(20_000, 2_250),
        avs(3_000, 0),
        pps(5_000, 16_000, 2_800),
    ];
    let sections = charger_sections(charger_scan(&objects, None), Settings::default());
    detail(canvas, Detail::Charger, false, sections, top);
    Ok(())
}

fn belkin_first(canvas: &mut Canvas) -> Result<()> {
    belkin(canvas, 0)
}
fn belkin_avs(canvas: &mut Canvas) -> Result<()> {
    belkin(canvas, 2)
}

/// The Charger page's sections in firmware order.
fn charger_sections(
    observation: Observation,
    findings: Settings,
) -> Vec<[[u8; ui::WIDE_COLUMNS]; 8]> {
    let partner = pd::partner_sections(&observation);
    if cfg!(feature = "pd-only") {
        return (0..partner)
            .map(|section| pd::partner_lines(&observation, section))
            .collect();
    }
    let offer = partner.min(pd::CAPABILITY_SECTIONS);
    let qc = findings.qc_findings;
    (0..offer)
        .map(|section| pd::partner_lines(&observation, section))
        .chain(
            (0..ui::qc_charger_sections(qc))
                .map(|section| pd::widen(ui::qc_charger_lines(qc, QcMode::Pd, section))),
        )
        .chain(
            [
                ui::scp_charger_lines(findings.scp_findings, findings.scp_ratings, None),
                ui::fcp_charger_lines(findings.fcp_findings, None, None),
                ui::afc_charger_lines(findings.afc_findings, None),
            ]
            .map(pd::widen),
        )
        .chain((offer..partner).map(|section| pd::partner_lines(&observation, section)))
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
    /// the fixed Battery count (low nibble; USB PD Table 6.59).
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
    let sections = charger_sections(observation, Settings::default());
    let top = shown_rows(&sections)
        .position(|row| row == "BATTERY")
        .context("no BATTERY row on the Charger page")?;
    detail(canvas, Detail::Charger, false, sections, top as u16);
    Ok(())
}

/// The Cable photos' list: the USB4 cable's E-marker, read under PD 3.x,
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
    let sections: Vec<_> = cable_sections(observation, &CableSvids).collect();
    let top = shown_rows(&sections)
        .position(|row| row.starts_with(heading))
        .with_context(|| format!("no {heading} row on the Cable page"))?;
    detail(canvas, Detail::Cable, false, sections, top as u16);
    Ok(())
}

fn cable_sections(
    observation: Observation,
    svids: &dyn Store,
) -> impl Iterator<Item = [[u8; ui::WIDE_COLUMNS]; 8]> {
    (0..pd::cable_sections(&observation)).map(move |section| {
        let svid = pd::cable_svid_index(&observation, section).and_then(|index| svids.at(index));
        pd::cable_lines(&observation, section, svid, svids, true)
    })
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
    FRAME_MS.store(SYSTEM_FRAME_MS, Ordering::Relaxed);
    BUTTON_GAP_MS.store(SYSTEM_BUTTON_GAP_MS, Ordering::Relaxed);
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
        rd_released_ms: None,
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
    settings_for::<true>(canvas)
}

fn help(canvas: &mut Canvas, page: firmware_core::buttons::ShortcutPage) {
    ui::draw_settings_for::<false>(
        canvas,
        &Header::Settings,
        Settings::default(),
        SettingsFocus::Shortcuts(page),
        settings_store::Status::Saved,
        0,
    );
}

fn settings_for<const LOGS: bool>(canvas: &mut Canvas) -> Result<()> {
    let settings = Settings {
        brightness: 4,
        energy_memory: EnergyMemory::Seconds30,
        ..Settings::default()
    };
    ui::draw_settings_for::<LOGS>(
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
    canvas
        .write_webp(BufWriter::new(file))
        .with_context(|| format!("encoding {}", path.display()))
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
    let first = args.next().context(
        "usage: screens <directory> [--charging-logs] | snapshots <STORAGE.BIN> <directory> | example-storage <file>",
    )?;
    if first == "example-storage" {
        let (Some(output), None) = (args.next(), args.next()) else {
            anyhow::bail!("usage: screens example-storage <file>");
        };
        return example_storage::write(Path::new(&output));
    }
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
    let logs = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--charging-logs"), None) => true,
        _ => anyhow::bail!("usage: screens <directory> [--charging-logs]"),
    };
    let directory = PathBuf::from(first);
    let pages: &[(&str, Draw)] = &[
        ("overview_screen", overview),
        ("lines_screen", lines),
        ("energy_screen", energy),
        ("graph_screen", graph),
        ("graph_volts", graph_volts),
        ("graph_current", graph_current),
        ("cursor_a", cursor_a),
        ("cursor_b", cursor_b),
        ("cursor_3h", cursor_long),
        ("historical_peak", historical_peak),
        ("voltage_zoom", voltage_zoom),
        ("voltage_dips", voltage_dips),
        ("fft_peak", fft_peak),
        ("graph_10s", graph_ten_seconds),
        ("graph_30s", graph_thirty_seconds),
        ("graph_2h", graph_two_hours),
        ("graph_3h", graph_three_hours),
        ("csv_graph", csv_graph),
        ("csv_no_data", csv_mark::<true, true>),
        ("csv_no_data_page", csv_mark::<false, true>),
        ("graph_auto_mixed", graph_auto_mixed),
        ("graph_auto", graph_auto::<2244>),
        ("graph_auto_long", graph_auto::<7199>),
        ("stats_screen", stats),
        ("ripple_screen", ripple),
        ("ripple_edit", ripple_edit),
        ("ripple_fft", ripple_fft),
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
        #[cfg(feature = "instruments")]
        ("lab_session", lab_page::<0>),
        #[cfg(feature = "instruments")]
        ("lab_energy", lab_page::<1>),
        #[cfg(feature = "instruments")]
        ("lab_events", lab_page::<2>),
        #[cfg(feature = "instruments")]
        ("lab_config", lab_page::<3>),
        #[cfg(feature = "instruments")]
        ("lab_notice", lab_notice),
        #[cfg(feature = "instruments")]
        ("lab_trigger", lab_trigger),
        #[cfg(feature = "instruments")]
        ("lab_zoom_a", lab_zoom::<false>),
        #[cfg(feature = "instruments")]
        ("lab_zoom_w", lab_zoom::<true>),
        #[cfg(feature = "instruments")]
        ("detail_auto", detail_graph::<0>),
        #[cfg(feature = "instruments")]
        ("detail_w_60s", detail_graph::<1>),
        #[cfg(feature = "instruments")]
        ("detail_a_30s", detail_graph::<2>),
        #[cfg(feature = "instruments")]
        ("detail_v_10s", detail_graph::<3>),
        ("charger_screen", charger),
        #[cfg(feature = "pd-only")]
        ("charger_refresh", charger_mode::<false>),
        #[cfg(feature = "pd-only")]
        ("charger_5a", charger_mode::<true>),
        ("belkin_1", belkin_first),
        ("belkin_2", belkin_avs),
        ("charger_battery_screen", charger_battery),
        ("cable_screen", cable),
        ("cable_details_screen", cable_details),
        ("system_screen", system),
        (
            "settings_screen",
            if logs {
                settings
            } else {
                settings_for::<false>
            },
        ),
        ("charging_logs_screen", charging_logs),
        ("calibration_screen", calibration),
        ("passthrough_overview_screen", passthrough_overview),
        ("recording_overview_screen", recording_overview),
        ("pd_sniff_screen", pd_sniff),
    ];
    if !logs {
        for page in firmware_core::buttons::ShortcutPage::ALL {
            let mut canvas = Canvas::new();
            help(&mut canvas, page);
            save(
                &directory,
                &format!("shortcuts_{:02}", page as u8 + 1),
                &canvas,
            )?;
        }
    }
    for &(name, draw) in pages {
        if cfg!(feature = "pd-only")
            && matches!(
                name,
                "qc2_screen"
                    | "qc3_screen"
                    | "scp_screen"
                    | "charger_scp_screen"
                    | "fcp_screen"
                    | "afc_screen"
            )
        {
            continue;
        }
        if logs
            && matches!(
                name,
                "cursor_a"
                    | "cursor_b"
                    | "cursor_3h"
                    | "historical_peak"
                    | "csv_graph"
                    | "voltage_zoom"
                    | "voltage_dips"
                    | "fft_peak"
            )
        {
            continue;
        }
        if !logs && matches!(name, "charging_logs_screen" | "recording_overview_screen") {
            continue;
        }
        let mut canvas = Canvas::new();
        draw(&mut canvas)?;
        save(&directory, name, &canvas)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use embedded_graphics::prelude::RgbColor;
    use firmware_core::settings::ScpFindings;
    use firmware_core::snapshot::{NOT_DETAIL, SCROLLING, Saved, Snapshot};
    use pd_protocol::{pd_partner::Answer, pd_port::Identity};

    fn compact(row: &[u8]) -> String {
        std::str::from_utf8(row)
            .unwrap()
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn source_power_belkin_large_and_aligned() {
        let obs = charger_scan(
            &[
                fixed(5000, 3000),
                fixed(9000, 3000),
                fixed(12000, 3000),
                fixed(15000, 3000),
                fixed(20000, 2250),
                0xe004_b000,
                pps(5000, 16000, 2800),
            ],
            None,
        );
        let rows = pd::partner_lines(&obs, 0);
        for (row, want) in rows[1..].iter().zip([
            "1 FIX 5V 3A 15W",
            "2 FIX 9V 3A 27W",
            "3 FIX 12V 3A 36W",
            "4 FIX 15V 3A 45W",
            "5 FIX 20V 2.25A 45W",
            "6 AVS 9-15V 3A 45W",
            "7 PPS 5-16V 2.8A 44.8W",
        ]) {
            assert_eq!(compact(row), want);
            assert_eq!(row[25], b'W');
            assert!(row[26..].iter().all(|&b| b == b' '));
        }
    }

    #[test]
    fn source_power_uses_both_avs_bands_and_epr_rating() {
        let obs = charger_scan(
            &[
                fixed(5000, 3000),
                avs(3000, 2000),
                avs(3000, 3250),
                avs(3000, 3000),
            ],
            Some(0xd000_0000 | (480 << 17) | (150 << 8) | 140),
        );
        let rows = pd::partner_lines(&obs, 0);
        assert_eq!(compact(&rows[2]), "2 AVS 9-20V 3/2A 45W");
        assert_eq!(compact(&rows[3]), "3 AVS 9-20V 3/3.25A 65W");
        assert_eq!(compact(&rows[4]), "4 AVS 9-20V 3A 60W");
        assert_eq!(compact(&rows[5]), "8 EAVS 15-48V 140W");
    }

    #[test]
    fn source_power_limited_pps_needs_a_real_rating() {
        use pd_protocol::pd_partner::SourceExtended;
        let limited = 1 << 27;
        let mut obs = charger_scan(
            &[
                fixed(5000, 3000),
                pps(3300, 11000, 5000) | limited,
                pps(3300, 11000, 2200) | limited,
                pps(3300, 11000, 5000),
            ],
            None,
        );
        assert_eq!(
            compact(&pd::partner_lines(&obs, 0)[2]),
            "2 PPS 3.3-11V 5A LIM"
        );
        let mut data = [0; 24];
        for pdp in [0, 45] {
            data[23] = pdp;
            obs.spr.as_mut().unwrap().partner.source_extended =
                Answer::Value(SourceExtended::decode(&data).unwrap());
            let rows = pd::partner_lines(&obs, 0);
            if pdp == 0 {
                assert!(compact(&rows[2]).ends_with("LIM"));
                continue;
            }
            assert_eq!(compact(&rows[2]), "2 PPS 3.3-11V 5A 45W");
            assert_eq!(compact(&rows[3]), "3 PPS 3.3-11V 2.2A 24.2W");
            assert_eq!(compact(&rows[4]), "4 PPS 3.3-11V 5A 55W");
        }
    }

    #[test]
    fn source_power_keeps_the_cable_warning_and_second_page() {
        let mut obs = charger_scan(&[fixed(5000, 3000), fixed(20000, 3000)], None);
        let mut objects = [fixed(20000, 5000); EPR_OBJECTS];
        objects[0] = fixed(5000, 3000);
        objects[10] = fixed(48000, 5000);
        obs.spr.as_mut().unwrap().epr_offer = EprOffer::Received(objects);
        let rows = pd::partner_lines(&obs, 0);
        assert_eq!(compact(&rows[2]), "2 FIX 20V 5A 100W*");
        let more = pd::partner_lines(&obs, 1);
        assert_eq!(compact(&more[3]), "11 FIX 48V 5A 240W");
        assert_eq!(compact(&more[4]), "* ONLY WITH 5A CABLE");
    }

    #[test]
    fn source_power_passive_and_unusual_profiles() {
        let mut obs = sniffing();
        let sniff = obs.sniff.as_mut().unwrap();
        sniff.caps[0] = fixed(5050, 3250);
        sniff.caps[1] = 0x8000_0000 | (240 << 20) | (100 << 10) | 250;
        sniff.caps[2] = 0x4000_0000 | (240 << 20) | (100 << 10) | 101;
        sniff.caps[3] = 0xf000_1234;
        sniff.caps[4] = pps(3300, 21000, 5000) | (1 << 27);
        let rows = pd::caps_lines(&obs).unwrap();
        assert_eq!(compact(&rows[1]), "1 FIX 5.05V 3.25A 16.41W");
        assert_eq!(compact(&rows[2]), "2 VAR 5-12V 2.5A 30W");
        assert_eq!(compact(&rows[3]), "3 BAT 5-12V 25.25W");
        assert_eq!(compact(&rows[4]), "4 RAW F0001234");
        assert_eq!(compact(&rows[5]), "5 PPS 3.3-21V 5A LIM");
        assert_eq!(compact(&rows[6]), "6 PPS 3.3-21V 5A 105W");
    }

    #[test]
    fn source_power_long_fields_fit_even_at_wire_limits() {
        let mut obs = charger_scan(&[fixed(5000, 3000)], None);
        for kind in 0..16u32 {
            let raw = (kind << 28) | 0x0fff_fbff;
            obs.spr.as_mut().unwrap().epr_offer = EprOffer::Received([raw; EPR_OBJECTS]);
            let rows = pd::partner_lines(&obs, 1);
            let line = compact(&rows[3]);
            assert!(line.starts_with("11 "));
            assert!(
                line.ends_with('W') || line.ends_with("LIM") || line.contains("RAW "),
                "{line}"
            );
        }
    }

    #[test]
    fn large_text_has_six_rows_and_a_reachable_last_profile() {
        let mut canvas = Canvas::new();
        let mut strip = Vec::new();
        let page = Detail::Charger;
        let mut lines = [[b' '; 24]; 8];
        for (i, row) in lines.iter_mut().enumerate() {
            row[0] = b'0' + i as u8;
        }
        let header = tabs(Tab::detail(page), Level::Page, false, &mut strip);
        let view = ui::draw_detail(
            &mut canvas,
            &header,
            page,
            &mut std::iter::once(lines),
            0,
            true,
        );
        assert_eq!(view.end, 2);
        let mut second = Canvas::new();
        ui::draw_detail(
            &mut second,
            &header,
            page,
            &mut std::iter::once(lines),
            view.end,
            true,
        );
        assert!(canvas.0 != second.0);
    }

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

    // Count work, not host wall time. Compare an AUTO selector frame after
    // three hours with the same trace after wrap, including spikes and gaps.
    #[test]
    fn auto_selector_redraw_work() {
        use embedded_graphics::prelude::*;
        use firmware_core::buttons::GraphFocus;
        struct Counted(Canvas, usize);
        impl OriginDimensions for Counted {
            fn size(&self) -> Size {
                self.0.size()
            }
        }
        impl ui::Target for Counted {
            fn background(&self, index: usize) -> Rgb565 {
                self.0.0[index]
            }
            fn snapshot(&mut self) -> Option<&mut Snapshot> {
                None
            }
        }
        impl DrawTarget for Counted {
            type Color = Rgb565;
            type Error = std::convert::Infallible;
            fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
                &mut self,
                pixels: I,
            ) -> Result<(), Self::Error> {
                self.0
                    .draw_iter(pixels.into_iter().inspect(|_| self.1 += 1))
            }
        }
        for steady in [true, false] {
            let mut h = History::default();
            for i in 0..=56004u64 {
                let ms = i * 200;
                let mv = if steady { 5000 } else { 4990 + (i % 21) as u16 };
                let ma = if steady {
                    1000
                } else if i % 23 == 1 {
                    2800
                } else {
                    300 + (i % 151) as u16
                };
                h.sample(
                    ms,
                    (steady || i % 250 < 230).then_some(Sample {
                        mv,
                        ma,
                        mw: u32::from(mv) * u32::from(ma) / 1000,
                    }),
                );
                if ![300, 3000, 54000, 56004].contains(&i) {
                    continue;
                }
                for (trace, zoom) in [
                    (GraphTrace::Power, false),
                    (GraphTrace::Current, false),
                    (GraphTrace::Voltage, false),
                    (GraphTrace::Voltage, true),
                ] {
                    let mut target = Counted(Canvas::new(), 0);
                    let mut strip = Vec::new();
                    ui::draw_scope(
                        &mut target,
                        &tabs(Tab::Graph, Level::Page, false, &mut strip),
                        &h,
                        GraphView {
                            trace,
                            window: GraphWindow::Auto,
                            focus: Some(GraphFocus::Trace),
                            reset_hold: 0,
                        },
                        ms,
                        ui::GraphTools {
                            live: h.live(),
                            zoom,
                            cursors: None,
                        },
                    );
                    // A dense flat trace used to submit ~89k pixels in this
                    // selector. These fixtures fit under one screen of writes.
                    assert!(
                        (1..=240 * 135).contains(&target.1),
                        "{steady} {i} {trace:?} {zoom}: {}",
                        target.1
                    );
                }
            }
        }
    }

    fn moving_voltage(history: &History, window: GraphWindow, ms: u64) -> Canvas {
        let mut canvas = Canvas::new();
        let mut strip = Vec::new();
        ui::draw_graph(
            &mut canvas,
            &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
            history,
            GraphView {
                trace: GraphTrace::Voltage,
                window,
                focus: None,
                reset_hold: 0,
            },
            ms,
        );
        canvas
    }

    #[test]
    fn auto_keeps_the_first_peak_at_the_left_edge_across_ring_transitions() {
        let mut h = History::default();
        let yellow = Rgb565::new(31, 58, 4);
        for i in 0..=54_000 {
            let ms = i * 200 + 1791;
            let mv = if i < 2 { 15000 } else { 5000 };
            h.sample(
                ms,
                Some(Sample {
                    mv,
                    ma: 1000,
                    mw: mv.into(),
                }),
            );
            if [
                10, 149, 150, 151, 298, 299, 300, 301, 304, 305, 306, 600, 1500, 2999, 3000, 3001,
                3005, 3149, 3150, 9000, 18_000, 36_000, 53_999, 54_000,
            ]
            .contains(&i)
            {
                let canvas = moving_voltage(&h, GraphWindow::Auto, ms);
                assert!(
                    (38..90).any(|y| canvas.0[y * 240 + 4] == yellow),
                    "first peak at {i}"
                );
                assert!(
                    (38..134).any(|y| canvas.0[y * 240 + 233] == yellow),
                    "last point at {i}"
                );
            }
        }
        assert!(h.auto_span().rolling());
        h.sample(
            10_801_991,
            Some(Sample {
                mv: 15000,
                ma: 1000,
                mw: 15000,
            }),
        );
        let auto = moving_voltage(&h, GraphWindow::Auto, 10_801_991);
        assert!((38..90).any(|y| auto.0[y * 240 + 233] == yellow));
    }

    #[test]
    fn auto_reports_elapsed_time_and_caps_at_three_hours() {
        for (page, label) in [
            (graph_auto::<47> as Draw, "AUTO 47s"),
            (graph_auto::<2244>, "AUTO 37m24s"),
            (graph_auto::<7199>, "AUTO 1h59m59s"),
            (graph_auto::<11000>, "AUTO 3h0m0s"),
        ] {
            let text = drawn_text(page, 0);
            assert!(text.contains(label), "{text}");
        }
    }

    #[test]
    fn steep_edge_translates_one_pixel_at_a_time_across_ring_updates() {
        let mut history = History::default();
        let value = |mv| {
            Some(Sample {
                mv,
                ma: 1000,
                mw: u32::from(mv),
            })
        };
        let yellow = Rgb565::new(31, 58, 4);
        for i in 0..50 {
            history.sample(i * 200, value(if i == 25 { 15000 } else { 5000 }));
        }
        let mut last = 118usize;
        let mut first = Vec::new();
        for ms in (10000..=11000).step_by(10) {
            if ms % 100 == 0 {
                history.sample(ms, value(5000));
            }
            let canvas = moving_voltage(&history, GraphWindow::Sec10, ms);
            let peak = canvas.0[62 * 240..63 * 240]
                .iter()
                .rposition(|p| *p == yellow)
                .unwrap();
            assert!(last == peak || last == peak + 1);
            let mut profile = Vec::new();
            for y in 38..=133 {
                let x = y * 240 + peak;
                profile.extend(canvas.0[x - 9..=x + 9].iter().map(|p| *p == yellow));
            }
            if first.is_empty() {
                first = profile.clone();
            }
            assert_eq!(profile, first, "edge changed at {ms} ms");
            last = peak;
        }
        assert_eq!(last, 95);
    }

    #[test]
    fn expanding_to_three_hours_keeps_the_initial_low_segment() {
        let mut history = History::default();
        for s in 0..=600 {
            let mv = if s < 15 { 5000 } else { 15000 };
            history.sample(
                s * 1000,
                Some(Sample {
                    mv,
                    ma: 1000,
                    mw: u32::from(mv),
                }),
            );
        }
        let yellow = Rgb565::new(31, 58, 4);
        for (window, first) in [
            (GraphWindow::Min10, 4),
            (GraphWindow::Min30, 157),
            (GraphWindow::Hour1, 195),
            (GraphWindow::Hour2, 214),
            (GraphWindow::Hour3, 221),
        ] {
            let canvas = moving_voltage(&history, window, 600000);
            let row = &canvas.0[110 * 240..111 * 240];
            // A steep edge is stroked a second time one pixel to the left.
            assert_eq!(row[first], yellow, "{window:?}");
            assert!(!row[..first - 1].contains(&yellow));
            // In hourly views both levels can occupy one column.
            if window.seconds() <= 1800 {
                assert!(row[first + 1..first + 8].contains(&yellow));
            }
            assert!(canvas.0[62 * 240 + first..62 * 240 + first + 9].contains(&yellow));
        }
    }

    #[test]
    fn compressed_columns_retain_short_dips_and_highs() {
        let mut history = History::default();
        for second in 0..=600 {
            let mv = if second == 300 { 5000 } else { 15000 };
            history.sample(
                second * 1000,
                Some(Sample {
                    mv,
                    ma: 1000,
                    mw: u32::from(mv),
                }),
            );
        }
        let canvas = moving_voltage(&history, GraphWindow::Min10, 600000);
        let trace = Rgb565::new(31, 58, 4);
        for y in 62..=110 {
            assert!(canvas.0[y * 240 + 116..y * 240 + 121].contains(&trace));
        }
    }

    #[test]
    fn three_hour_plot_survives_the_end_of_the_time_window() {
        let mut canvas = Canvas::new();
        graph_three_hours(&mut canvas).unwrap();
        let green = Rgb565::new(10, 62, 10);
        // 45 W at the start, then a 37.5 W peak, on a 50 W axis.
        assert!(canvas.0[48 * 240 + 4..48 * 240 + 10].contains(&green));
        assert!(canvas.0[62 * 240 + 102..62 * 240 + 110].contains(&green));
        // The last 30 s start at 108 mA (1.620 W) and end at 101 mA.
        // Even at 3 h the plot now retains the entire taper.
        let history = three_hour_history();
        assert_eq!(
            history
                .recent(GraphWindow::Hour3)
                .nth(GraphWindow::Hour3.points() - 30)
                .flatten()
                .unwrap()
                .mw,
            1620
        );
        assert_eq!(
            history
                .recent(GraphWindow::Hour3)
                .last()
                .flatten()
                .unwrap()
                .mw,
            1515
        );
        // 1.515 W on a 50 W axis rises two pixels above y=133.
        assert_eq!(canvas.0[131 * 240 + 233], green);
    }

    /// Columns of header ink above the plot: muted scale and window text,
    /// and the trace name in its own colour.
    fn graph_header_ink(window: GraphWindow, trace: GraphTrace) -> (Vec<usize>, Vec<usize>) {
        let mut canvas = Canvas::new();
        let mut strip = Vec::new();
        ui::draw_graph(
            &mut canvas,
            &tabs(Tab::Graph, Level::Tabs, false, &mut strip),
            &three_hour_history(),
            GraphView {
                trace,
                window,
                focus: None,
                reset_hold: 0,
            },
            10_800_000,
        );
        let muted = Rgb565::new(21, 43, 22);
        let (mut gray, mut named) = (Vec::new(), Vec::new());
        for y in 23..=37 {
            for x in 0..240 {
                match canvas.0[y * 240 + x] {
                    color
                        if [8, 6, 2]
                            .into_iter()
                            .any(|a| color == blended(muted, Rgb565::BLACK, a)) =>
                    {
                        gray.push(x)
                    }
                    color if color != Rgb565::BLACK => named.push(x),
                    _ => {}
                }
            }
        }
        (gray, named)
    }

    fn blended(ink: Rgb565, bg: Rgb565, a: u16) -> Rgb565 {
        let mix = |x: u8, y: u8| ((u16::from(x) * a + u16::from(y) * (8 - a) + 4) / 8) as u8;
        Rgb565::new(
            mix(ink.r(), bg.r()),
            mix(ink.g(), bg.g()),
            mix(ink.b(), bg.b()),
        )
    }

    fn line_inks() -> [Rgb565; 4] {
        [
            Rgb565::new(31, 58, 4),
            Rgb565::new(6, 54, 31),
            Rgb565::new(10, 62, 10),
            Rgb565::new(30, 61, 30),
        ]
    }

    fn digit_colour(pixel: Rgb565) -> Rgb565 {
        line_inks()
            .into_iter()
            .find(|&ink| {
                [8, 6, 5, 3, 2]
                    .into_iter()
                    .any(|w| pixel == blended(ink, Rgb565::BLACK, w))
            })
            .expect("unexpected shade in a numeric line")
    }

    #[test]
    fn text_keeps_the_original_glyphs_and_bounds_on_light_and_dark_backgrounds() {
        use embedded_graphics::prelude::Point;
        use u8g2_fonts::{
            FontRenderer, fonts,
            types::{FontColor, HorizontalAlignment, VerticalPosition},
        };
        let ascii = (32u8..=126).collect::<Vec<_>>();
        let faces = [
            FontRenderer::new::<fonts::u8g2_font_inb19_mn>(),
            FontRenderer::new::<fonts::u8g2_font_inb27_mn>(),
            FontRenderer::new::<fonts::u8g2_font_t0_16b_mr>(),
            FontRenderer::new::<fonts::u8g2_font_t0_14b_mr>(),
            FontRenderer::new::<fonts::u8g2_font_t0_12b_mr>(),
        ];
        for (i, font) in faces.iter().enumerate() {
            let font = font.clone().with_ignore_unknown_chars(true);
            let chars = if i < 2 {
                b"0123456789.-:".as_slice()
            } else {
                &ascii
            };
            let mut edges = 0;
            for bytes in chars.chunks(7) {
                let content = std::str::from_utf8(bytes).unwrap();
                for (p, align, fg, bg) in [
                    (
                        Point::new(120, 50),
                        HorizontalAlignment::Center,
                        Rgb565::WHITE,
                        Rgb565::BLACK,
                    ),
                    (
                        Point::new(243, 134),
                        HorizontalAlignment::Right,
                        Rgb565::BLACK,
                        Rgb565::CYAN,
                    ),
                    (
                        Point::new(-2, 6),
                        HorizontalAlignment::Left,
                        Rgb565::BLACK,
                        Rgb565::WHITE,
                    ),
                ] {
                    let mut raw = Canvas::new();
                    let mut aa = Canvas::new();
                    raw.0.fill(bg);
                    aa.0.fill(bg);
                    let rect = font
                        .render_aligned(
                            content,
                            p,
                            VerticalPosition::Baseline,
                            align,
                            FontColor::Transparent(fg),
                            &mut raw,
                        )
                        .unwrap();
                    let bounds = ui::draw_text_run(&mut aa, &font, content, p, align, fg);
                    assert_eq!(
                        bounds,
                        rect.map_or((p.x, p.x), |r| (
                            r.top_left.x,
                            r.top_left.x + r.size.width as i32
                        ))
                    );
                    for (&old, &new) in raw.0.iter().zip(&aa.0) {
                        if old == new {
                            continue;
                        }
                        edges += 1;
                        let weight = if old == fg { 6 } else { 2 };
                        let extra = if old == fg { 5 } else { 3 };
                        assert!(
                            new == blended(fg, bg, weight)
                                || (i < 2 && new == blended(fg, bg, extra)),
                            "face {i}, {content:?} changed a stroke or lost a pixel"
                        );
                    }
                }
            }
            assert!(edges > 0, "missing smoothing on face {i}");
        }
    }

    #[test]
    fn large_digits_keep_solid_ink_and_add_inner_and_outer_shades() {
        for draw in [overview as Draw, passthrough_overview, energy] {
            let mut canvas = Canvas::new();
            draw(&mut canvas).unwrap();
            for y in [24, 57, 90] {
                let mut shades = [false; 3];
                for row in canvas.0.chunks_exact(240).skip(y).take(29) {
                    for &c in &row[8..172] {
                        if c != Rgb565::BLACK {
                            let ink = digit_colour(c);
                            shades[if c == ink {
                                0
                            } else if c.g() >= 32 {
                                1
                            } else {
                                2
                            }] = true;
                        }
                    }
                    // Units use the gentler small-font edge weights.
                    for &c in &row[175..] {
                        if c != Rgb565::BLACK {
                            let ink = digit_colour(c);
                            assert!(
                                [8, 6, 2]
                                    .into_iter()
                                    .any(|w| c == blended(ink, Rgb565::BLACK, w))
                            );
                        }
                    }
                }
                assert_eq!(shades, [true; 3]);
            }
        }
    }

    #[test]
    fn energy_sweep_blends_each_edge_with_its_actual_background() {
        let mut canvas = Canvas::new();
        ui::draw_energy(
            &mut canvas,
            &tabs(Tab::Energy, Level::Tabs, false, &mut Vec::new()),
            Totals::default(),
            EnergyMemory::Off,
            energy_store::Status::Ready,
            6,
        );
        let sweep = Rgb565::new(10, 20, 10);
        let mut seen = [false; 2];
        for row in canvas.0.chunks_exact(240).skip(28).take(86) {
            for (x, &c) in row.iter().enumerate().take(227).skip(10) {
                let bg = if x < 120 { sweep } else { Rgb565::BLACK };
                if c == bg || line_inks().contains(&c) {
                    continue;
                }
                assert!(
                    line_inks()
                        .into_iter()
                        .any(|ink| [6, 5, 3, 2].into_iter().any(|a| c == blended(ink, bg, a)))
                );
                seen[usize::from(x >= 120)] = true;
            }
        }
        assert_eq!(seen, [true, true]);
    }

    /// Runs of inked rows between the header rule and the bottom line, each
    /// with its single colour, and the leftmost and rightmost inked columns.
    fn line_runs(canvas: &Canvas, name: &str) -> (Vec<(usize, usize, Rgb565)>, usize, usize) {
        let mut runs: Vec<(usize, usize, Rgb565)> = Vec::new();
        let (mut left, mut right) = (240, 0);
        for y in 22..=117 {
            let mut colors: Vec<Rgb565> = Vec::new();
            for (x, &c) in canvas.0[y * 240..(y + 1) * 240].iter().enumerate() {
                if c != Rgb565::BLACK {
                    (left, right) = (left.min(x), right.max(x));
                    let c = digit_colour(c);
                    if !colors.contains(&c) {
                        colors.push(c);
                    }
                }
            }
            match (colors.as_slice(), runs.last_mut()) {
                ([], _) => {}
                ([color], Some((_, end, run))) if *end + 1 == y && run == color => *end = y,
                ([color], _) => runs.push((y, y, *color)),
                _ => panic!("{name}: row {y} mixes colours"),
            }
        }
        (runs, left, right)
    }

    #[test]
    fn overview_and_energy_show_three_single_colour_lines_without_cards() {
        for (name, draw) in [
            ("overview", overview as Draw),
            ("passthrough overview", passthrough_overview),
            ("energy", energy),
        ] {
            let mut canvas = Canvas::new();
            draw(&mut canvas).unwrap();
            // Each run of inked rows must be one value line in one colour: a
            // card outline or the old MAX card would join or recolour them.
            let (runs, _, _) = line_runs(&canvas, name);
            assert_eq!(runs.len(), 3, "{name}: {runs:?}");
            assert!(runs[0].2 != runs[1].2 && runs[1].2 != runs[2].2 && runs[0].2 != runs[2].2);
            // The power face's digits, 27 rows tall, on every line.
            assert!(
                runs.iter().all(|(top, end, _)| end - top + 1 >= 24),
                "{name}: {runs:?}"
            );
        }
    }

    #[test]
    fn energy_keeps_long_totals_inside_the_screen() {
        // 123.456 Ah, 123456.789 Wh (too long for the power face) and
        // 1234:56:07, a 10-character time that only fits moved right.
        let mut canvas = Canvas::new();
        ui::draw_energy(
            &mut canvas,
            &tabs(Tab::Energy, Level::Tabs, false, &mut Vec::new()),
            Totals {
                ma_ms: 123_456 * MA_MS_PER_MAH,
                uw_ms: 123_456_789 * UW_MS_PER_MWH,
                elapsed_ms: (1234 * 3600 + 56 * 60 + 7) * 1000,
            },
            EnergyMemory::Seconds30,
            energy_store::Status::Ready,
            0,
        );
        let (runs, left, right) = line_runs(&canvas, "long energy");
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert!(left >= 6 && right <= 232, "ink from x {left} to {right}");
    }

    /// Every string `draw` puts on screen, as the PC viewer lists them, with
    /// the snapshot's passthrough and level `flags`.
    #[cfg(feature = "instruments")]
    #[test]
    fn detail_shows_local_units_and_time_without_startup_zero() {
        for (f, n, t, u) in [
            (detail_graph::<1> as Draw, "W-DETAIL", "60s", "mW"),
            (detail_graph::<2> as Draw, "A-DETAIL", "30s", "mA"),
            (detail_graph::<3> as Draw, "V-DETAIL", "10s", "mV"),
        ] {
            let text = drawn_text(f, 0);
            for item in [n, t, u] {
                assert!(text.contains(item), "{item} missing in {text}");
            }
            assert!(!text.contains("AUTO"));
        }
    }
    fn drawn_text(draw: Draw, flags: u8) -> String {
        let mut shown = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, flags, 0, 1, "test");
        shown.1 = Some(snapshot);
        draw(&mut shown).unwrap();
        let raw: Vec<u8> = shown
            .1
            .take()
            .unwrap()
            .chunks(256)
            .flatten()
            .copied()
            .collect();
        redraw(&Saved::parse(&raw).unwrap()).unwrap().2
    }

    #[test]
    fn digits_latch_until_250_ms_but_hold_immediately_matches_the_trace() {
        fn paint<const MS: u64, const HOLD: bool>(canvas: &mut Canvas) -> Result<()> {
            let timebase = Timebase::Us20;
            let make = |amplitude: u16| {
                let mut r = ripple::analyze(
                    &std::array::from_fn(|i| {
                        if i % 2 == 0 {
                            2048 + amplitude
                        } else {
                            2048 - amplitude
                        }
                    }),
                    timebase,
                    128,
                );
                PeakHistory::default().add(&mut r);
                r
            };
            let first = make(256);
            let second = make(0);
            let mut digits = ui::Digits::default();
            digits.update(0, Some(&first), Some(RIPPLE_REFERENCE), None, false);
            digits.update(MS, Some(&second), Some(RIPPLE_REFERENCE), None, HOLD);
            let mut strip = Vec::new();
            ui::draw_ripple(
                canvas,
                &tabs(Tab::Spectrum, Level::Tabs, false, &mut strip),
                &ui::Ripple {
                    digits: Some(&digits),
                    fft: Default::default(),
                    spectrum: true,
                    reading: Some(&second),
                    reference: Some(RIPPLE_REFERENCE),
                    bus: None,
                    hold: HOLD,
                    timebase,
                    scale: Scale::Auto,
                    focus: None,
                    clock_hz: Some(RIPPLE_CLOCK_HZ),
                },
            );
            Ok(())
        }
        let early = drawn_text(paint::<249, false>, 0);
        let late = drawn_text(paint::<250, false>, 0);
        assert!(late.contains("0mV p-p"), "{late}");
        assert_ne!(early, late);
        assert!(drawn_text(paint::<90, true>, 0).contains("0mV p-p"));
    }

    #[test]
    fn scope_pages_distinguish_the_frozen_values_and_observed_duration() {
        let text = drawn_text(cursor_b, 0);
        for value in ["A 5.059V", "B 4.920V"] {
            assert!(text.contains(value), "{text}");
        }
        assert!(drawn_text(cursor_long, 0).contains("45.000W"));
        assert!(drawn_text(voltage_dips, 0).contains("0.300s"));
        assert!(drawn_text(voltage_zoom, 0).contains("4.89-5.09V"));
    }

    #[test]
    fn fft_grid_marks_round_frequencies() {
        // The PC viewer redraws footers itself, so only the p-p line is listed.
        let text = drawn_text(ripple_fft, 0);
        assert!(text.contains("64mV p-p"), "{text}");
        // About 750 kHz across 224 px (8-bit at 20 us/div): ticks every
        // 100 kHz up to 700, 30 px apart, under the axis and clear of the
        // bars above it.
        let mut canvas = Canvas::new();
        ripple_fft(&mut canvas).unwrap();
        let ticks: Vec<usize> = (0..240)
            .filter(|&x| canvas.0[100 * 240 + x] != Rgb565::BLACK)
            .collect();
        assert_eq!(ticks.len(), 7, "{ticks:?}");
        let gaps: Vec<usize> = ticks.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.iter().all(|gap| (29..=31).contains(gap)), "{ticks:?}");
        // A grid like Graph's under the bars: a grid line rises from each
        // tick, the frame closes both sides, and a row crosses at 3/4 of the
        // strongest bin, hidden only where a bar reaches it.
        let rule = Rgb565::new(5, 14, 7);
        let at = |x: usize, y: usize| canvas.0[y * 240 + x];
        assert!(ticks.iter().all(|&x| at(x, 60) == rule), "{ticks:?}");
        assert!(at(7, 77) == rule && at(232, 77) == rule);
        let row = (7..=232).filter(|&x| at(x, 66) == rule).count();
        assert!(row > 215, "{row} of 226");
    }

    #[test]
    fn guide_has_four_readable_rows_per_page_and_distinct_boot_chords() {
        use firmware_core::buttons::ShortcutPage;
        for page in ShortcutPage::ALL {
            let mut canvas = Canvas::new();
            let mut snapshot = Box::new(Snapshot::EMPTY);
            snapshot.start(NOT_DETAIL, 1 << 2, 0, 1, "test");
            snapshot.keep_text();
            canvas.1 = Some(snapshot);
            help(&mut canvas, page);
            let raw: Vec<u8> = canvas
                .1
                .take()
                .unwrap()
                .chunks(256)
                .flatten()
                .copied()
                .collect();
            let saved = Saved::parse(&raw).unwrap();
            let labels: Vec<_> = saved.texts().map(|t| t.text).collect();
            assert_eq!(labels.len(), 12, "{page:?}");
            assert_eq!(labels[0], b"SHORTCUTS");
            assert_eq!(
                labels[1],
                format!("{}/{}", page as u8 + 1, ShortcutPage::ALL.len()).as_bytes()
            );
            assert!(labels[11].ends_with(b"BACK exit"));
            for pair in labels[3..11].as_chunks::<2>().0 {
                assert!(pair[0].len() + pair[1].len() <= 26, "{page:?}");
            }
            if page == ShortcutPage::Graph {
                assert!(labels.contains(&b"History".as_slice()));
            }
            if page == ShortcutPage::Usb {
                assert!(labels.contains(&b"Erase prompt".as_slice()));
            }
        }
    }

    #[test]
    fn lite_menu_fits_shortcuts_below_calibration() {
        let mut canvas = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, 1 << 2, 0, 1, "test");
        snapshot.keep_text();
        canvas.1 = Some(snapshot);
        settings_for::<false>(&mut canvas).unwrap();
        let data: Vec<_> = canvas
            .1
            .take()
            .unwrap()
            .chunks(256)
            .flatten()
            .copied()
            .collect();
        let saved = Saved::parse(&data).unwrap();
        let rows: Vec<_> = saved
            .texts()
            .filter(|t| t.x == 22)
            .map(|t| (t.y, t.text))
            .collect();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].1, b"BRIGHTNESS");
        assert_eq!(rows[4].1, b"CALIBRATION");
        assert_eq!(rows[5].1, b"SHORTCUTS");
        assert_eq!(rows[5].0, 115);
        assert!(!saved.texts().any(|t| t.text == b"CHARGING LOGS"));
    }

    #[test]
    fn settings_end_with_charging_logs_above_the_hint() {
        let text = drawn_text(settings, 1 << 2);
        assert!(
            text.contains("CHARGING LOGS") && !text.contains("TEXT SIZE"),
            "{text}"
        );
        // The sixth row ends before the hint starts.
        let mut canvas = Canvas::new();
        settings(&mut canvas).unwrap();
        let blank = |y: usize| {
            canvas.0[y * 240..(y + 1) * 240]
                .iter()
                .all(|&c| c == Rgb565::BLACK)
        };
        assert!(!blank(114) && (116..=120).all(blank) && !blank(128));
    }

    // A section's rows share one face, picked by its longest row: a short
    // row beside a 29-character one is drawn in the 14 px face too.
    #[test]
    fn detail_section_uses_one_face_for_all_its_rows() {
        let draw = |rows: &[&str]| {
            let mut lines = [[b' '; 36]; 8];
            for (line, row) in lines.iter_mut().zip(rows) {
                line[..row.len()].copy_from_slice(row.as_bytes());
            }
            let mut canvas = Canvas::new();
            ui::draw_detail(
                &mut canvas,
                &tabs(
                    Tab::detail(Detail::System),
                    Level::Tabs,
                    false,
                    &mut Vec::new(),
                ),
                Detail::System,
                &mut [lines].into_iter(),
                0,
                false,
            );
            canvas
        };
        // Rightmost ink of the first row under the heading (baseline 52).
        let right = |canvas: &Canvas| {
            (42..=54)
                .flat_map(|y| (0..232).map(move |x| (x, y)))
                .filter(|&(x, y)| canvas.0[y * 240 + x] != Rgb565::BLACK)
                .map(|(x, _)| x)
                .max()
                .unwrap()
        };
        let alone = draw(&["HEADING", "WWWW"]);
        let beside_long = draw(&["HEADING", "WWWW", "ABCDEFGHIJKLMNOPQRSTUVWXYZABC"]);
        // Four characters 8 px apart, then 7: at least 3 px narrower.
        let (alone, beside_long) = (right(&alone), right(&beside_long));
        assert!(alone >= beside_long + 3, "{alone} against {beside_long}");
    }

    // A footer over 28 characters drops below the 16 px face. Only the
    // three RIPPLE setting hints, which name the next setting and the
    // reset, keep 14 px.
    #[test]
    fn hints_fit_the_large_face() {
        const LONGER: [&str; 3] = [
            "< > time  OK scale  hold OK reset",
            "< > scale  OK run/hold  hold OK reset",
            "< > run/hold  OK time  hold OK reset",
        ];
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../meter-ui/src");
        let mut long = Vec::new();
        for entry in std::fs::read_dir(sources).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            // The UI has no escaped quotes, so every other piece is a literal.
            for literal in source.split('"').skip(1).step_by(2) {
                let hint = ["< ", "OK ", "hold ", "BACK "]
                    .iter()
                    .any(|start| literal.starts_with(start));
                if hint && literal.len() > 28 && !LONGER.contains(&literal) {
                    long.push(format!("{}: {literal}", path.display()));
                }
            }
        }
        assert!(long.is_empty(), "{long:#?}");
    }

    #[test]
    fn overview_shows_thousandths_of_volts_amps_and_watts() {
        // Drawn with a snapshot attached, then redrawn: the redraw lists
        // every string the page put on screen.
        let mut shown = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, 1, 0, 1, "test");
        shown.1 = Some(snapshot);
        passthrough_overview(&mut shown).unwrap();
        let raw: Vec<u8> = shown
            .1
            .take()
            .unwrap()
            .chunks(256)
            .flatten()
            .copied()
            .collect();
        let (_, _, text) = redraw(&Saved::parse(&raw).unwrap()).unwrap();
        // 5055 mV and -509 mA: the current is shown as a magnitude.
        let mw = Reading {
            mv: 5_055,
            ma: -509,
        }
        .mw();
        let watts = format!("{}.{:03}", mw / 1000, mw % 1000);
        for value in ["5.055", "0.509", watts.as_str()] {
            assert!(text.contains(value), "{value} missing from {text}");
        }
    }

    #[test]
    fn three_hour_header_shows_minutes_per_column_clear_of_the_trace_name() {
        // Width of the muted text right of the trace name: the window label.
        let window_ink = |window, trace| {
            let (gray, named) = graph_header_ink(window, trace);
            let first = *named.iter().min().unwrap();
            let last = *named.iter().max().unwrap();
            let label = trace.label();
            assert!(
                gray.iter().all(|&x| x + 2 < first || x > last + 2),
                "{label}: header text overlaps the trace name"
            );
            assert!(
                gray.iter().all(|&x| (6..=232).contains(&x)),
                "{label}: header leaves the plot"
            );
            let right: Vec<_> = gray.into_iter().filter(|&x| x > last).collect();
            right.iter().max().unwrap() - right.iter().min().unwrap()
        };
        for trace in GraphTrace::ALL {
            // "3h 18min/div" against a bare "2h".
            assert!(
                window_ink(GraphWindow::Hour3, trace) > 70,
                "{}",
                trace.label()
            );
            assert!(
                window_ink(GraphWindow::Hour2, trace) < 30,
                "{}",
                trace.label()
            );
        }
    }

    #[test]
    fn voltage_grid_is_visible_through_fill_and_behind_trace() {
        let mut canvas = Canvas::new();
        graph_volts(&mut canvas).unwrap();
        let pixel = |x: usize, y: usize| canvas.0[y * 240 + x];
        let rule = Rgb565::new(5, 14, 7);
        // 20 V full scale, 4 V per row, ten one-second columns.
        for y in [38, 57, 76, 95, 114, 133] {
            assert!(pixel(9, y) == rule);
        }
        for x in [4, 27, 50, 73, 96, 142, 165, 188, 211, 233] {
            assert!(pixel(x, 45) == rule);
            assert!(pixel(x, 123) == rule);
        }
        assert!(pixel(119, 45) != Rgb565::BLACK);
        // A 12 V plateau directly on a grid intersection stays yellow.
        assert!(pixel(119, 76) == Rgb565::new(31, 58, 4));
        assert!(pixel(9, 45) == Rgb565::BLACK);
    }

    #[test]
    fn ripple_uses_the_full_height_and_separates_the_spectrum() {
        let bars = Rgb565::new(22, 16, 29);
        let trace = Rgb565::new(31, 58, 4);
        for focus in [
            None,
            Some(RippleFocus::Time),
            Some(RippleFocus::Scale),
            Some(RippleFocus::Capture),
        ] {
            let mut canvas = Canvas::new();
            ripple_example(&mut canvas, Tab::Ripple, focus).unwrap();
            let (top, step) = if focus.is_some() {
                (40usize, 20)
            } else {
                (37usize, 24)
            };
            for i in 0..=4 {
                let start = (top + i * step) * 240 + 8;
                assert!(
                    canvas.0[start..start + 224]
                        .iter()
                        .all(|c| *c != Rgb565::BLACK)
                );
            }
            let plot = &canvas.0[top * 240..(top + 4 * step + 1) * 240];
            assert!(plot.contains(&trace));
            assert!(!plot.contains(&bars));
        }
        let mut fft = Canvas::new();
        ripple_fft(&mut fft).unwrap();
        assert!(fft.0[55 * 240..100 * 240].contains(&bars));
        assert!(!fft.0[55 * 240..100 * 240].contains(&trace));
    }

    #[test]
    fn a_recording_without_readings_is_yellow_and_clear_of_the_header() {
        let yellow = Rgb565::new(31, 58, 4);
        for (page, saving, stalled) in [
            (
                overview as Draw,
                csv_mark::<true, false> as Draw,
                csv_mark::<true, true> as Draw,
            ),
            (csv_graph, csv_mark::<false, false>, csv_mark::<false, true>),
        ] {
            let paint = |draw: Draw| {
                let mut canvas = Canvas::new();
                draw(&mut canvas).unwrap();
                canvas.0
            };
            let page = paint(page);
            for (mark, color, other) in [
                (saving, Rgb565::RED, yellow),
                (stalled, yellow, Rgb565::RED),
            ] {
                // Only blank header pixels change, and to the state's color.
                let changed: Vec<_> = page
                    .iter()
                    .zip(paint(mark))
                    .enumerate()
                    .filter(|(_, (before, after))| **before != *after)
                    .map(|(at, (before, after))| (at / 240, *before, after))
                    .collect();
                assert!(changed.iter().any(|(_, _, after)| *after == color));
                for (row, before, after) in changed {
                    assert!(row < 20 && before == Rgb565::BLACK && after != other);
                }
            }
        }
    }

    #[test]
    fn saved_csv_curve_has_a_gap_and_empty_recording_has_instructions() {
        let mut canvas = Canvas::new();
        csv_graph(&mut canvas).unwrap();
        let green = canvas.0[38 * 240 + 4]; // horizontal grid
        assert_ne!(green, Rgb565::BLACK);
        let watts = Rgb565::new(10, 62, 10);
        let points = |x: usize| (39..114).any(|y| canvas.0[y * 240 + x] == watts);
        assert!(points(157));
        assert!(!points(163));
        assert!(points(168));
        let disk = firmware_core::csv_lite::Disk::new(core::array::from_fn(|_| &[][..]));
        let mut canvas = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, 0, 0, 1, "test");
        canvas.1 = Some(snapshot);
        ui::draw_csv_curve(
            &mut canvas,
            &tabs(Tab::Graph, Level::Page, false, &mut Vec::new()),
            &disk,
            GraphTrace::Voltage,
        );
        let raw: Vec<u8> = canvas
            .1
            .take()
            .unwrap()
            .chunks(256)
            .flatten()
            .copied()
            .collect();
        let saved = Saved::parse(&raw).unwrap();
        assert!(saved.texts().any(|t| t.text == b"NO SAVED CSV"));
    }

    #[test]
    fn auto_history_marks_the_frozen_resolution_and_measures_across_the_join() {
        use firmware_core::{
            buttons::GraphFocus,
            power_history::{Cursors, Frozen},
        };
        let mut h = History::default();
        for i in 0..=3013 {
            h.sample(
                i * 200,
                Some(Sample {
                    mv: 5000,
                    ma: 200,
                    mw: 1000,
                }),
            );
        }
        let mut f = Frozen::default();
        let mut p = Cursors::default();
        p.start();
        p.history = Some(GraphWindow::Min1);
        f.update(&h, GraphWindow::Auto, GraphTrace::Power, Some(p), 602600);
        h.sample(655000, None);
        for (focus, slot, expected) in [
            (GraphFocus::History, 303, "-1m0.6s  200ms/pt  OK zoom"),
            (GraphFocus::History, 304, "-1m1.6s  1s/pt  OK zoom"),
            (GraphFocus::History, 844, "-10m2.6s  30s/pt  OK zoom"),
            (GraphFocus::CursorB, 302, "dt 1.2s  B-A +0.000W"),
        ] {
            p.a = slot;
            p.b = 304;
            let mut canvas = Canvas::new();
            let mut snapshot = Box::new(Snapshot::EMPTY);
            snapshot.start(NOT_DETAIL, 0, 0, 1, "test");
            canvas.1 = Some(snapshot);
            ui::draw_scope(
                &mut canvas,
                &tabs(Tab::Graph, Level::Page, false, &mut Vec::new()),
                &h,
                GraphView {
                    trace: GraphTrace::Power,
                    window: GraphWindow::Auto,
                    focus: Some(focus),
                    reset_hold: 0,
                },
                655000,
                ui::GraphTools {
                    live: h.live(),
                    zoom: false,
                    cursors: Some((&f, p)),
                },
            );
            let raw: Vec<u8> = canvas
                .1
                .take()
                .unwrap()
                .chunks(256)
                .flatten()
                .copied()
                .collect();
            let saved = Saved::parse(&raw).unwrap();
            assert!(
                saved.texts().any(|t| t.text == expected.as_bytes()),
                "{expected}"
            );
        }
    }

    #[test]
    fn historical_peak_stays_under_the_marker_and_shows_its_own_scale() {
        // Inspect the original snapshot since the PC viewer strips footers.
        let mut canvas = Canvas::new();
        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, 0, 0, 1, "test");
        canvas.1 = Some(snapshot);
        historical_peak(&mut canvas).unwrap();
        let raw: Vec<u8> = canvas
            .1
            .take()
            .unwrap()
            .chunks(256)
            .flatten()
            .copied()
            .collect();
        let saved = Saved::parse(&raw).unwrap();
        for expected in ["HIST 37.500W", "5min", "-1h39m59s  30s/pt  OK zoom"] {
            assert!(
                saved.texts().any(|t| t.text == expected.as_bytes()),
                "{expected}"
            );
        }
        let white = Rgb565::new(30, 61, 30);
        assert_eq!(canvas.0[38 * 240 + 118], white);
        assert_eq!(canvas.0[59 * 240 + 118], white);
    }

    #[test]
    fn graph_readout_follows_trace_and_marks_live_cursor_values() {
        for (page, expected) in [
            (graph_volts as Draw, "9.000V"),
            (voltage_zoom, "5.029V"),
            (graph_current, "1.245A"),
            (graph_three_hours, "1.515W"),
            (cursor_long, "NOW 1.515W"),
            (cursor_b, "NOW 5.029V"),
            (graph, "--W"),
        ] {
            let text = drawn_text(page, 0);
            assert!(text.contains(expected), "missing {expected} in {text}");
        }
    }

    #[test]
    fn graph_readout_keeps_long_values_between_tabs_and_dots() {
        let h = History::default();
        let data = firmware_core::power_history::Frozen::default();
        for trace in GraphTrace::ALL {
            for cursor in [false, true] {
                let mut canvas = Canvas::new();
                let mut strip = Vec::new();
                ui::draw_scope(
                    &mut canvas,
                    &tabs(Tab::Graph, Level::Page, true, &mut strip),
                    &h,
                    GraphView {
                        trace,
                        window: GraphWindow::Hour3,
                        focus: cursor.then_some(firmware_core::buttons::GraphFocus::CursorB),
                        reset_hold: 0,
                    },
                    0,
                    ui::GraphTools {
                        live: Some(Sample {
                            mv: 48000,
                            ma: 17224,
                            mw: 826752,
                        }),
                        zoom: false,
                        cursors: cursor.then_some((&data, Default::default())),
                    },
                );
                let ink = |x: usize| (0..20).any(|y| canvas.0[y * 240 + x] != Rgb565::BLACK);
                assert!(!(112..117).any(ink));
                assert!((117..200).any(ink));
                assert!(!(200..206).any(ink));
            }
        }
    }
    #[test]
    fn graph_has_96_rows_and_stats_uses_the_same_window() {
        let mut canvas = Canvas::new();
        graph_two_hours(&mut canvas).unwrap();
        let row = |y: usize| &canvas.0[240 * y + 4..240 * y + 234];
        assert!(row(38).iter().all(|c| *c != Rgb565::BLACK));
        assert!(row(133).iter().all(|c| *c != Rgb565::BLACK));
        assert!(row(134).iter().all(|c| *c == Rgb565::BLACK));
        let history = two_hour_history();
        assert_eq!(history.max(GraphWindow::Hour2).unwrap().mw, 45000);
        assert!(history.latest().unwrap().mw < 2000);
        let mut stats_page = Canvas::new();
        stats(&mut stats_page).unwrap();
        assert!(stats_page.0 != canvas.0);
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
            &mut charger_sections(observation, Settings::default()).into_iter(),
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
    // lit pixel must match the meter. The FFT draws peak digits over grid
    // lines and bars absent from the text-only replay. Check those exact
    // foreground/background mixtures rather than allowing a tolerance.
    #[test]
    fn snapshot_redraws_every_page_text() {
        let pages: &[(&str, Draw)] = &[
            ("graph", graph),
            ("graph_2h", graph_two_hours),
            ("stats", stats),
            ("ripple", ripple),
            ("ripple_edit", ripple_edit),
            ("ripple_fft", ripple_fft),
        ];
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
            let peak = Rgb565::new(31, 24, 30);
            let grid = Rgb565::new(5, 14, 7);
            let bar = Rgb565::new(22, 16, 29);
            let matching = redrawn
                .0
                .iter()
                .zip(&shown.0)
                .filter(|&(&r, &s)| {
                    r != Rgb565::BLACK
                        && (r == s
                            || name == "ripple_fft"
                                && [2, 6].into_iter().any(|a| {
                                    r == blended(peak, Rgb565::BLACK, a)
                                        && [grid, bar]
                                            .into_iter()
                                            .any(|bg| s == blended(peak, bg, a))
                                }))
                })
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
            ("qc2 already in range", qc2_in_range),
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
            if cfg!(feature = "pd-only")
                && ["probe", "qc", "scp", "fcp", "afc"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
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

    // Older snapshots used row 2 for OFF, not for 12 V.
    #[cfg(not(feature = "pd-only"))]
    #[test]
    fn snapshot_afc_keeps_the_old_off_row() {
        use firmware_core::snapshot::{LEVEL_SHIFT, Values};

        let mut snapshot = Box::new(Snapshot::EMPTY);
        snapshot.start(NOT_DETAIL, (Level::Tabs as u8) << LEVEL_SHIFT, 0, 1, "test");
        let mut values = Values::new(ui::values::AFC);
        values
            .u8(QcMode::Plain as u8)
            .u8(0) // not probing
            .u8(3) // one-based preview of OFF
            .u16(0) // no request
            .u8(0)
            .u8(0) // no status or failure
            .u8(1); // adapter detected, no level count
        snapshot.values(&values);
        let raw: Vec<_> = snapshot.chunks(256).flatten().copied().collect();
        let (redrawn, _, _) = redraw(&Saved::parse(&raw).unwrap()).unwrap();

        let mut expected = Canvas::new();
        ui::draw_afc(
            &mut expected,
            &tabs(Tab::Afc, Level::Tabs, false, &mut Vec::new()),
            &ui::Afc {
                mode: QcMode::Plain,
                probing: false,
                preview: Some(2),
                levels: Some(&ui::AFC_LEVELS_MV[..2]),
                request: None,
                status: None,
            },
        );
        assert!(redrawn.0 == expected.0);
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

    fn qc2_in_range(canvas: &mut Canvas) -> Result<()> {
        qc2_page(
            canvas,
            Qc2 {
                preview: None,
                request: Some(Voltage::V5),
                mode: QcMode::Silent,
                status: QcStatus::AtTarget(Voltage::V5),
                qc: probed(),
            },
        )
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

    // A completed pulse count must not hide missed steps or an absent reading.
    #[test]
    fn qc3_checks_vbus_before_showing_active() {
        for (mv, expected) in [
            (Some(6_590), "CHECK VBUS"),
            (Some(7_100), "CHECK VBUS"),
            (Some(7_299), "ACTIVE"),
            (None, "SENT"),
        ] {
            let mut canvas = Canvas::new();
            let mut snapshot = Box::new(Snapshot::EMPTY);
            snapshot.start(NOT_DETAIL, 0, 0, 1, "test");
            snapshot.keep_text();
            canvas.1 = Some(snapshot);
            ui::draw_qc3(
                &mut canvas,
                &tabs(Tab::Qc3, Level::Tabs, false, &mut Vec::new()),
                &Qc3 {
                    target_mv: Some(7_200),
                    adjusting: false,
                    mode: QcMode::Plain,
                    status: QcStatus::Stepping(7_200),
                    qc: probed(),
                    lines: None,
                    reading: mv.map(|mv| Reading { mv, ma: 0 }),
                },
            );
            let snapshot = canvas.1.unwrap();
            let raw = snapshot.chunks(usize::MAX).next().unwrap();
            let saved = Saved::parse(raw).unwrap();
            assert!(
                saved.texts().any(|t| t.text == expected.as_bytes()),
                "{mv:?}"
            );
        }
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
                levels: None,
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
                rd_released_ms: Some(7),
                serial,
                temperature: None,
            };
            let [info, _, timing] = system_lines(counters, false, "0.11.0");
            assert_eq!(core::str::from_utf8(&info[1]).unwrap().trim_end(), expected);
            assert_eq!(&timing[6][..18], b"CC RD OFF: 0007 MS");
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
            (0..pd::port_sections(&observation))
                .flat_map(|section| pd::port_lines(&observation, section).into_iter().flatten())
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
        assert_eq!(pd::port_sections(&observation), 5);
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
            assert_eq!(pd::port_sections(&observation), sections);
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
        assert_eq!(pd::port_sections(&observation), 4);
        set_identity(&mut observation, Answer::Timeout);
        assert!(port_text(observation).contains("IDENTITY:NO REPLY"));
    }

    // A failed silent restart used to keep offering OK, and both VBUS
    // timeouts produced the same PD Session snapshot.
    #[test]
    fn legacy_pd_restart_distinguishes_the_two_voltage_timeouts() {
        use fusb302_pd::observation::ResetTimeout;
        use fusb302_pd::register::interrupta::I_HARDSENT;

        let mut observation = Observation::new();
        observation.quick_charge = true;
        observation.phase = Phase::Hold;
        assert_eq!(pd::offer(&observation).pd_notice, None);
        observation.phase = Phase::Negotiating;
        assert_eq!(
            pd::offer(&observation).pd_notice,
            Some("Waiting for the charger")
        );

        observation.phase = Phase::Failed;
        observation.rx_error = 0x13;
        observation.restore_unverified = true;
        for (timeout, flags, expected) in [
            (
                ResetTimeout::NoDrop { lowest_mv: 4_680 },
                I_HARDSENT,
                "HR:Y NO DROP MIN:04.68V",
            ),
            (
                ResetTimeout::NoReturn { last_mv: 120 },
                0,
                "HR:- NO 5V  LAST:00.12V",
            ),
        ] {
            observation.rx_flags[0] = flags;
            let mut spr = SprObservation::pending();
            spr.reset_timeout = Some(timeout);
            observation.spr = Some(spr);
            let offer = pd::offer(&observation);
            assert!(offer.quick_charge && !offer.session);
            assert_eq!(offer.pd_notice, Some("Failed - reconnect charger"));
            let rows = pd::lines(&observation);
            assert!(rows[3].starts_with(expected.as_bytes()));
            assert!(rows[5].starts_with(b"ERR:0013"));
            assert!(rows[6].starts_with(b"RESTORE NOT VERIFIED"));
        }
    }

    #[test]
    fn charger_keeps_pd_query_tabs_and_asks_for_pd_without_an_offer() {
        let mut observation = Observation::new();
        observation.spr = Some(SprObservation::pending());
        observation.phase = Phase::NoCapabilities;
        assert_eq!(pd::partner_sections(&observation), 5);
        for section in pd::CAPABILITY_SECTIONS..pd::CAPABILITY_SECTIONS + 3 {
            let rows = pd::partner_lines(&observation, section);
            let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
            assert!(text.contains("CHARGER MUST SUPPORT PD"));
            assert!(!text.contains("WAITING"));
        }
        // A real PD offer must still expose its identity/status sections.
        assert_eq!(pd::partner_sections(&five_volt_session()), 5);
    }

    #[cfg(feature = "pd-only")]
    #[test]
    fn charger_refresh_and_cable_test_have_distinct_guidance() {
        let mut obs = charger_scan(&CHARGER, None);
        obs.listen = Some(Default::default());
        let text = |obs| {
            String::from_utf8(
                charger_sections(obs, Settings::default())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .collect(),
            )
            .unwrap()
        };
        let normal = text(obs);
        assert!(normal.starts_with("CAPABILITIES"));
        assert!(normal.contains("HOLD OK + < FOR 5A TEST"));
        assert!(!normal.contains("BACK ENDS"));
        obs.cable_test = true;
        obs.scan_pd = false;
        let test = text(obs);
        assert!(test.starts_with("5A TEST"));
        assert!(test.contains("BACK ENDS 5A CABLE TEST"));
    }

    #[cfg(feature = "pd-only")]
    #[test]
    fn pd_only_charger_skips_wire_sections_and_preserves_epr() {
        let session = five_volt_session();
        let sections = charger_sections(session, Settings::default());
        let text = String::from_utf8(sections.into_iter().flatten().flatten().collect()).unwrap();
        assert!(text.contains("HOLD OK: PD SCAN"), "{text}");
        assert!(!text.contains("QC/"));
        let scan = charger_scan(&CHARGER, Some(EPR_28V));
        let sections = charger_sections(scan, Settings::default());
        assert_eq!(sections.len(), pd::partner_sections(&scan) as usize);
        let text = String::from_utf8(sections.into_iter().flatten().flatten().collect()).unwrap();
        assert!(text.contains("28V"), "{text}");
        for label in ["QC 2.0", "QC 3.0", "SCP", "FCP", "AFC"] {
            assert!(!text.contains(label), "{label}: {text}");
        }
    }

    // A successful exchange is not an applied output: the overview must
    // not display an AFC contract until the trigger verifies measured VBUS.
    #[cfg(not(feature = "pd-only"))]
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
        assert!(text.contains("9V/12V NOT TESTED"));
        assert!(!text.contains("VOUT:"));

        use firmware_core::afc::{ScanReport, VoltageCheck};
        use firmware_core::settings::AfcFindings;
        let rows = ui::afc_charger_lines(
            Some(AfcFindings::Scanned(ScanReport {
                v9: VoltageCheck::NotVerified,
                v12: VoltageCheck::Verified,
                restore_failed: true,
            })),
            None,
        );
        let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
        assert!(text.contains("9V: NOT VERIFIED"));
        assert!(text.contains("12V: VERIFIED"));
        assert!(text.contains("5V RETURN NOT VERIFIED"));

        // Cancellation before detection must warn without claiming AFC support.
        let rows = ui::afc_charger_lines(
            Some(AfcFindings::Scanned(ScanReport {
                restore_failed: true,
                ..ScanReport::default()
            })),
            None,
        );
        let text = String::from_utf8(rows.into_iter().flatten().collect()).unwrap();
        assert!(text.contains("UNPLUG AND RECONNECT"));
        assert!(!text.contains("AFC DETECTED"));
    }

    #[cfg(not(feature = "pd-only"))]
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
