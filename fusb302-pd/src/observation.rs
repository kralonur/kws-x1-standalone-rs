//! Controller/protocol telemetry; board UI and flash history stay with callers.
use embassy_time::{Duration, Instant};
use pd_inspect::{
    pd_cable::CableReport,
    pd_contract::{EprState, Supply},
    pd_rx::Advertisements,
};
use pd_message::header::{ControlType, DataType, ExtendedType, MessageType};

use crate::{
    port::{Cause, Trace},
    snapshot::Snapshot,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    /// Passive configuration: FUSB302 Rd released, no TX/GoodCRC/RX.
    Passive,
    Failed,
    Skipped,
    Measuring,
    Guarded,
    Verify,
    Receiving,
    Captured,
    NoCapabilities,
    Negotiating,
    Contracted,
    /// `pd-hold-diagnostic` build: Rd kept after the CC check, no session.
    Hold,
}

/// Which VBUS check timed out after Hard Reset, with the relevant sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetTimeout {
    NoDrop { lowest_mv: u16 },
    NoReturn { last_mv: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SprObservation {
    pub reset_timeout: Option<ResetTimeout>,
    pub vbus_pre_mv: Option<u16>,
    pub vbus_rdy_mv: Option<u16>,
    pub vbus_post_mv: Option<u16>,
    pub vbus_live_mv: Option<u16>,
    pub selected_mv: Option<u16>,
    pub selected_ma: Option<u16>,
    pub selected_supply: Supply,
    pub cable_active: bool,
    pub vconn_on: bool,
    pub cable_report: Option<CableReport>,
    pub cable_modes: pd_inspect::pd_cable_modes::Discovery,
    /// What the target asks for: fixed, PPS or SPR AVS.
    pub supply: Supply,
    pub tx_off_verified: bool,
    pub tx_written: bool,
    pub tx_sent_irq: bool,
    pub tx_goodcrc: bool,
    pub accept_seen: bool,
    pub psrdy_seen: bool,
    pub contract_seen: bool,
    pub failed_address: u8,
    pub peer_revision: Option<u8>,
    pub request_id: Option<u8>,
    pub elapsed_ack_ms: Option<u16>,
    pub elapsed_accept_ms: Option<u16>,
    pub elapsed_psrdy_ms: Option<u16>,
    pub packets_serviced: u16,
    pub target_mv: u16,
    pub target_ma: u16,
    /// Operating current of the last Request sent, in mA (RDO bits 19..10 for
    /// fixed, 6..0 for PPS and SPR AVS).
    pub request_ma: u16,
    /// Last deferral: b'G' SinkTxOK not seen in time, b'M' SOP Message first, b'C' a
    /// SOP Message arrived and ours was dropped unsent;
    /// or b'Q': the last AMS start was sent after a quiet stale SinkTxNG window.
    pub sink_tx_cause: u8,
    /// What the Source answered to the information requests (`pd_partner`).
    pub partner: pd_inspect::pd_partner::PartnerInfo,
    /// The Source's EPR offer, when asked (`pd_spr::Limits::EPR_OFFER`).
    pub epr_offer: pd_inspect::pd_contract::EprOffer,
    pub epr_state: pd_inspect::pd_contract::EprState,
    pub epr_keep_alives: u16,
    /// Largest observed SOP traffic gap during EPR, ms. Timestamped at the
    /// native receive/TX-ack boundary, not an electrical waveform measurement.
    pub epr_max_silence_ms: u16,
}
impl SprObservation {
    pub const fn pending() -> Self {
        Self {
            reset_timeout: None,
            vbus_pre_mv: None,
            vbus_rdy_mv: None,
            vbus_post_mv: None,
            vbus_live_mv: None,
            selected_mv: None,
            selected_ma: None,
            selected_supply: Supply::Fixed,
            cable_active: false,
            vconn_on: false,
            cable_report: None,
            cable_modes: pd_inspect::pd_cable_modes::Discovery::EMPTY,
            supply: Supply::Fixed,
            tx_off_verified: false,
            tx_written: false,
            tx_sent_irq: false,
            tx_goodcrc: false,
            accept_seen: false,
            psrdy_seen: false,
            contract_seen: false,
            failed_address: 0x22,
            peer_revision: None,
            request_id: None,
            elapsed_ack_ms: None,
            elapsed_accept_ms: None,
            elapsed_psrdy_ms: None,
            packets_serviced: 0,
            target_mv: 0,
            target_ma: 0,
            request_ma: 0,
            sink_tx_cause: 0,
            partner: pd_inspect::pd_partner::PartnerInfo::PENDING,
            epr_offer: pd_inspect::pd_contract::EprOffer::NotAsked,
            epr_state: pd_inspect::pd_contract::EprState::Spr,
            epr_keep_alives: 0,
            epr_max_silence_ms: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Observation {
    pub snapshot: Option<Snapshot>,
    pub phase: Phase,
    pub failed_register: u8,
    pub failed_value: Option<u8>,
    pub irq_high: bool,
    pub irq_count: u32,
    pub restore_unverified: bool,
    pub cc_status: Option<[u8; 2]>,
    pub post_snapshot: Option<Snapshot>,
    pub selected_cc: Option<u8>,
    pub capabilities: Option<pd_inspect::pd_rx::Advertisements>,
    pub rx_packets: u16,
    pub rx_last_header: Option<u16>,
    pub rx_flags: [u8; 3],
    pub rx_error: u8,
    pub spr: Option<SprObservation>,
    /// `pd-boot-diagnostic` only (`docs/SAFETY.md`): furthest session
    /// step reached (0 = not traced) and ms since GoodCRC was enabled.
    pub boot_step: u8,
    pub boot_step_ms: u16,
    /// Furthest cable inspection breadcrumb (10-31, `pd_spr_phy::cable_step`),
    /// with `trace_steps` or `trace_cable`; 0 = none.
    pub cable_step: u8,
    /// Cable queries started in this session (diagnostic builds).
    pub cable_queries: u8,
}

impl Default for Observation {
    fn default() -> Self {
        Self::new()
    }
}
impl Observation {
    pub const fn new() -> Self {
        Self {
            snapshot: None,
            phase: Phase::Waiting,
            failed_register: 0,
            failed_value: None,
            irq_high: true,
            irq_count: 0,
            restore_unverified: false,
            cc_status: None,
            post_snapshot: None,
            selected_cc: None,
            capabilities: None,
            rx_packets: 0,
            rx_last_header: None,
            rx_flags: [0; 3],
            rx_error: 0,
            spr: None,
            boot_step: 0,
            boot_step_ms: 0,
            cable_step: 0,
            cable_queries: 0,
        }
    }
}

/// Turns what happens on the wire into an [`Observation`].
#[derive(Debug, Default)]
pub struct Recorder {
    steps_since: Option<Instant>,
    /// Acknowledged, and not answered yet.
    requested_at: Option<Instant>,
    /// Last message in EPR Mode.
    epr_at: Option<Instant>,
}

impl Recorder {
    /// With `steps_since`, show how far the session gets, counted from there
    /// (`pd-boot-diagnostic`).
    pub fn new(steps_since: Option<Instant>) -> Self {
        Self {
            steps_since,
            ..Self::default()
        }
    }

    pub fn record(&mut self, observation: &mut Observation, at: Instant, trace: &Trace) {
        let spr = observation.spr.get_or_insert_with(SprObservation::pending);
        let mut step = 0;
        match trace {
            Trace::Received(message) => {
                let header = message.header();
                observation.rx_packets = observation.rx_packets.wrapping_add(1);
                observation.rx_last_header = Some(header.0);
                spr.packets_serviced = spr.packets_serviced.saturating_add(1);
                self.epr_traffic(spr, at);
                step = 4;
                let since = |asked: Instant| milliseconds(at.saturating_duration_since(asked));
                match (header.message_type(), self.requested_at) {
                    (MessageType::Data(DataType::SourceCapabilities), _) => {
                        observation.capabilities = Some(advertisements(message.body()));
                        step = 5;
                    }
                    (MessageType::Control(ControlType::Accept), Some(asked)) => {
                        spr.accept_seen = true;
                        spr.elapsed_accept_ms = Some(since(asked));
                        step = 8;
                    }
                    (MessageType::Control(ControlType::PsRdy), Some(asked)) => {
                        spr.psrdy_seen = true;
                        spr.contract_seen = true;
                        spr.elapsed_psrdy_ms = Some(since(asked));
                        self.requested_at = None;
                        step = 9;
                    }
                    // The contract before stays in force, if there is one.
                    (MessageType::Control(ControlType::Reject | ControlType::Wait), Some(_)) => {
                        spr.accept_seen = spr.contract_seen;
                        spr.psrdy_seen = spr.contract_seen;
                        self.requested_at = None;
                    }
                    _ => {}
                }
            }
            Trace::Sent(header, took) => {
                spr.tx_written = true;
                spr.tx_goodcrc = true;
                spr.tx_sent_irq = true;
                spr.sink_tx_cause = 0;
                self.epr_traffic(spr, at);
                match header.message_type() {
                    MessageType::Data(DataType::Request | DataType::EprRequest) => {
                        spr.request_id = Some(header.message_id());
                        spr.elapsed_ack_ms = Some(milliseconds(*took));
                        spr.elapsed_accept_ms = None;
                        spr.elapsed_psrdy_ms = None;
                        spr.accept_seen = false;
                        spr.psrdy_seen = false;
                        self.requested_at = Some(at);
                        step = 7;
                    }
                    MessageType::Extended(ExtendedType::ExtendedControl)
                        if spr.epr_state == EprState::Active =>
                    {
                        spr.epr_keep_alives = spr.epr_keep_alives.saturating_add(1);
                    }
                    _ => {}
                }
            }
            Trace::Unacknowledged(_) => {
                spr.tx_written = true;
                spr.tx_goodcrc = false;
                spr.tx_sent_irq = false;
                step = 6;
            }
            Trace::Withheld(_, cause) => {
                spr.sink_tx_cause = match cause {
                    Cause::Refused => b'G',
                    Cause::Busy => b'M',
                    Cause::Overtaken => b'C',
                };
            }
            Trace::Recovered(_) => self.requested_at = None,
        }
        if let Some(since) = self.steps_since
            && step > observation.boot_step
        {
            observation.boot_step = step;
            observation.boot_step_ms = milliseconds(at.saturating_duration_since(since)).min(9_999);
        }
    }

    fn epr_traffic(&mut self, spr: &mut SprObservation, at: Instant) {
        if spr.epr_state != EprState::Active {
            self.epr_at = None;
        } else if let Some(last) = self.epr_at.replace(at) {
            let gap = milliseconds(at.saturating_duration_since(last));
            spr.epr_max_silence_ms = spr.epr_max_silence_ms.max(gap);
        }
    }
}

fn milliseconds(duration: Duration) -> u16 {
    duration.as_millis().min(u16::MAX.into()) as u16
}

fn advertisements(objects: &[u8]) -> Advertisements {
    let words = objects.as_chunks::<4>().0.iter();
    Advertisements::new(words.map(|bytes| u32::from_le_bytes(*bytes)))
}
