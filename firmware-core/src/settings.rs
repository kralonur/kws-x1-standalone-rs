//! Display settings changed on the settings page, the mode the next boot
//! starts in, and their flash record encoding. The firmware stores the
//! record; this module only packs it.

use crate::afc::{ScanReport, VoltageCheck};
use crate::calibration::Calibration;
use crate::charger_scan::SILENT_STARTS;
use crate::single_wire::{Failure as WireFailure, Protocol};
use qc_protocol::detect::Report;
use qc_protocol::qc2::Failure;
use single_wire_protocols::scp::Capabilities;

/// Backlight duty levels, percent of the PWM period. The timer needs a
/// compare inside the period, so the top level stays below 100%. 60% is the
/// retained, hardware-tested level.
pub const BRIGHTNESS_PERCENT: [u8; 5] = [20, 40, 60, 80, 95];
/// Index of the 60% level in [`BRIGHTNESS_PERCENT`].
const DEFAULT_BRIGHTNESS: u8 = 2;

/// Result of the last changed-settings save attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveStatus {
    #[default]
    Saved,
    NoSpace,
    WriteFailed,
}

/// Energy checkpoint interval. Off never writes totals and starts each boot
/// from zero; the other choices trade flash endurance for less power-loss lag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnergyMemory {
    #[default]
    Off,
    Seconds5,
    Seconds10,
    Seconds30,
    Seconds60,
}

impl EnergyMemory {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Seconds5,
        Self::Seconds10,
        Self::Seconds30,
        Self::Seconds60,
    ];

    pub fn seconds(self) -> Option<u64> {
        match self {
            Self::Off => None,
            Self::Seconds5 => Some(5),
            Self::Seconds10 => Some(10),
            Self::Seconds30 => Some(30),
            Self::Seconds60 => Some(60),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Seconds5 => "5s",
            Self::Seconds10 => "10s",
            Self::Seconds30 => "30s",
            Self::Seconds60 => "60s",
        }
    }
}

/// What the session timer counts: every second since it started, or only
/// the seconds with a load, pausing while nothing draws current.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimerMode {
    #[default]
    Elapsed,
    Active,
}

/// Timer mode record: tag in the top byte and the mode in bit 16. The
/// settings word has no free bits, so this is a record of its own beside it.
const TIMER_RECORD_TAG: u32 = 0x74;
const TIMER_KIND_SHIFT: u32 = 16;
/// Every bit but the tag and the mode, which a record keeps zero.
const TIMER_UNUSED_MASK: u32 = !(0xff << 24 | 1 << TIMER_KIND_SHIFT);

impl TimerMode {
    pub const ALL: [Self; 2] = [Self::Elapsed, Self::Active];

    pub fn label(self) -> &'static str {
        match self {
            Self::Elapsed => "ELAPSED",
            Self::Active => "ACTIVE",
        }
    }

    /// The flash record keeping `mode`.
    pub fn record(mode: Self) -> u32 {
        TIMER_RECORD_TAG << 24 | (mode as u32) << TIMER_KIND_SHIFT
    }

    /// Unpack [`Self::record`]: `None` unless `word` is one.
    pub fn read(word: u32) -> Option<Self> {
        if word >> 24 != TIMER_RECORD_TAG || word & TIMER_UNUSED_MASK != 0 {
            return None;
        }
        Some(match word >> TIMER_KIND_SHIFT & 1 {
            0 => Self::Elapsed,
            _ => Self::Active,
        })
    }
}

/// How long after the last key the backlight turns off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenTimeout {
    #[default]
    Never,
    Seconds30,
    Minute1,
    Minutes5,
    Minutes10,
}

/// Screen timeout record: tag in the top byte and the choice's position in
/// [`ScreenTimeout::ALL`] below it, beside the full settings word.
const SCREEN_TIMEOUT_TAG: u32 = 0x54;

impl ScreenTimeout {
    pub const ALL: [Self; 5] = [
        Self::Never,
        Self::Seconds30,
        Self::Minute1,
        Self::Minutes5,
        Self::Minutes10,
    ];

    pub fn seconds(self) -> Option<u64> {
        match self {
            Self::Never => None,
            Self::Seconds30 => Some(30),
            Self::Minute1 => Some(60),
            Self::Minutes5 => Some(5 * 60),
            Self::Minutes10 => Some(10 * 60),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "NEVER",
            Self::Seconds30 => "30s",
            Self::Minute1 => "1 min",
            Self::Minutes5 => "5 min",
            Self::Minutes10 => "10 min",
        }
    }

    /// The flash record keeping this choice.
    pub fn record(self) -> u32 {
        SCREEN_TIMEOUT_TAG << 24 | self as u32
    }

    /// Unpack [`Self::record`]: `None` unless `word` is one.
    pub fn read(word: u32) -> Option<Self> {
        let index = word ^ SCREEN_TIMEOUT_TAG << 24;
        Self::ALL.get(index as usize).copied()
    }
}

/// Screen orientation: follow the tilt sensor, or stay fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    Auto,
    Normal,
    Flipped,
}

impl Rotation {
    const ALL: [Self; 3] = [Self::Auto, Self::Normal, Self::Flipped];
}

/// What session the next boot runs. Set, with the screen it opens on
/// ([`Settings::set_next_boot`]), just before the meter restarts the
/// charger (and with it itself) into that mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NextBoot {
    #[default]
    Normal,
    /// The 5 A cable test; that boot clears it.
    CableTest,
    /// PD silent: the sink holds Rd but never acknowledges the charger, so a
    /// USB-C charger falls back to its non-PD mode, where it takes Quick
    /// Charge requests. Kept until OK on a PD tab leaves it.
    QuickCharge,
    /// The full charger scan's first part: PD silent, the Quick Charge probe
    /// runs. Kept until it ends (a charger may restart the meter meanwhile),
    /// then `then_cable_test` picks the PD part.
    ScanQuickCharge { then_cable_test: bool },
    /// The full scan's PD part: a normal session that also asks for the EPR
    /// offer, opening on the charger page; that boot clears it.
    ScanPd,
    /// A local test was interrupted. Return to its tab once, without
    /// silencing PD or carrying findings from the previous attachment.
    LocalProbe,
}

impl NextBoot {
    /// Record values, by position; new values go last, so older records
    /// still decode. Index 6 held Quick Charge with its 3.0 tab, which
    /// [`Screen`] now carries; it still reads as Quick Charge.
    const ALL: [Self; 8] = [
        Self::Normal,
        Self::CableTest,
        Self::QuickCharge,
        Self::ScanQuickCharge {
            then_cable_test: false,
        },
        Self::ScanQuickCharge {
            then_cable_test: true,
        },
        Self::ScanPd,
        Self::QuickCharge,
        Self::LocalProbe,
    ];

    /// PD stays silent in this boot's sink session.
    pub fn silent(self) -> bool {
        matches!(self, Self::QuickCharge | Self::ScanQuickCharge { .. })
    }

    /// The mode lasts one boot, which clears it before any task starts.
    fn one_boot(self) -> bool {
        matches!(self, Self::CableTest | Self::ScanPd | Self::LocalProbe)
    }
}

/// A screen the next boot opens on, as the settings keep it: each of the
/// navigation's tabs, the detail lists at their top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Overview,
    Lines,
    Fixed,
    Pps,
    Qc2,
    Qc3,
    PdDetails,
    Charger,
    Cable,
    System,
    Avs,
    Energy,
    Ripple,
    Scp,
    Fcp,
    Afc,
}

impl Screen {
    /// Record values, by position; new values go last, so older records
    /// still decode.
    const ALL: [Self; 16] = [
        Self::Overview,
        Self::Lines,
        Self::Fixed,
        Self::Pps,
        Self::Qc2,
        Self::Qc3,
        Self::PdDetails,
        Self::Charger,
        Self::Cable,
        Self::System,
        Self::Avs,
        Self::Energy,
        Self::Ripple,
        Self::Scp,
        Self::Fcp,
        Self::Afc,
    ];

    /// 0 for none, else the position in [`Self::ALL`] plus one.
    fn encode(screen: Option<Self>) -> u32 {
        screen.map_or(0, |screen| {
            Self::ALL
                .iter()
                .position(|known| *known == screen)
                .map_or(0, |index| index as u32 + 1)
        })
    }

    /// Unpack [`Self::encode`]: the screen, `Some(None)` for none, or `None`
    /// for an unused value.
    fn decode(bits: u32) -> Option<Option<Self>> {
        match bits {
            0 => Some(None),
            bits => Self::ALL.get(bits as usize - 1).copied().map(Some),
        }
    }
}

/// What a Quick Charge run found, carried from the scan's Quick Charge part
/// to its PD part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QcFindings {
    Failed(Failure),
    Detected(Report),
}

impl QcFindings {
    /// Five bits: 0 none, 1 not a charging port, 2 no Quick Charge, or bit 4
    /// set with the report's 9 V, 12 V, 20 V and steps in bits 0-3.
    fn encode(findings: Option<Self>) -> u32 {
        match findings {
            None => 0,
            Some(Self::Failed(Failure::NotDcp)) => 1,
            Some(Self::Failed(Failure::NoEntry)) => 2,
            Some(Self::Detected(report)) => {
                FINDINGS_DETECTED
                    | u32::from(report.v9)
                    | u32::from(report.v12) << 1
                    | u32::from(report.v20) << 2
                    | u32::from(report.steps) << 3
            }
        }
    }

    /// Unpack [`Self::encode`]: the findings, `Some(None)` for none, or
    /// `None` for an unused value.
    fn decode(bits: u32) -> Option<Option<Self>> {
        Some(match bits {
            0 => None,
            1 => Some(Self::Failed(Failure::NotDcp)),
            2 => Some(Self::Failed(Failure::NoEntry)),
            bits if bits & FINDINGS_DETECTED != 0 && bits <= FINDINGS_MASK => {
                Some(Self::Detected(Report {
                    v9: bits & 1 != 0,
                    v12: bits & 1 << 1 != 0,
                    v20: bits & 1 << 2 != 0,
                    steps: bits & 1 << 3 != 0,
                }))
            }
            _ => return None,
        })
    }
}

/// Findings value bit marking [`Settings::silent_starts`] in the lower bits instead.
const FINDINGS_STARTS: u32 = 1 << 3;
const _: () = assert!((SILENT_STARTS as u32) < FINDINGS_STARTS);
/// Findings value bit marking a probe report.
const FINDINGS_DETECTED: u32 = 1 << 4;
/// Record fields beside the tag: the next boot's position in
/// [`NextBoot::ALL`] (three bits) and the findings (five bits).
const NEXT_BOOT_SHIFT: u32 = 16;
const NEXT_BOOT_MASK: u32 = 0b111;
const FINDINGS_SHIFT: u32 = 19;
const FINDINGS_MASK: u32 = 0b1_1111;
/// Rotation's position in [`Rotation::ALL`] (two bits), and above it the
/// resume screen (six bits). Earlier records kept rotation, at most 2, in
/// the whole byte, so their resume bits read as none.
const ROTATION_SHIFT: u32 = 8;
const ROTATION_MASK: u32 = 0b11;
const RESUME_SHIFT: u32 = 10;
const RESUME_MASK: u32 = 0b11_1111;
const _: () = assert!(Screen::ALL.len() <= RESUME_MASK as usize);

/// Brightness uses only the low three bits; energy memory occupies formerly
/// zero bits 5..3, so old records retain Off. SCP findings use bits 7..6;
/// old records retain an untested result.
const BRIGHTNESS_MASK: u32 = 0b111;
const ENERGY_MEMORY_SHIFT: u32 = 3;
const ENERGY_MEMORY_MASK: u32 = 0b111;
/// Previously reserved settings bits: compact SCP evidence across scan boots.
const SCP_SHIFT: u32 = 6;
const SCP_MASK: u32 = 0b11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScpFindings {
    Unverified,
    /// The settings word says unverified; the ratings clear record keeps the reason.
    Failed(WireFailure),
    Confirmed,
    /// The adapter showed it has no SCP.
    Absent,
}

impl ScpFindings {
    pub fn failed(error: WireFailure) -> Self {
        if error.absent(Protocol::Scp) {
            Self::Absent
        } else {
            Self::Failed(error)
        }
    }

    /// The SCP tab snapshot carries the failure separately in its status.
    pub fn snapshot_code(self) -> u8 {
        match self {
            Self::Unverified | Self::Failed(_) => 0,
            Self::Confirmed => 1,
            Self::Absent => 2,
        }
    }

    fn encode(value: Option<Self>) -> u32 {
        value.map_or(0, |finding| u32::from(finding.snapshot_code()) + 1)
    }

    fn decode(bits: u32) -> Option<Option<Self>> {
        match bits {
            0 => Some(None),
            1 => Some(Some(Self::Unverified)),
            2 => Some(Some(Self::Confirmed)),
            3 => Some(Some(Self::Absent)),
            _ => None,
        }
    }
}

/// What the FCP test found. The settings word has no free bits, so this
/// is kept in a record of its own beside it ([`Self::record`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcpFindings {
    Unverified,
    Failed(WireFailure),
    /// The adapter showed it has no FCP.
    Absent,
    /// The highest voltage the adapter lists in mV, and its rated power in
    /// mW when it reports one.
    Detected {
        max_mv: u16,
        max_power_mw: Option<u32>,
    },
}

/// FCP findings record: tag in the top byte, the kind in bits 17..16 (0 for
/// none), then for a detection the top voltage in 100 mV and the rated power
/// in 500 mW (0 for none) in bits 15..8 and 7..0, the units the adapter
/// reports them in (`single_wire_protocols::fcp`). For an unverified probe
/// the low byte holds the failure code plus one (zero on older scans) and
/// bits 15..8 the register address, if known.
const FCP_RECORD_TAG: u32 = 0xfc;
const FCP_KIND_SHIFT: u32 = 16;
const FCP_STEP_MV: u16 = 100;
const FCP_POWER_STEP_MW: u32 = 500;

impl FcpFindings {
    pub fn failed(error: WireFailure) -> Self {
        if error.absent(Protocol::Fcp) {
            Self::Absent
        } else {
            Self::Failed(error)
        }
    }

    /// What detecting `adapter` found.
    pub fn detected(adapter: single_wire_protocols::fcp::Adapter) -> Self {
        Self::Detected {
            max_mv: adapter.levels().last().copied().unwrap_or(0),
            max_power_mw: adapter.max_power_mw,
        }
    }

    /// The flash record keeping `findings`.
    pub fn record(findings: Option<Self>) -> u32 {
        let (kind, data) = match findings {
            None => (0, 0),
            Some(Self::Unverified) => (1, 0),
            Some(Self::Failed(error)) => (1, error.saved_code()),
            Some(Self::Absent) => (2, 0),
            Some(Self::Detected {
                max_mv,
                max_power_mw,
            }) => {
                let mv = u32::from(max_mv / FCP_STEP_MV).min(0xff);
                let power = max_power_mw.map_or(0, |mw| (mw / FCP_POWER_STEP_MW).min(0xff));
                (3, mv << 8 | power)
            }
        };
        FCP_RECORD_TAG << 24 | kind << FCP_KIND_SHIFT | data
    }

    /// Unpack [`Self::record`]: `None` unless `word` is one.
    pub fn read(word: u32) -> Option<Option<Self>> {
        if word >> 24 != FCP_RECORD_TAG || word >> (FCP_KIND_SHIFT + 2) & 0x3f != 0 {
            return None;
        }
        let (mv, power) = ((word >> 8 & 0xff) as u16, word & 0xff);
        Some(match word >> FCP_KIND_SHIFT & 0b11 {
            0 => None,
            1 => Some(
                WireFailure::from_saved_code(word as u16).map_or(Self::Unverified, Self::Failed),
            ),
            2 => Some(Self::Absent),
            _ => Some(Self::Detected {
                max_mv: mv * FCP_STEP_MV,
                max_power_mw: (power > 0).then_some(power * FCP_POWER_STEP_MW),
            }),
        })
    }
}

/// What the AFC test found, in a record of its own as FCP's is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfcFindings {
    Unverified,
    /// The charger showed it has no AFC.
    Absent,
    /// A complete 5 V AFC ping exchange, with no higher voltage tested.
    Detected,
    Scanned(ScanReport),
}

/// AFC findings record: tag in the top byte and kind in bits 17..16 (0 for
/// none). For detected adapters, 9 V and 12 V checks use two bits each, and
/// one bit flags a failed return to default. Older records leave these
/// bits clear; experimental reply bytes in bits 7..0 are always ignored.
const AFC_RECORD_TAG: u32 = 0xaf;
const AFC_KIND_SHIFT: u32 = 16;
const AFC_9V_SHIFT: u32 = 8;
const AFC_12V_SHIFT: u32 = 10;
const AFC_RESTORE_FAILED: u32 = 1 << 12;

fn afc_check_bits(check: VoltageCheck) -> u32 {
    match check {
        VoltageCheck::NotTested => 0,
        VoltageCheck::NotVerified => 1,
        VoltageCheck::Verified => 2,
    }
}

fn afc_check(bits: u32) -> Option<VoltageCheck> {
    match bits & 0b11 {
        0 => Some(VoltageCheck::NotTested),
        1 => Some(VoltageCheck::NotVerified),
        2 => Some(VoltageCheck::Verified),
        _ => None,
    }
}

impl AfcFindings {
    pub fn restore_failed(self) -> bool {
        matches!(self, Self::Scanned(report) if report.restore_failed)
    }

    /// The flash record keeping `findings`.
    pub fn record(findings: Option<Self>) -> u32 {
        let (kind, report) = match findings {
            None => (0, 0),
            Some(Self::Unverified) => (1, 0),
            Some(Self::Absent) => (2, 0),
            Some(Self::Detected) => (3, 0),
            Some(Self::Scanned(report)) => (
                3,
                (afc_check_bits(report.v9) << AFC_9V_SHIFT)
                    | (afc_check_bits(report.v12) << AFC_12V_SHIFT)
                    | (u32::from(report.restore_failed) * AFC_RESTORE_FAILED),
            ),
        };
        AFC_RECORD_TAG << 24 | kind << AFC_KIND_SHIFT | report
    }

    /// Unpack [`Self::record`]: `None` unless `word` is one.
    pub fn read(word: u32) -> Option<Option<Self>> {
        if word >> 24 != AFC_RECORD_TAG || word >> (AFC_KIND_SHIFT + 2) & 0x3f != 0 {
            return None;
        }
        Some(match word >> AFC_KIND_SHIFT & 0b11 {
            0 => None,
            1 => Some(Self::Unverified),
            2 => Some(Self::Absent),
            _ => {
                let report = ScanReport {
                    v9: afc_check(word >> AFC_9V_SHIFT)?,
                    v12: afc_check(word >> AFC_12V_SHIFT)?,
                    restore_failed: word & AFC_RESTORE_FAILED != 0,
                };
                Some(if report == ScanReport::default() {
                    Self::Detected
                } else {
                    Self::Scanned(report)
                })
            }
        })
    }
}

/// A local scan records these boundaries during QC entry and probing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QcPhase {
    Start,
    Divider,
    Handshake,
    Requests,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointStage {
    Qc(QcPhase),
    Scp,
    Fcp,
    Afc,
}

/// Never a finding or authorization to request a voltage. The QC detected
/// bit selects the original four stages. With it clear, nonzero SCP bits
/// identify the new QC phases. The low nibble of the QC field holds
/// VBUS in both layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanCheckpoint {
    pub stage: CheckpointStage,
    voltage: u8,
}

impl ScanCheckpoint {
    // Fifteen 100 mV bins centred on 5 V (4.3–5.7 V). Zero means unavailable.
    const MIN_MV: u32 = 4300;
    const STEP_MV: u32 = 100;
    const MAX_MV: u32 = Self::MIN_MV + 14 * Self::STEP_MV;

    pub(crate) fn new(stage: CheckpointStage, mv: Option<u32>) -> Self {
        let voltage = mv
            .filter(|mv| (Self::MIN_MV..=Self::MAX_MV).contains(mv))
            .map_or(0, |mv| {
                1 + ((mv - Self::MIN_MV + Self::STEP_MV / 2) / Self::STEP_MV) as u8
            });
        Self { stage, voltage }
    }

    fn encode(self) -> (u32, u32) {
        use CheckpointStage::*;
        let (tag, scp) = match self.stage {
            Qc(QcPhase::Start) => (FINDINGS_DETECTED, 0),
            Scp => (FINDINGS_DETECTED, 1),
            Fcp => (FINDINGS_DETECTED, 2),
            Afc => (FINDINGS_DETECTED, 3),
            Qc(QcPhase::Divider) => (0, 1),
            Qc(QcPhase::Handshake) => (0, 2),
            Qc(QcPhase::Requests) => (0, 3),
        };
        (tag | u32::from(self.voltage), scp)
    }

    fn decode(findings: u32, scp: u32) -> Option<Self> {
        use CheckpointStage::*;
        let stage = if findings & FINDINGS_DETECTED != 0 {
            [Qc(QcPhase::Start), Scp, Fcp, Afc][scp as usize]
        } else {
            Qc(match scp {
                1 => QcPhase::Divider,
                2 => QcPhase::Handshake,
                3 => QcPhase::Requests,
                // Pre-checkpoint markers left both fields zero.
                _ => return None,
            })
        };
        Some(Self {
            stage,
            voltage: (findings & !FINDINGS_DETECTED) as u8,
        })
    }

    /// Only a power loss before QC requests can qualify for identification.
    pub fn early_qc(self) -> bool {
        matches!(
            self.stage,
            CheckpointStage::Qc(QcPhase::Divider | QcPhase::Handshake)
        )
    }

    pub fn vbus_mv(self) -> Option<u16> {
        (self.voltage != 0)
            .then(|| (Self::MIN_MV + u32::from(self.voltage - 1) * Self::STEP_MV) as u16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Index into [`BRIGHTNESS_PERCENT`].
    pub brightness: u8,
    pub rotation: Rotation,
    pub energy_memory: EnergyMemory,
    /// What the timer counts; kept in a record of its own
    /// ([`TimerMode::record`]), which [`Self::encode`] leaves out.
    pub timer_mode: TimerMode,
    /// Kept in a record of its own ([`ScreenTimeout::record`]), like the
    /// timer mode.
    pub screen_timeout: ScreenTimeout,
    pub next_boot: NextBoot,
    /// Identifies an interrupted stage, never a request to repeat it.
    pub scan_checkpoint: Option<ScanCheckpoint>,
    /// The full scan's Quick Charge result, for its PD part to show; that
    /// boot clears it.
    pub qc_findings: Option<QcFindings>,
    /// How often `next_boot` has started in a silent mode ([`SILENT_STARTS`]). Saved in
    /// the place of the findings while there are none.
    pub silent_starts: u8,
    /// Read-only SCP adapter identification, carried into the PD/cable boot.
    pub scp_findings: Option<ScpFindings>,
    /// Reported SCP ratings for display only, kept beside the settings word.
    pub scp_ratings: Option<Capabilities>,
    /// FCP identification, carried as SCP's is; kept in its own record
    /// ([`FcpFindings::record`]), which [`Self::encode`] leaves out.
    pub fcp_findings: Option<FcpFindings>,
    /// AFC identification, carried as FCP's is, in its own record
    /// ([`AfcFindings::record`]).
    pub afc_findings: Option<AfcFindings>,
    /// The screen the next boot opens on; it lasts as long as `next_boot`
    /// (see [`Self::finish_boot`]).
    pub resume: Option<Screen>,
    /// Record on normal boots until the user presses Stop.
    pub log_enabled: bool,
    /// Kept in records of its own beside the settings word
    /// ([`Calibration::records`]); [`Self::encode`] leaves it out.
    pub calibration: Calibration,
}

impl Default for Settings {
    #[inline(never)]
    fn default() -> Self {
        Self {
            brightness: DEFAULT_BRIGHTNESS,
            rotation: Rotation::Auto,
            energy_memory: EnergyMemory::Off,
            timer_mode: TimerMode::Elapsed,
            screen_timeout: ScreenTimeout::Never,
            next_boot: NextBoot::Normal,
            scan_checkpoint: None,
            qc_findings: None,
            silent_starts: 0,
            scp_findings: None,
            scp_ratings: None,
            fcp_findings: None,
            afc_findings: None,
            resume: None,
            log_enabled: false,
            calibration: Calibration::default(),
        }
    }
}

/// Record tag in the top byte of an encoded settings word, so a blank or
/// foreign word never decodes.
const RECORD_TAG: u32 = 0x5f;
/// Same settings layout as RECORD_TAG, with charging logs enabled.
const LOG_ENABLED_TAG: u32 = 0xdf;
/// The QC-only layout used tag 0x5e with bits 7..6 reserved and screen IDs
/// up to 13. Keep reading those records, but do not reinterpret another
/// experimental layout's evidence or screen ID as an SCP result.
const LEGACY_RECORD_TAG: u32 = 0x5e;
const LEGACY_SCREEN_MAX: u32 = 13;

impl Settings {
    /// Restart into `boot`, opening on `resume`.
    #[inline(never)]
    pub fn set_next_boot(&mut self, boot: NextBoot, resume: Option<Screen>) {
        self.next_boot = boot;
        self.scan_checkpoint = None;
        self.resume = resume;
        self.silent_starts = 0;
    }

    /// Standalone and local results belong to this attachment's UI. Only
    /// scan continuations consume findings after power loss.
    pub fn persistent(mut self) -> Self {
        if matches!(
            self.next_boot,
            NextBoot::Normal | NextBoot::QuickCharge | NextBoot::LocalProbe
        ) {
            self.clear_findings();
        }
        self
    }

    #[inline(never)]
    pub fn clear_findings(&mut self) {
        self.qc_findings = None;
        self.scp_findings = None;
        self.scp_ratings = None;
        self.fcp_findings = None;
        self.afc_findings = None;
    }

    /// Consume one-boot requests and clear the resume screen unless the mode
    /// outlasts the charger's restarts.
    pub fn finish_boot(&mut self) {
        if self.next_boot.one_boot() {
            self.next_boot = NextBoot::Normal;
            self.scan_checkpoint = None;
        }
        if self.next_boot == NextBoot::Normal {
            self.resume = None;
        }
    }

    /// One level brighter (`brighter`) or dimmer, stopping at either end.
    pub fn step_brightness(&mut self, brighter: bool) {
        let top = BRIGHTNESS_PERCENT.len() as u8 - 1;
        self.brightness = if brighter {
            (self.brightness + 1).min(top)
        } else {
            self.brightness.saturating_sub(1)
        };
    }

    /// The next (`forward`) or previous rotation choice, wrapping.
    pub fn step_rotation(&mut self, forward: bool) {
        let all = Rotation::ALL;
        let index = all.iter().position(|r| *r == self.rotation).unwrap_or(0);
        let next = if forward {
            index + 1
        } else {
            index + all.len() - 1
        };
        self.rotation = all[next % all.len()];
    }

    pub fn step_energy_memory(&mut self, forward: bool) {
        let all = EnergyMemory::ALL;
        let index = all
            .iter()
            .position(|value| *value == self.energy_memory)
            .unwrap_or(0);
        let next = if forward {
            index + 1
        } else {
            index + all.len() - 1
        };
        self.energy_memory = all[next % all.len()];
    }

    /// The other timer mode.
    pub fn toggle_timer_mode(&mut self) {
        self.timer_mode = match self.timer_mode {
            TimerMode::Elapsed => TimerMode::Active,
            TimerMode::Active => TimerMode::Elapsed,
        };
    }

    pub fn brightness_percent(&self) -> u8 {
        BRIGHTNESS_PERCENT[usize::from(self.brightness) % BRIGHTNESS_PERCENT.len()]
    }

    /// Pack into one word: tag in bits 31..24, Quick Charge findings in
    /// 23..19, the next boot in 18..16, the resume screen in 15..10, rotation
    /// in 9..8, SCP findings in 7..6, energy memory in 5..3, brightness in 2..0.
    /// For a local Charger marker the findings fields instead hold a
    /// checkpoint; neither is a result on the next boot.
    /// Earlier records kept the cable test in bit 16 and Quick Charge mode in
    /// 17, which read as the same next boot here.
    pub fn encode(&self) -> u32 {
        let rotation = Rotation::ALL
            .iter()
            .position(|r| *r == self.rotation)
            .unwrap_or(0) as u32;
        let next_boot = NextBoot::ALL
            .iter()
            .position(|boot| *boot == self.next_boot)
            .unwrap_or(0) as u32;
        let tag = RECORD_TAG;
        let tag = if self.log_enabled {
            LOG_ENABLED_TAG
        } else {
            tag
        };
        let (findings, scp) =
            if self.next_boot == NextBoot::LocalProbe && self.resume == Some(Screen::Charger) {
                self.scan_checkpoint.map_or((0, 0), ScanCheckpoint::encode)
            } else {
                let findings = match (self.qc_findings, self.silent_starts) {
                    (None, starts @ 1..) => FINDINGS_STARTS | u32::from(starts),
                    (findings, _) => QcFindings::encode(findings),
                };
                (findings, ScpFindings::encode(self.scp_findings))
            };
        tag << 24
            | findings << FINDINGS_SHIFT
            | next_boot << NEXT_BOOT_SHIFT
            | Screen::encode(self.resume) << RESUME_SHIFT
            | rotation << ROTATION_SHIFT
            | scp << SCP_SHIFT
            | (self.energy_memory as u32) << ENERGY_MEMORY_SHIFT
            | u32::from(self.brightness)
    }

    /// Unpack a word from [`Self::encode`], with the default calibration;
    /// anything else is `None`.
    #[inline(never)]
    pub fn decode(word: u32) -> Option<Self> {
        match word >> 24 {
            RECORD_TAG | LOG_ENABLED_TAG => {}
            LEGACY_RECORD_TAG
                if word >> SCP_SHIFT & SCP_MASK == 0
                    && word >> RESUME_SHIFT & RESUME_MASK <= LEGACY_SCREEN_MAX => {}
            _ => return None,
        }
        let brightness = (word & BRIGHTNESS_MASK) as u8;
        let energy_memory =
            *EnergyMemory::ALL.get((word >> ENERGY_MEMORY_SHIFT & ENERGY_MEMORY_MASK) as usize)?;
        let rotation = *Rotation::ALL.get((word >> ROTATION_SHIFT & ROTATION_MASK) as usize)?;
        let next_boot = *NextBoot::ALL.get((word >> NEXT_BOOT_SHIFT & NEXT_BOOT_MASK) as usize)?;
        let findings = word >> FINDINGS_SHIFT & FINDINGS_MASK;
        let resume = Screen::decode(word >> RESUME_SHIFT & RESUME_MASK)?;
        let scp = word >> SCP_SHIFT & SCP_MASK;
        let (scan_checkpoint, qc_findings, silent_starts, scp_findings) =
            if next_boot == NextBoot::LocalProbe && resume == Some(Screen::Charger) {
                (ScanCheckpoint::decode(findings, scp), None, 0, None)
            } else {
                let (qc, starts) = match findings ^ FINDINGS_STARTS {
                    starts @ 1..FINDINGS_STARTS => (None, starts as u8),
                    _ => (QcFindings::decode(findings)?, 0),
                };
                (None, qc, starts, ScpFindings::decode(scp)?)
            };
        (usize::from(brightness) < BRIGHTNESS_PERCENT.len()).then_some(Self {
            brightness,
            rotation,
            energy_memory,
            timer_mode: TimerMode::default(),
            screen_timeout: ScreenTimeout::default(),
            next_boot,
            scan_checkpoint,
            qc_findings,
            silent_starts,
            scp_findings,
            scp_ratings: None,
            fcp_findings: None,
            afc_findings: None,
            resume,
            log_enabled: word >> 24 == LOG_ENABLED_TAG,
            calibration: Calibration::default(),
        })
    }
}

/// Settings page rows, in cursor order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Item {
    #[default]
    Brightness,
    ScreenTimeout,
    Rotation,
    EnergyMemory,
    TimerMode,
    Calibration,
    ChargingLogs,
}

impl Item {
    pub const ALL: [Self; 7] = [
        Self::Brightness,
        Self::ScreenTimeout,
        Self::Rotation,
        Self::EnergyMemory,
        Self::TimerMode,
        Self::Calibration,
        Self::ChargingLogs,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_memory_preserves_legacy_records_and_other_fields() {
        assert_eq!(Settings::decode(0x5e00_0002), Some(Settings::default()));
        for memory in EnergyMemory::ALL {
            for brightness in 0..BRIGHTNESS_PERCENT.len() as u8 {
                let settings = Settings {
                    brightness,
                    rotation: Rotation::Flipped,
                    energy_memory: memory,
                    timer_mode: TimerMode::Elapsed,
                    next_boot: NextBoot::ScanQuickCharge {
                        then_cable_test: true,
                    },
                    resume: Some(Screen::Energy),
                    qc_findings: Some(QcFindings::Failed(Failure::NoEntry)),
                    scp_findings: None,
                    scp_ratings: None,
                    fcp_findings: None,
                    afc_findings: None,
                    ..Settings::default()
                };
                assert_eq!(Settings::decode(settings.encode()), Some(settings));
            }
        }
        assert!(Settings::decode(0x5e00_003a).is_none());
        assert!(Settings::decode(0x5e00_0042).is_none());
        assert!(Settings::decode(0x5e00_00c2).is_none());
        assert_eq!(
            Settings::decode(0x5f00_0042).map(|s| s.scp_findings),
            Some(Some(ScpFindings::Unverified))
        );
    }

    // The record shares the flash area with the settings word and the
    // calibration: it must read back exactly, and no other word as it.
    #[test]
    fn fcp_findings_record_round_trips_and_rejects_other_words() {
        for findings in [
            None,
            Some(FcpFindings::Unverified),
            Some(FcpFindings::Failed(WireFailure::NoShort)),
            Some(FcpFindings::Absent),
            Some(FcpFindings::Detected {
                max_mv: 12_000,
                max_power_mw: Some(22_500),
            }),
            Some(FcpFindings::Detected {
                max_mv: 9_000,
                max_power_mw: None,
            }),
        ] {
            assert_eq!(
                FcpFindings::read(FcpFindings::record(findings)),
                Some(findings)
            );
        }
        let settings = Settings::default().encode();
        for word in [settings, 0, u32::MAX, 0xca00_0000, 0xfc04_0000] {
            assert_eq!(FcpFindings::read(word), None);
        }
        assert_eq!(Settings::decode(FcpFindings::record(None)), None);
    }

    // As for FCP: AFC's record must read back exactly and be told apart
    // from every other record sharing the flash area.
    #[test]
    fn afc_findings_record_round_trips_and_rejects_other_words() {
        for findings in [
            None,
            Some(AfcFindings::Unverified),
            Some(AfcFindings::Absent),
            Some(AfcFindings::Detected),
            Some(AfcFindings::Scanned(ScanReport {
                v9: VoltageCheck::NotVerified,
                v12: VoltageCheck::Verified,
                restore_failed: false,
            })),
            Some(AfcFindings::Scanned(ScanReport {
                v9: VoltageCheck::Verified,
                v12: VoltageCheck::NotTested,
                restore_failed: true,
            })),
        ] {
            assert_eq!(
                AfcFindings::read(AfcFindings::record(findings)),
                Some(findings)
            );
            assert_eq!(FcpFindings::read(AfcFindings::record(findings)), None);
            assert_eq!(Settings::decode(AfcFindings::record(findings)), None);
        }
        // Legacy reply bytes must not be interpreted as voltage capabilities.
        assert_eq!(
            AfcFindings::read(0xaf03_0046),
            Some(Some(AfcFindings::Detected))
        );
        let fcp = FcpFindings::record(Some(FcpFindings::Absent));
        for word in [
            Settings::default().encode(),
            fcp,
            0,
            u32::MAX,
            0xaf04_0000,
            0xaf03_0300,
        ] {
            assert_eq!(AfcFindings::read(word), None);
        }
    }

    // The timer mode has no bit in the settings word: its own record must
    // read back exactly, and records without one keep the default.
    #[test]
    fn timer_mode_record_round_trips_and_legacy_records_keep_elapsed() {
        for mode in TimerMode::ALL {
            assert_eq!(TimerMode::read(TimerMode::record(mode)), Some(mode));
            assert_eq!(Settings::decode(TimerMode::record(mode)), None);
        }
        assert_eq!(TimerMode::read(Settings::default().encode()), None);
        assert_eq!(TimerMode::read(0x7402_0000), None);
        assert_eq!(TimerMode::read(0xfc00_0000), None);
        assert_eq!(
            Settings::decode(0x5e00_0002).map(|settings| settings.timer_mode),
            Some(TimerMode::Elapsed)
        );
        let mut settings = Settings::default();
        settings.toggle_timer_mode();
        assert_eq!(settings.timer_mode, TimerMode::Active);
        settings.toggle_timer_mode();
        assert_eq!(settings.timer_mode, TimerMode::Elapsed);
    }

    #[test]
    fn interval_choices_cycle_in_both_directions() {
        let mut settings = Settings::default();
        for seconds in [Some(5), Some(10), Some(30), Some(60), None] {
            settings.step_energy_memory(true);
            assert_eq!(settings.energy_memory.seconds(), seconds);
        }
        for seconds in [Some(60), Some(30), Some(10), Some(5), None] {
            settings.step_energy_memory(false);
            assert_eq!(settings.energy_memory.seconds(), seconds);
        }
    }
}
