//! What the charger offers, what the user selects from it, and what this meter asks
//! the charger and the cable. [`Selection`] is the policy of the `pd-sink` engine.
use core::cell::Cell;

use embassy_time::{Duration, Instant, with_deadline};
use fusb302_pd::{
    observation::{Observation, SprObservation},
    port::Shared,
};
use pd_inspect::{
    pd_cable_modes::{self, Modes},
    pd_partner::{self, Answer, PartnerInfo, PartnerQuery, PortInfo},
};
use pd_message::{
    SpecRevision,
    epr_mode::EnterFailure,
    pdo::{EprAvs, Pps, SinkFixed, SinkPdo, SourceFixed, SourcePdo},
    rdo::ObjectPosition,
    status::{Alert, BatteryRef, ExtendedAlert, SinkCapsExtended, Status, sink_modes},
    units::{Milliamps, Millivolts, Milliwatts},
};
use pd_sink::{Capabilities, Command, Config, Demand, Event, Mode, Request};

use crate::buttons::PdCommand;

pub use pd_inspect::pd_contract::{
    EPR_OBJECTS, EprOffer, EprState, PPS_MIN_MA, SPR_OBJECTS, Supply, Target,
};

// The board's scheduling: these delays are policy, not wire timers.
const PPS_STATUS_SETTLE: Duration = Duration::from_millis(300);
const QUERY_SETTLE: Duration = Duration::from_millis(500);
const STATUS_MIN_INTERVAL: Duration = Duration::from_millis(200);
const RETRY_DELAY: Duration = Duration::from_millis(100);
/// How often to try a question that the charger does not let through.
const MAX_ATTEMPTS: u8 = 3;

/// Maximum requested voltage in mV, from the rated input range.
pub const MAX_REQUEST_MV: u32 = 30_000;
/// Highest current through a cable, in mA (USB PD section 3.2.5). The board itself
/// is marked "4-30V 0-12A".
pub const MAX_MA: u32 = 5_000;
/// Maximum EPR power in W: requested voltage ceiling times the PD 5 A cable ceiling.
pub const MAX_EPR_PDP_W: u16 = (MAX_REQUEST_MV / 1_000 * MAX_MA / 1_000) as u16;
/// Maximum SPR power in W (USB PD Table 6.70).
const MAX_SPR_PDP_W: u8 = 100;
/// Fixed voltages to select from, in mV. Other ones are not standard.
const FIXED_MV: [u16; 6] = [5_000, 9_000, 12_000, 15_000, 20_000, 28_000];
/// The least current worth a profile, and what the meter itself needs, in mA.
const REQUEST_MA: u16 = 100;
/// SPR PPS voltages in mV. Older chargers start at 3.3 V (USB PD Table 6.13).
pub const PPS_MV: core::ops::RangeInclusive<u16> = 3_300..=21_000;
/// iPpsCLLoadStep (USB PD Table 4.8): the most by which one Request may change the
/// current of a PPS contract, in mA.
const PPS_STEP_MA: u16 = 500;
/// Highest SPR fixed voltage in mV (USB PD Table 3.1); above it a fixed
/// profile needs EPR Mode.
const SPR_FIXED_MAX_MV: u16 = 20_000;
/// The only contract a cable query or port scan starts from: fixed 5 V.
const QUERY_MV: u16 = 5_000;
const FIVE_VOLTS: Target = fixed(QUERY_MV);
/// Wait after the 5 V contract a query requested before asking.
/// Both queries first check VBUS is within 4.75..=5.5 V, from the
/// meter's sensor, which averages 64 pairs of 1.1 ms bus and shunt
/// conversions (about 141 ms, `ina226::INIT`). Two such periods (282 ms)
/// leave only readings taken after PS_RDY; a stale higher one defers the
/// cable query. Rounded up.
const FIVE_VOLT_SETTLE: Duration = Duration::from_millis(300);
/// Current unit of a PPS or AVS Request, in mA (USB PD Tables 6.21 and 6.22).
const CURRENT_UNIT_MA: u32 = 50;
/// AVS voltage step in mV (USB PD Table 6.22), and the start of the SPR and the EPR
/// range (Tables 6.15 and 6.16).
const AVS_STEP_MV: u16 = 100;
const AVS_MIN_MV: u16 = 9_000;
const EPR_AVS_MIN_MV: u16 = 15_000;
/// SPR AVS ranges (USB PD Table 6.15).
const AVS_15V_RANGE_MV: u16 = 15_000;
const AVS_20V_RANGE_MV: u16 = 20_000;
/// Maximum voltages of an EPR AVS supply, in mV (USB PD Table 6.16).
const EPR_AVS_MAX_MV: [u32; 3] = [28_000, 36_000, 48_000];
/// Discover Modes replies kept per cable; cables seen so far report at most
/// a few SVIDs (Thunderbolt, DisplayPort, vendor), so four avoids rereads.
const CACHED_MODES: usize = 4;

const fn sink_fixed(mv: u32) -> SinkFixed {
    SinkFixed::new(Millivolts(mv), Milliamps(MAX_MA))
}

/// Sink_Capabilities: everything that can be selected, at the full cable current.
/// PPS starts at 5 V (USB PD Table 6.14) and stays within 100 W.
const SPR_SINK: [SinkPdo; 6] = [
    // Trigger mode needs 9-20 V for full function (Table 6.9). The charger-facing
    // port has no USB data path to the charger.
    SinkPdo::Fixed(sink_fixed(5_000).with_higher_capability(true)),
    SinkPdo::Fixed(sink_fixed(9_000)),
    SinkPdo::Fixed(sink_fixed(12_000)),
    SinkPdo::Fixed(sink_fixed(15_000)),
    SinkPdo::Fixed(sink_fixed(20_000)),
    SinkPdo::Pps(Pps::new(
        Millivolts(5_000),
        Millivolts(21_000),
        Milliamps(4_750),
    )),
];
/// Minimum, operational and maximum power in W (USB PD Table 6.70): the meter runs
/// from 100 mA, and PPS allows no less than 1 A.
const SPR_PDP_W: [u8; 3] = [1, 21, MAX_SPR_PDP_W];
const EPR_PDP_W: [u8; 3] = [1, 3, MAX_EPR_PDP_W as u8];
const EPR_SINK: [SinkPdo; 2] = [
    SinkPdo::Fixed(sink_fixed(28_000)),
    // The power is what full function needs, not a limit (USB PD Table 6.17).
    SinkPdo::EprAvs(EprAvs::new(
        Millivolts(EPR_AVS_MIN_MV as u32),
        Millivolts(MAX_REQUEST_MV),
        Milliwatts(EPR_PDP_W[1] as u32 * 1_000),
    )),
];
/// USB PD Table 6.60: DC input (VBUS), no battery, no temperature and no power
/// state reporting, no events.
const STATUS: Status = Status::new([0, 2, 0, 0, 0, 0, 0]);

/// How this meter describes itself to the charger. It has no vendor ID.
pub fn config() -> Config<'static> {
    Config {
        spr: &SPR_SINK,
        epr: &EPR_SINK,
        extended: SinkCapsExtended {
            sink_modes: sink_modes::VBUS_POWERED,
            spr_pdp_w: SPR_PDP_W,
            epr_pdp_w: EPR_PDP_W,
            ..SinkCapsExtended::default()
        },
        no_usb_suspend: true,
    }
}

/// What one advertised power data object offers, for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advertised {
    Fixed {
        mv: u16,
        ma: u16,
    },
    Pps {
        min_mv: u16,
        max_mv: u16,
        max_ma: u16,
    },
    /// SPR AVS: from `min_mv` to `max_mv`, `ma_15v` up to 15 V and `ma_20v` above.
    Avs {
        min_mv: u16,
        max_mv: u16,
        ma_15v: u16,
        ma_20v: u16,
    },
    EprAvs {
        min_mv: u16,
        max_mv: u16,
        pdp_w: u16,
    },
    /// Battery, variable or unknown objects.
    Other,
}

/// Decode one raw Source_Capabilities object.
pub fn advertised(raw: u32) -> Advertised {
    match SourcePdo::from_raw(raw) {
        SourcePdo::Fixed(pdo) => Advertised::Fixed {
            mv: mv(pdo.voltage()),
            ma: ma(pdo.max_current()),
        },
        SourcePdo::Pps(pdo) => Advertised::Pps {
            min_mv: mv(pdo.min_voltage()),
            max_mv: mv(pdo.max_voltage()),
            max_ma: ma(pdo.max_current()),
        },
        SourcePdo::SprAvs(pdo) => Advertised::Avs {
            min_mv: AVS_MIN_MV,
            max_mv: if pdo.max_current_20v().0 == 0 {
                AVS_15V_RANGE_MV
            } else {
                AVS_20V_RANGE_MV
            },
            ma_15v: ma(pdo.max_current_15v()),
            ma_20v: ma(pdo.max_current_20v()),
        },
        SourcePdo::EprAvs(pdo) => Advertised::EprAvs {
            min_mv: mv(pdo.source_min_voltage()),
            max_mv: mv(pdo.max_voltage()),
            pdp_w: (pdo.power().0 / 1_000) as u16,
        },
        _ => Advertised::Other,
    }
}

/// No PDO or RDO field reaches 65.5 V or 65.5 A.
fn mv(voltage: Millivolts) -> u16 {
    voltage.0 as u16
}

fn ma(current: Milliamps) -> u16 {
    current.0 as u16
}

const fn fixed(mv: u16) -> Target {
    Target {
        mv,
        ma: REQUEST_MA,
        supply: Supply::Fixed,
    }
}

/// The most that a Request for `watts` may ask for at `mv`, in its unit.
fn ceiling_ma(watts: u32, mv: u16) -> u16 {
    let ma = (watts * 1_000_000)
        .checked_div(mv.into())
        .unwrap_or(0)
        .min(MAX_MA);
    (ma / CURRENT_UNIT_MA * CURRENT_UNIT_MA) as u16
}

/// What a contract looks like to the user.
fn target_of(request: Request) -> Option<Target> {
    let object = request.rdo().position()?.get();
    let voltage = mv(request.voltage()?);
    let supply = match request.pdo() {
        SourcePdo::Fixed(_) => return Some(fixed(voltage)),
        SourcePdo::Pps(_) => Supply::Pps(object),
        SourcePdo::SprAvs(_) | SourcePdo::EprAvs(_) => Supply::Avs(object),
        _ => return None,
    };
    Some(Target {
        mv: voltage,
        ma: ma(request.current()?),
        supply,
    })
}

/// Turn a target into a Request, if this offer has it.
fn request(caps: &Capabilities, target: Target) -> Option<Request> {
    let voltage = Millivolts(target.mv.into());
    let current = Milliamps(target.ma.into());
    let at = |object: u8| ObjectPosition::from_index(usize::from(object).checked_sub(1)?);
    match target.supply {
        // Ask for everything the profile has, whatever the meter itself needs.
        Supply::Fixed => caps.offers().find_map(|(position, pdo)| match pdo {
            SourcePdo::Fixed(pdo) if pdo.voltage() == voltage => {
                caps.request_up_to(position, voltage, Milliamps(MAX_MA), false)
            }
            _ => None,
        }),
        Supply::Pps(object) => {
            caps.request(at(object)?, Demand::LegacyPps(voltage, current), false)
        }
        Supply::Avs(object) => caps.request(at(object)?, Demand::Avs(voltage, current), false),
    }
}

/// A query that is only asked from fixed 5 V.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Query {
    Cable,
    Port,
}

/// What the engine is doing for this policy right now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// Also for a Request that answers a new offer.
    Request,
    EnterEpr,
    ExitEpr,
    /// A new offer, for a new negotiation.
    Refresh,
    EprOffer,
    PpsStatus,
    Ask(PartnerQuery),
}

/// Why something did not happen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Miss {
    /// Never sent.
    Unsent,
    NotSupported,
    Busy,
    Nak,
    Timeout,
    /// A Soft Reset ended it.
    Interrupted,
}

pub struct Selection<'a> {
    port: &'a Shared,
    /// The charger's latest offer, in the mode it belongs to.
    caps: Cell<Option<Capabilities>>,
    epr_offer: Cell<EprOffer>,
    epr_state: Cell<EprState>,
    /// What to request as soon as EPR Mode is active.
    epr_target: Cell<Option<Target>>,
    /// Shown, but not requested yet.
    candidate: Cell<Target>,
    /// Confirmed. Stays until the last step towards it.
    pending: Cell<Option<Target>>,
    /// The contract, or the Request that is on its way.
    target: Cell<Target>,
    established: Cell<Option<Target>>,
    /// Current in the last Request, in mA. For a fixed profile that is all it has.
    request_ma: Cell<u16>,
    job: Cell<Option<Job>>,
    /// Failed attempts at the current question.
    attempts: Cell<u8>,
    wait_until: Cell<Option<Instant>>,
    /// The charger refused a Request; needs a new offer.
    rejected: Cell<bool>,
    refresh: Cell<bool>,
    silent: Cell<bool>,
    partner: Cell<PartnerInfo>,
    query_at: Cell<Instant>,
    pps_status_at: Cell<Option<Instant>>,
    status_requested: Cell<bool>,
    port_requested: Cell<bool>,
    /// The cable, or one mode of it, is to be read next.
    cable: Cell<Option<Option<u16>>>,
    mode_cursor: Cell<Option<u16>>,
    /// Acknowledged Discover Modes replies, so returning to an SVID needs no reread.
    modes: Cell<[Modes; CACHED_MODES]>,
    /// A query asked above 5 V: the meter requested 5 V first and asks once
    /// that contract is in place.
    after_5v: Cell<Option<Query>>,
    /// When the 5 V contract a query waits for was first seen.
    five_volts_since: Cell<Option<Instant>>,
    /// See [`Self::set_plug_in_charger`].
    plug_in_charger: Cell<bool>,
}

impl<'a> Selection<'a> {
    pub fn new(port: &'a Shared) -> Self {
        Self {
            port,
            caps: Cell::new(None),
            epr_offer: Cell::new(EprOffer::NotAsked),
            epr_state: Cell::new(EprState::Spr),
            epr_target: Cell::new(None),
            candidate: Cell::new(FIVE_VOLTS),
            pending: Cell::new(None),
            target: Cell::new(FIVE_VOLTS),
            established: Cell::new(None),
            request_ma: Cell::new(0),
            job: Cell::new(None),
            attempts: Cell::new(0),
            wait_until: Cell::new(None),
            rejected: Cell::new(false),
            refresh: Cell::new(false),
            silent: Cell::new(false),
            partner: Cell::new(PartnerInfo::PENDING),
            query_at: Cell::new(Instant::MIN),
            pps_status_at: Cell::new(None),
            status_requested: Cell::new(false),
            port_requested: Cell::new(false),
            cable: Cell::new(None),
            mode_cursor: Cell::new(None),
            modes: Cell::default(),
            after_5v: Cell::new(None),
            five_volts_since: Cell::new(None),
            plug_in_charger: Cell::new(false),
        }
    }

    // ---- What there is to show ----

    pub fn show(&self, observation: &mut Observation) {
        let spr = observation.spr.get_or_insert(SprObservation::pending());
        let candidate = self.candidate.get();
        spr.selected_mv = Some(candidate.mv);
        spr.selected_ma = Some(candidate.ma);
        spr.selected_supply = candidate.supply;
        let target = self.target.get();
        spr.target_mv = target.mv;
        spr.target_ma = target.ma;
        spr.supply = target.supply;
        spr.request_ma = self.request_ma.get();
        spr.peer_revision = self.caps.get().map(|caps| match caps.revision() {
            SpecRevision::Rev2 => 2,
            SpecRevision::Rev3 => 3,
        });
        spr.partner = self.partner.get();
        spr.epr_offer = self.epr_offer.get();
        spr.epr_state = self.epr_state.get();
        if spr.sink_tx_cause == 0 && self.port.overridden() {
            spr.sink_tx_cause = b'Q';
        }
        let cable = self.port.cable();
        spr.cable_active = cable.active;
        spr.vconn_on = cable.vconn_on;
        spr.cable_report = cable.report;
        spr.cable_modes = cable.modes;
        observation.cable_step = cable.step;
        observation.cable_queries = cable.queries;
        observation.rx_flags = self.port.flags();
    }

    pub fn epr_offer(&self) -> EprOffer {
        self.epr_offer.get()
    }

    pub fn epr_state(&self) -> EprState {
        self.epr_state.get()
    }

    /// Nothing came from the port for so long that it probably has no PD.
    pub fn is_silent(&self) -> bool {
        self.silent.get()
    }

    /// Between two exchanges, with an SPR contract: a good moment to stop.
    pub fn is_idle(&self) -> bool {
        self.established.get().is_some()
            && self.job.get().is_none()
            && !self.has_pending()
            && !self.cable_active()
            && self.in_spr()
    }

    // ---- What the user wants ----

    /// Leave EPR through an SPR 5 V contract before stopping.
    pub fn request_epr_exit(&self) {
        if self.epr_state.get() == EprState::Active
            && self.job.get().is_none()
            && !self.has_pending()
        {
            self.pending.set(Some(FIVE_VOLTS));
            self.port.wake_policy();
        }
    }

    /// Ask for the EPR offer (once more), if the charger has one.
    pub fn request_epr_offer(&self) {
        if self.epr_capable() && self.established.get().is_some() && self.in_spr() {
            self.epr_offer.set(EprOffer::Asked);
            self.port.wake_policy();
        }
    }

    pub fn has_pending(&self) -> bool {
        self.pending.get().is_some() || self.cable.get().is_some()
    }

    pub fn cable_active(&self) -> bool {
        self.port.cable().active
    }

    /// Explicit discovery, only from PD3 fixed 5V; never from PPS.
    fn request_cable(&self, mode: Option<u16>) -> bool {
        let possible = self.at_rest_on_5v()
            && self.candidate.get() == FIVE_VOLTS
            && !self.waiting()
            && !self.port_requested.get();
        if possible {
            self.cable.set(Some(mode));
            self.port.wake_policy();
        }
        possible
    }

    /// Read the modes for one SVID of the cable.
    pub fn request_cable_mode(&self, svid: u16) -> bool {
        svid != 0 && self.request_cable(Some(svid))
    }

    /// Ask the charger for its sink capabilities, if it could be a sink, and for its
    /// identity.
    fn request_port_scan(&self) -> bool {
        if self.port_requested.get() || !self.at_rest_on_5v() {
            return false;
        }
        let mut partner = self.partner.get();
        partner.port = Some(PortInfo {
            sink: if self.dual_role_power() {
                Answer::Pending
            } else {
                Answer::NotSent
            },
            identity: Answer::Pending,
        });
        self.partner.set(partner);
        self.port_requested.set(true);
        self.attempts.set(0);
        self.query_at.set(Instant::now() + QUERY_SETTLE);
        self.port.wake_policy();
        true
    }

    /// The meter's own plug sits in the charger: there is no cable, so no EPR
    /// capable one, and the charger answers EPR entry with Enter Failed (USB PD
    /// section 7.30.1.2, step 10b). EPR profiles are then never previewed.
    pub fn set_plug_in_charger(&self, plugged: bool) {
        self.plug_in_charger.set(plugged);
    }
    pub fn mode_cursor(&self) -> Option<u16> {
        self.mode_cursor.get()
    }
    /// `None` marks a new identity read, which also forgets cached modes.
    pub fn set_mode_cursor(&self, index: Option<u16>) {
        self.mode_cursor.set(index);
        if index.is_none() {
            self.modes.set(Default::default());
        }
    }
    pub fn cached_mode(&self, svid: u16) -> Option<Modes> {
        self.modes
            .get()
            .into_iter()
            .find(|mode| mode.svid == svid && svid != 0)
    }
    /// Keep an acknowledged reply, replacing the oldest when full.
    pub fn remember_mode(&self, mode: Modes) {
        if mode.status != pd_cable_modes::Status::Ack || self.cached_mode(mode.svid).is_some() {
            return;
        }
        let mut modes = self.modes.get();
        modes.rotate_right(1);
        modes[0] = mode;
        self.modes.set(modes);
    }
    /// Apply one request from the input task. Previews go through the shared
    /// selection's own checks; only `Confirm` schedules a Request.
    pub fn apply(&self, command: PdCommand) {
        // Any other request replaces a query still waiting for 5 V.
        self.after_5v.set(None);
        self.five_volts_since.set(None);
        match command {
            PdCommand::StepFixed(step) => self.step_fixed(step),
            PdCommand::PpsVoltage(delta) => self.adjust_pps(delta, 0),
            PdCommand::PpsCurrent(delta) => self.adjust_pps(0, delta),
            PdCommand::AvsVoltage(delta) => self.adjust_avs(delta),
            PdCommand::Confirm => {
                self.confirm();
            }
            PdCommand::QueryCable => self.query_at_5v(Query::Cable),
            PdCommand::QueryPort => self.query_at_5v(Query::Port),
            PdCommand::QueryEpr => self.request_epr_offer(),
            // The board's PD task restarts the meter; nothing to request.
            PdCommand::Restart => {}
        }
    }

    /// Ask the cable or the partner, first requesting fixed 5 V when another
    /// contract is held: both are only asked from 5 V.
    fn query_at_5v(&self, query: Query) {
        if self.request(query) {
            return;
        }
        if self.target.get() != FIVE_VOLTS {
            let requested = self.preview(FIVE_VOLTS) && self.confirm();
            self.after_5v.set(requested.then_some(query));
        }
    }

    fn request(&self, query: Query) -> bool {
        match query {
            Query::Cable => self.request_cable(None),
            Query::Port => self.request_port_scan(),
        }
    }

    /// Ask once the 5 V contract a query requested has held for
    /// [`FIVE_VOLT_SETTLE`]; called on each pass of the session's control.
    pub fn resume_5v_query(&self) {
        let Some(query) = self.after_5v.get() else {
            return;
        };
        if !self.at_rest_on_5v() {
            self.five_volts_since.set(None);
            return;
        }
        let since = self.five_volts_since.get().unwrap_or_else(Instant::now);
        self.five_volts_since.set(Some(since));
        if since.elapsed() >= FIVE_VOLT_SETTLE && self.request(query) {
            self.after_5v.set(None);
            self.five_volts_since.set(None);
        }
    }

    /// Preview the fixed profile `step` places from the previewed one (the
    /// first one when a PPS or AVS range is previewed).
    fn step_fixed(&self, step: i8) {
        let mut fixed = [None; 7];
        let mut count = 0;
        for (slot, option) in fixed.iter_mut().zip(
            self.options()
                .filter(|option| option.supply == Supply::Fixed),
        ) {
            *slot = Some(option);
            count += 1;
        }
        if count == 0 {
            return;
        }
        let current = fixed[..count]
            .iter()
            .position(|option| option == &Some(self.candidate.get()));
        let index = current.map_or(0, |index| {
            (index as isize + isize::from(step)).rem_euclid(count as isize) as usize
        });
        if let Some(option) = fixed[index] {
            self.preview(option);
        }
    }

    /// Preview a PPS voltage/current change, in any advertised range that
    /// accepts it. A voltage rise lowers the current when the new voltage
    /// allows less; a change no range accepts leaves the preview unchanged.
    fn adjust_pps(&self, delta_mv: i16, delta_ma: i16) {
        if !matches!(self.candidate.get().supply, Supply::Pps(_)) {
            if let Some(first) = self
                .options()
                .find(|option| matches!(option.supply, Supply::Pps(_)))
            {
                self.preview(first);
            }
            return;
        }
        let mv = (i32::from(self.candidate.get().mv) + i32::from(delta_mv)).clamp(0, 0xffff) as u16;
        let mut ma = (i32::from(self.candidate.get().ma) + i32::from(delta_ma))
            .clamp(i32::from(PPS_MIN_MA), 0xffff) as u16;
        loop {
            for option in self
                .options()
                .filter(|option| matches!(option.supply, Supply::Pps(_)))
            {
                let target = Target {
                    mv,
                    ma,
                    supply: option.supply,
                };
                if self.preview(target) {
                    return;
                }
            }
            if delta_ma != 0 || ma <= PPS_MIN_MA {
                return;
            }
            ma = ma.saturating_sub(CURRENT_UNIT_MA as u16).max(PPS_MIN_MA);
        }
    }

    /// Preview an SPR or EPR AVS voltage change, in any advertised range that
    /// accepts it, at the current that voltage allows; a change no range
    /// accepts leaves the preview unchanged.
    fn adjust_avs(&self, delta_mv: i16) {
        let avs = |option: &Target| match option.supply {
            Supply::Avs(object) => Some(object),
            Supply::Fixed | Supply::Pps(_) => None,
        };
        if !matches!(self.candidate.get().supply, Supply::Avs(_)) {
            if let Some(first) = self.options().find(|option| avs(option).is_some()) {
                self.preview(first);
            }
            return;
        }
        let mv = (i32::from(self.candidate.get().mv) + i32::from(delta_mv)).clamp(0, 0xffff) as u16;
        for object in self.options().filter_map(|option| avs(&option)) {
            if self
                .avs_target(object, mv)
                .is_some_and(|target| self.preview(target))
            {
                return;
            }
        }
    }

    // ---- The offer ----

    /// The objects of the current offer, and those that EPR Mode would add.
    fn objects(&self) -> [u32; EPR_OBJECTS] {
        let mut objects = match self.epr_offer.get() {
            EprOffer::Received(objects) => objects,
            _ => [0; EPR_OBJECTS],
        };
        if let Some(caps) = self.caps.get() {
            objects[..SPR_OBJECTS].fill(0);
            for (position, pdo) in caps.offers() {
                objects[position.index()] = pdo.raw();
            }
        }
        objects
    }

    /// The charger could also be a sink (USB PD Table 6.8).
    fn dual_role_power(&self) -> bool {
        SourceFixed(self.objects()[0]).dual_role_power()
    }

    /// The charger advertised EPR Mode Capable in its first PDO.
    pub fn epr_capable(&self) -> bool {
        self.caps.get().is_some_and(|caps| caps.epr_capable())
    }

    /// Where each profile starts: a fixed voltage, or the bottom of a range.
    fn options(&self) -> impl Iterator<Item = Target> + '_ {
        let objects = self.objects();
        (0..EPR_OBJECTS).filter_map(move |index| {
            let object = index as u8 + 1;
            let option = match SourcePdo::from_raw(objects[index]) {
                SourcePdo::Fixed(pdo) => {
                    let same = |&raw: &u32| {
                        matches!(SourcePdo::from_raw(raw), SourcePdo::Fixed(other)
                            if other.voltage() == pdo.voltage())
                    };
                    let option = fixed(mv(pdo.voltage()));
                    (FIXED_MV.contains(&option.mv)
                        && pdo.max_current().0 >= REQUEST_MA.into()
                        && !objects[..index].iter().any(same))
                    .then_some(option)?
                }
                SourcePdo::Pps(pdo) => {
                    let mv = mv(pdo.min_voltage()).max(*PPS_MV.start());
                    let option = Target {
                        mv,
                        ma: ma(pdo.max_current()).min(ceiling_ma(MAX_SPR_PDP_W.into(), mv)),
                        supply: Supply::Pps(object),
                    };
                    self.pps_offered(option).then_some(option)?
                }
                SourcePdo::SprAvs(_) => self.avs_target(object, AVS_MIN_MV)?,
                SourcePdo::EprAvs(_) => self.avs_target(object, EPR_AVS_MIN_MV)?,
                _ => return None,
            };
            (!(self.plug_in_charger.get() && needs_epr(option))).then_some(option)
        })
    }

    fn pps_offered(&self, target: Target) -> bool {
        PPS_MV.contains(&target.mv)
            && target.ma <= ceiling_ma(MAX_SPR_PDP_W.into(), target.mv)
            && self
                .caps
                .get()
                .is_some_and(|caps| request(&caps, target).is_some())
    }

    /// The AVS target at `mv` in the range of `object`, with the current that this
    /// voltage allows. `None` outside of the range.
    fn avs_target(&self, object: u8, mv: u16) -> Option<Target> {
        let index = usize::from(object).checked_sub(1)?;
        let raw = *self.objects().get(index)?;
        let voltage = Millivolts(mv.into());
        if !mv.is_multiple_of(AVS_STEP_MV) {
            return None;
        }
        let ma = match SourcePdo::from_raw(raw) {
            SourcePdo::SprAvs(_) => {
                let position = ObjectPosition::from_index(index)?;
                let caps = self.caps.get()?;
                let request = caps.request_up_to(position, voltage, Milliamps(MAX_MA), false)?;
                ma(request.current()?)
            }
            // Not selectable by itself before EPR Mode is active.
            SourcePdo::EprAvs(pdo)
                if index >= SPR_OBJECTS
                    && pdo.source_min_voltage().0 == EPR_AVS_MIN_MV.into()
                    && EPR_AVS_MAX_MV.contains(&pdo.max_voltage().0)
                    && voltage >= pdo.source_min_voltage()
                    && voltage <= pdo.max_voltage().min(Millivolts(MAX_REQUEST_MV)) =>
            {
                let watts = pdo.power().0 / 1_000;
                ceiling_ma(watts.min(MAX_EPR_PDP_W.into()), mv)
            }
            _ => return None,
        };
        (ma >= REQUEST_MA).then_some(Target {
            mv,
            ma,
            supply: Supply::Avs(object),
        })
    }

    fn offered(&self, target: Target) -> bool {
        match target.supply {
            Supply::Fixed => self.options().any(|option| option == target),
            Supply::Pps(_) => self.pps_offered(target),
            Supply::Avs(object) => self.avs_target(object, target.mv) == Some(target),
        }
    }

    // ---- When to do what ----

    /// Nothing is under way that a new wish would have to wait for.
    fn free(&self) -> bool {
        !matches!(self.epr_state.get(), EprState::Entering | EprState::Exiting)
            && self.job.get() != Some(Job::Request)
            && !self.has_pending()
            && !self.cable_active()
    }

    /// Show a target without requesting it.
    fn preview(&self, target: Target) -> bool {
        let valid = self.free() && self.offered(target);
        if valid {
            self.candidate.set(target);
        }
        valid
    }

    /// Request what is shown.
    fn confirm(&self) -> bool {
        let possible = self.free()
            && !self.rejected.get()
            && !self.waiting()
            && !self.port_requested.get()
            && self.candidate.get() != self.target.get();
        if possible {
            self.pending.set(Some(self.candidate.get()));
            self.port.wake_policy();
        }
        possible
    }

    /// Entry failures leave the existing SPR contract in force.
    fn in_spr(&self) -> bool {
        !matches!(
            self.epr_state.get(),
            EprState::Active | EprState::Entering | EprState::Exiting
        )
    }

    fn is_pd3(&self) -> bool {
        self.caps
            .get()
            .is_some_and(|caps| caps.revision() == SpecRevision::Rev3)
    }

    fn at_rest_on_5v(&self) -> bool {
        self.is_pd3() && self.in_spr() && self.free() && self.established.get() == Some(FIVE_VOLTS)
    }

    fn waiting(&self) -> bool {
        self.wait_until
            .get()
            .is_some_and(|until| Instant::now() < until)
    }

    fn cool_down(&self) {
        self.wait_until.set(Some(Instant::now() + RETRY_DELAY));
    }

    /// Another try after the cool-down?
    fn retry(&self) -> bool {
        let attempts = self.attempts.get() + 1;
        let again = attempts < MAX_ATTEMPTS;
        self.attempts.set(if again { attempts } else { 0 });
        if again {
            self.cool_down();
        }
        again
    }

    /// The next Request on the way to `goal`: a PPS contract changes its current in
    /// steps, so more than one can be needed.
    fn step(&self, goal: Target) -> Target {
        let (Supply::Pps(_), Some(now)) = (goal.supply, self.established.get()) else {
            return goal;
        };
        if !matches!(now.supply, Supply::Pps(_)) {
            return goal;
        }
        let ma = goal.ma.clamp(
            now.ma.saturating_sub(PPS_STEP_MA),
            now.ma.saturating_add(PPS_STEP_MA),
        );
        let step = Target { ma, ..goal };
        if self.offered(step) {
            step
        } else {
            // The new voltage does not allow the old current yet.
            Target { ma, ..now }
        }
    }

    /// Everything that a Request for `target` changes here.
    fn begin(&self, target: Target, request: Request) {
        self.target.set(target);
        self.request_ma.set(request.current().map_or(0, ma));
        self.job.set(Some(Job::Request));
    }

    /// The change was not sent, or refused: back to the contract in force.
    fn give_up_request(&self) {
        self.pending.set(None);
        if let Some(established) = self.established.get() {
            self.target.set(established);
        }
        self.cool_down();
    }

    /// Only time gates can open without a control request or a new engine event.
    fn deadline(&self, now: Instant) -> Option<Instant> {
        if self.established.get().is_none() || self.job.get().is_some() || self.cable_active() {
            return None;
        }
        if let Some(until) = self.wait_until.get().filter(|&at| at > now) {
            return Some(until);
        }
        if !self.is_pd3() {
            return None;
        }
        self.pps_status_at
            .get()
            .into_iter()
            .chain([self.query_at.get()])
            .filter(|&at| at > now)
            .min()
    }

    /// What to do next, if nothing is going on.
    fn next(&self) -> Option<Command> {
        let established = self.established.get()?;
        if self.job.get().is_some() || self.cable_active() || self.waiting() {
            return None;
        }
        if let Some(mode) = self.cable.take() {
            if mode.is_none() {
                self.set_mode_cursor(None);
            }
            self.port.inspect(mode);
            return None;
        }
        let (job, command) = self
            .next_request(established)
            .or_else(|| self.is_pd3().then(|| self.next_question())?)?;
        self.job.set(Some(job));
        Some(command)
    }

    fn next_request(&self, established: Target) -> Option<(Job, Command)> {
        let active = self.epr_state.get() == EprState::Active;
        let Some(goal) = self.pending.get() else {
            // An SPR contract in EPR Mode is only the way out.
            return (active && !needs_epr(established)).then(|| {
                self.epr_state.set(EprState::Exiting);
                (Job::ExitEpr, Command::ExitEpr)
            });
        };
        if needs_epr(goal) && !active {
            self.pending.set(None);
            self.epr_target.set(Some(goal));
            self.epr_state.set(EprState::Entering);
            return Some((Job::EnterEpr, Command::EnterEpr));
        }
        let step = self.step(goal);
        if step == goal {
            self.pending.set(None);
        }
        let Some(request) = self.caps.get().and_then(|caps| request(&caps, step)) else {
            self.give_up_request();
            return None;
        };
        self.begin(step, request);
        Some((Job::Request, Command::Request(request)))
    }

    fn next_question(&self) -> Option<(Job, Command)> {
        let now = Instant::now();
        if self.pps_status_at.get().is_some_and(|at| now >= at) {
            return Some((Job::PpsStatus, Command::GetPpsStatus));
        }
        if self.refresh.get() {
            return Some((Job::Refresh, Command::GetSourceCapabilities));
        }
        if self.epr_offer.get() == EprOffer::Asked && self.in_spr() {
            return Some((Job::EprOffer, Command::GetEprOffer));
        }
        if now < self.query_at.get() {
            return None;
        }
        let query = self
            .port_query()
            .or_else(|| self.listed_query())
            .or_else(|| {
                // Alerts from now on ask again, but not without end.
                self.status_requested.take().then(|| {
                    self.query_at.set(now + STATUS_MIN_INTERVAL);
                    PartnerQuery::Status
                })
            })?;
        let command = match query {
            PartnerQuery::SourceCapabilitiesExtended => Command::GetSourceCapabilitiesExtended,
            PartnerQuery::Revision => Command::GetRevision,
            PartnerQuery::ManufacturerInfo => Command::GetManufacturerInfo,
            PartnerQuery::SourceInfo => Command::GetSourceInfo,
            PartnerQuery::Status => Command::GetStatus,
            PartnerQuery::BatteryCapabilities(at) => {
                Command::GetBatteryCapabilities(BatteryRef::new(at)?)
            }
            PartnerQuery::BatteryStatus(at) => Command::GetBatteryStatus(BatteryRef::new(at)?),
            PartnerQuery::SinkCapabilities => Command::GetSinkCapabilities,
            PartnerQuery::DiscoverIdentity => Command::DiscoverIdentity,
        };
        Some((Job::Ask(query), command))
    }

    /// The next step of a port scan, as long as the contract permits it.
    fn port_query(&self) -> Option<PartnerQuery> {
        if !self.port_requested.get() || !self.at_rest_on_5v() {
            return None;
        }
        next_port_query(&self.partner.get().port?)
    }

    /// Initial and invalidated answers, in a fixed order.
    fn listed_query(&self) -> Option<PartnerQuery> {
        let info = self.partner.get();
        [
            info.source_extended.is_pending(),
            info.revision.is_pending(),
            info.manufacturer.is_pending(),
            info.source_info.is_pending(),
            info.status.is_pending(),
        ]
        .into_iter()
        .zip(pd_partner::QUERIES)
        .find_map(|(pending, query)| pending.then_some(query))
        .or_else(|| info.battery_query())
    }

    // ---- What has happened ----

    /// The answer is the message that the engine has just read.
    fn answered(&self) {
        let Some(Job::Ask(query)) = self.job.get() else {
            return;
        };
        self.job.set(None);
        let mut partner = self.partner.get();
        if !partner.answer(query, self.port.message().body()) {
            partner.set(query, Answer::NotSupported);
        }
        self.finish(query, partner);
    }

    fn finish(&self, query: PartnerQuery, partner: PartnerInfo) {
        self.partner.set(partner);
        self.attempts.set(0);
        if pd_partner::is_port_query(query)
            && partner
                .port
                .is_none_or(|port| next_port_query(&port).is_none())
        {
            self.port_requested.set(false);
        }
    }

    fn missed(&self, miss: Miss) {
        let Some(job) = self.job.take() else {
            return;
        };
        match job {
            Job::Request => self.give_up_request(),
            Job::EnterEpr => {
                self.epr_target.set(None);
                self.epr_state.set(match miss {
                    Miss::Unsent => EprState::Deferred,
                    Miss::NotSupported => EprState::NotSupported,
                    _ => EprState::Timeout,
                });
                self.cool_down();
            }
            // Tried again until it works: nothing else is allowed here.
            Job::ExitEpr => {
                self.epr_state.set(EprState::Active);
                self.cool_down();
            }
            Job::Refresh => self.refresh.set(miss == Miss::Unsent && self.retry()),
            Job::PpsStatus => {
                if miss != Miss::Unsent || !self.retry() {
                    self.pps_status_at.set(None);
                }
            }
            Job::EprOffer => {
                if miss != Miss::Unsent {
                    self.epr_offer.set(EprOffer::NoAnswer);
                } else if !self.retry() {
                    self.epr_offer.set(EprOffer::NotSent);
                }
            }
            Job::Ask(query) => {
                let answer = match miss {
                    Miss::Unsent if self.retry() => {
                        // The request for one more Status was taken when it began.
                        if query == PartnerQuery::Status && !self.partner.get().status.is_pending()
                        {
                            self.status_requested.set(true);
                        }
                        return;
                    }
                    Miss::Unsent => Answer::Deferred,
                    Miss::NotSupported => Answer::NotSupported,
                    Miss::Busy => Answer::Busy,
                    Miss::Nak => Answer::Nak,
                    Miss::Timeout => Answer::Timeout,
                    Miss::Interrupted => Answer::Interrupted,
                };
                let mut partner = self.partner.get();
                partner.set(query, answer);
                self.finish(query, partner);
            }
        }
    }

    fn contract(&self, request: Request) {
        let Some(target) = target_of(request) else {
            return;
        };
        if self.job.get() == Some(Job::Request) {
            self.job.set(None);
        }
        self.rejected.set(false);
        self.target.set(target);
        let previous = self.established.replace(Some(target));
        let now = Instant::now();
        if !matches!(target.supply, Supply::Pps(_)) {
            self.pps_status_at.set(None);
        } else if previous != Some(target) {
            self.pps_status_at.set(Some(now + PPS_STATUS_SETTLE));
        }
        if previous.is_none() {
            self.query_at.set(now + QUERY_SETTLE);
            if !self.is_pd3() {
                let mut partner = self.partner.get();
                for query in pd_partner::QUERIES {
                    partner.set(query, Answer::NotSent);
                }
                self.partner.set(partner);
            }
        }
    }

    /// Ask again for what has changed (USB PD Table 7.9).
    fn alert(&self, alert: Alert) {
        let mut info = self.partner.get();
        if pd_partner::alert_wants_status(alert.0) {
            self.status_requested.set(true);
        }
        let battery = match info.source_extended {
            Answer::Value(source) => source.first_battery(),
            _ => None,
        };
        if alert
            .changed_batteries()
            .any(|changed| battery == Some(changed.get()))
        {
            info.battery_status = Answer::Pending;
        }
        if alert.update_power_capabilities() {
            self.refresh.set(true);
            info.source_extended = Answer::Pending;
            info.source_info = Answer::Pending;
            // There may be another first battery now.
            info.battery_capabilities = Answer::Pending;
            info.battery_status = Answer::Pending;
            if matches!(
                self.epr_offer.get(),
                EprOffer::Received(_) | EprOffer::NoAnswer
            ) {
                self.request_epr_offer();
            }
        } else if alert.extended() == Some(ExtendedAlert::SourceReducingCapabilities) {
            info.source_info = Answer::Pending;
        }
        if alert.update_informational_capabilities() {
            info.manufacturer = Answer::Pending;
        }
        if alert.update_revision() {
            info.revision = Answer::Pending;
        }
        // Never begin a first scan, or force 5 V, because of an Alert.
        if let Some(port) = &mut info.port
            && self.at_rest_on_5v()
        {
            if alert.update_discovery() {
                port.identity = Answer::Pending;
            }
            if alert.update_power_capabilities() && self.dual_role_power() {
                port.sink = Answer::Pending;
            }
            if next_port_query(port).is_some() {
                self.port_requested.set(true);
            }
        }
        self.partner.set(info);
    }

    /// USB Type-C current only, and nothing asked.
    fn hard_reset(&self) {
        self.established.set(None);
        self.target.set(FIVE_VOLTS);
        self.pending.set(None);
        self.job.set(None);
        self.epr_state.set(EprState::Spr);
        self.epr_target.set(None);
        self.pps_status_at.set(None);
    }
}

fn next_port_query(port: &PortInfo) -> Option<PartnerQuery> {
    if port.sink.is_pending() {
        Some(PartnerQuery::SinkCapabilities)
    } else {
        port.identity
            .is_pending()
            .then_some(PartnerQuery::DiscoverIdentity)
    }
}

/// A fixed profile above SPR or an AVS range at an EPR object position.
fn needs_epr(target: Target) -> bool {
    match target.supply {
        Supply::Fixed => target.mv > SPR_FIXED_MAX_MV,
        Supply::Avs(object) => usize::from(object) > SPR_OBJECTS,
        Supply::Pps(_) => false,
    }
}

impl pd_sink::Policy for &Selection<'_> {
    /// Keep what is selected, as long as the charger still offers it.
    fn select(&mut self, caps: &Capabilities) -> Option<Request> {
        self.caps.set(Some(*caps));
        self.rejected.set(false);
        self.refresh.set(false);
        if caps.mode() == Mode::Epr {
            // Without what an earlier offer had.
            self.epr_offer.set(EprOffer::NotAsked);
            self.epr_offer.set(EprOffer::Received(self.objects()));
        } else if !caps.epr_capable() {
            self.epr_offer.set(EprOffer::NotAsked);
        }
        if !self.offered(self.candidate.get()) {
            self.candidate
                .set(self.options().next().unwrap_or(FIVE_VOLTS));
        }
        let wanted = self.epr_target.take().unwrap_or(self.target.get());
        let choice = [wanted, FIVE_VOLTS]
            .into_iter()
            .find_map(|target| Some((target, request(caps, target)?)));
        if let Some((target, request)) = choice {
            self.begin(target, request);
        }
        choice.map(|(_, request)| request)
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Contract(request) => self.contract(request),
            Event::Wait => self.missed(Miss::Busy),
            Event::Rejected => {
                if self.job.get() == Some(Job::Request) && self.is_pd3() {
                    self.rejected.set(true);
                    self.refresh.set(true);
                }
                self.missed(Miss::NotSupported);
            }
            Event::NotSupported => self.missed(Miss::NotSupported),
            Event::InvalidCommand | Event::Deferred(_) | Event::Interrupted => {
                self.missed(Miss::Unsent);
            }
            Event::QueryTimeout => self.missed(Miss::Timeout),
            Event::IdentityNak => self.missed(Miss::Nak),
            Event::IdentityBusy => self.missed(Miss::Busy),
            // A new offer follows here, too.
            Event::SoftReset => {
                self.missed(Miss::Interrupted);
                self.job.set(Some(Job::Request));
            }
            Event::SourceCapabilitiesExtended(_)
            | Event::Revision(_)
            | Event::ManufacturerInfo(_)
            | Event::SourceInfo(_)
            | Event::Status(_)
            | Event::BatteryCapabilities(..)
            | Event::BatteryStatus(..)
            | Event::SinkCapabilities(_)
            | Event::Identity(_) => self.answered(),
            // Nothing shows it, but the exchange is over.
            Event::PpsStatus(_) => {
                self.job.set(None);
                self.pps_status_at.set(None);
            }
            Event::EprOffer(objects) => {
                self.job.set(None);
                self.attempts.set(0);
                self.epr_offer.set(EprOffer::Received(objects));
            }
            // The offer of the new mode follows, and `select` answers it.
            Event::EnteredEpr => {
                self.job.set(Some(Job::Request));
                self.epr_state.set(EprState::Active);
            }
            Event::EnterFailed(reason) => {
                self.missed(Miss::Timeout);
                self.epr_state.set(EprState::Failed(failure_code(reason)));
            }
            Event::ExitedEpr => {
                self.job.set(Some(Job::Request));
                self.epr_state.set(EprState::Spr);
            }
            Event::Alert(alert) => self.alert(alert),
            Event::HardReset => self.hard_reset(),
            _ => {}
        }
    }

    fn status(&self) -> Option<Status> {
        Some(STATUS)
    }

    /// A Hard Reset cuts VBUS, and with it the meter's own supply. So stay with
    /// whatever a port without PD gives.
    fn reset_silent_source(&mut self) -> bool {
        self.silent.set(true);
        false
    }

    /// The user decides about another try.
    fn retry_after_wait(&mut self, _: Request) -> bool {
        false
    }

    async fn command(&mut self) -> Command {
        loop {
            // Sample before checking the gates: a deadline crossing during
            // `next` must still wake us if the gate was closed when checked.
            let now = Instant::now();
            if let Some(command) = self.next() {
                return command;
            }
            // RX or maintenance may cancel this wait. Requests stay latched
            // above and the next command future checks them before sleeping.
            let changed = self.port.policy_changed();
            match self.deadline(now) {
                Some(at) => {
                    let _ = with_deadline(at, changed).await;
                }
                None => changed.await,
            }
        }
    }
}

/// USB PD Table 6.28.
fn failure_code(reason: EnterFailure) -> u8 {
    match reason {
        EnterFailure::Unknown => 0,
        EnterFailure::CableNotEprCapable => 1,
        EnterFailure::VconnSourceFailed => 2,
        EnterFailure::RdoNotEprCapable => 3,
        EnterFailure::SourceUnable => 4,
        EnterFailure::PdoNotEprCapable => 5,
        EnterFailure::Invalid(code) => code,
    }
}
