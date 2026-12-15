//! Cable inspection routing, receive timing and discovery transport.
use super::{CablePhase, Clock, Error, GatedBus, Platform, Session, Waiter};
use crate::config::ConfigRegister;
use crate::header::{self, vdm};
use crate::register::{self, control1, switches0};
use crate::service as pd_service;
use pd_protocol::pd_discovery;
use pd_protocol::pd_rx::Sop;
use pd_protocol::pd_spr::Supply;

// tVCONNStable wait before the first cable Message.
const VCONN_SETTLE_MS: u64 = 50;

impl<'a, B: GatedBus, D: Waiter, C: Clock, P: Platform> Session<'a, B, D, C, P> {
    /// Cable breadcrumb (`cable_step`), published at once so the flash log
    /// holds the last one reached even if the tester stops right after it.
    pub(super) fn cable_mark(&mut self, step: u8) {
        if !((P::TRACE_STEPS && self.config.trace_steps)
            || (P::TRACE_CABLE && self.config.trace_cable))
            || step <= self.observation.cable_step
        {
            return;
        }
        self.observation.cable_step = step;
        if let Some(publish) = self.config.publish {
            let mut observation = self.observation;
            observation.restore_unverified = self.unverified;
            publish(observation);
        }
    }
    /// tVCONNStable wait that keeps servicing RX: Port Partner traffic has
    /// priority over the cable AMS (section 7.3), so it ends the inspection.
    async fn vconn_settle(&mut self) -> Result<(), Error<B::Error>> {
        let began = self.clock.now_ms();
        while self.clock.now_ms().saturating_sub(began) < VCONN_SETTLE_MS {
            self.delay.delay_ms(1).await;
            if let Some(packet) = self.poll().await? {
                if packet.frame().sop() != Sop::Partner {
                    return Err(Error::Peer);
                }
                self.enqueue(packet)?;
                return self.defer(b'M');
            }
        }
        Ok(())
    }
    async fn cable_wait(
        &mut self,
        timeout_ms: u64,
    ) -> Result<Option<pd_service::Packet>, Error<B::Error>> {
        let began = self.clock.now_ms();
        for _ in 0..512 {
            let packet = match self.dequeue() {
                Some(packet) => Some(packet),
                None => self.poll().await?,
            };
            if self.clock.now_ms().saturating_sub(began) >= timeout_ms {
                return if packet.is_some() {
                    Err(Error::Peer)
                } else {
                    Ok(None)
                };
            }
            if let Some(packet) = packet {
                // Section 7.3: the Port Partner's AMS takes priority.
                if packet.frame().sop() == Sop::Partner {
                    self.enqueue(packet)?;
                    return self.defer(b'M');
                }
                return Ok(Some(packet));
            }
            self.delay.delay_ms(1).await;
        }
        Err(Error::Budget)
    }
    pub(super) async fn cable_safe5(&mut self) -> Result<(), Error<B::Error>> {
        let raw = self.vbus_raw().await?;
        if !(4750..=5500).contains(&(P::voltage_mv(raw))) {
            return Err(Error::InputVoltage { raw });
        }
        Ok(())
    }
    pub(super) async fn cable_operation(
        &mut self,
        next_id: u8,
        last_id: Option<u8>,
    ) -> Result<usbpd_traits::CableReport, Error<B::Error>> {
        use usbpd_traits::{CableReport, CableStatus};
        if self.cable_phase != CablePhase::Idle
            || self.emarker.is_some()
            || next_id > 7
            || last_id.is_some_and(|id| id > 7)
            || !self.trace().contract_seen
            || self.trace().target_mv != 5000
            || self.trace().supply != Supply::Fixed
            || !self.config.selection.is_some_and(|s| {
                s.cable_active() && s.target_mv() == 5000 && s.target_supply() == Supply::Fixed
            })
            || self.trace().peer_revision != Some(3)
            || self.pending_tx.is_some()
            || self.reset_in_progress()
            || self.queue.iter().any(Option::is_some)
        {
            return Err(Error::Request);
        }
        let original_switch = match self.observation.selected_cc {
            Some(1) => switches0::PDWN1 | switches0::PDWN2 | switches0::MEAS_CC1,
            Some(2) => switches0::PDWN1 | switches0::PDWN2 | switches0::MEAS_CC2,
            _ => return Err(Error::Orientation),
        };
        let mut report = CableReport {
            status: CableStatus::Timeout,
            objects: [0; 7],
            count: 0,
            revision: 0,
            next_tx_id: next_id,
            last_rx_id: last_id,
        };
        // Inspection topology is authorized by the board profile, not inferred.
        if self.observation.selected_cc != Some(P::INSPECTION_CC) {
            // Nothing was sent: no stale reason from an earlier inspection.
            self.trace().cable_modes.sync = pd_protocol::pd_cable_modes::Sync::NotSent;
            self.trace().cable_active = false;
            self.trace().cable_report = Some(report);
            return Ok(report);
        }
        self.cable_safe5().await?;
        if self.byte(register::SWITCHES0).await? != original_switch
            || self.byte(register::CONTROL1).await? != 0
        {
            return Err(Error::Request);
        }
        let requested_mode = self.config.selection.and_then(|s| s.cable_mode());
        let previous_report = self.trace().cable_report;
        pd_discovery::begin(self, requested_mode, previous_report)?;
        if requested_mode.is_none()
            && let Some(notify) = self.config.identity_started
        {
            notify();
        }
        self.trace().cable_active = true;
        self.trace().cable_report = None;
        self.cable_phase = CablePhase::Identity;
        // Breadcrumbs restart for every query; the count tells them apart.
        self.observation.cable_step = 0;
        self.cable_done_ms = None;
        self.observation.cable_queries = self.observation.cable_queries.saturating_add(1);
        self.cable_mark(10);

        // Apply the board-authorized inspection routing; no role negotiation is
        // added by this transport. Any direct-VCONN deviation belongs to its profile.
        self.checked(ConfigRegister::Switches0, P::INSPECTION_SWITCHES0)
            .await?;
        self.trace().vconn_on = true;
        // Wait 50 ms for cable controller to power up and stabilize (tVCONNStable)
        let inspected = match self.vconn_settle().await {
            Ok(()) => {
                self.checked(ConfigRegister::Control1, control1::ENSOP1)
                    .await?;
                pd_discovery::inspect(self, next_id, last_id, requested_mode, previous_report).await
            }
            Err(error) => Err(error),
        };
        self.cable_mark(27);
        report = match inspected {
            Ok(report) => report,
            // Nothing pending on the wire: end through the normal restore, with
            // no partial results kept, and let Ready receive the queued Message.
            Err(Error::Deferred) => {
                self.receiver.allow_cable_extended(false);
                self.trace().cable_modes = pd_protocol::pd_cable_modes::Discovery::EMPTY;
                if let Some(store) = self.config.svids {
                    store.clear();
                }
                CableReport {
                    status: CableStatus::Deferred,
                    ..report
                }
            }
            Err(error) => return Err(error),
        };

        self.checked(ConfigRegister::Control1, 0).await?;
        self.checked(ConfigRegister::Switches0, original_switch)
            .await?;
        self.trace().vconn_on = false;
        self.cable_phase = CablePhase::Idle;
        self.trace().cable_active = false;
        report.next_tx_id = next_id;
        report.last_rx_id = last_id;
        self.trace().cable_report = Some(report);
        self.cable_mark(28);
        if (P::TRACE_STEPS && self.config.trace_steps)
            || (P::TRACE_CABLE && self.config.trace_cable)
        {
            self.cable_done_ms = Some(self.clock.now_ms());
        }
        Ok(report)
    }
}

impl pd_discovery::Packet for pd_service::Packet {
    fn frame(&self) -> pd_protocol::pd_rx::Frame<'_> {
        pd_service::Packet::frame(self)
    }
}

/// `pd-boot-diagnostic` breadcrumbs for an acknowledged cable request (odd
/// steps 11-25; its reply is the next even step). 10 = VCONN on, 27 = the
/// inspection returned, 28 = VCONN off and restored, 30/31 = Ready after it.
fn cable_step(bytes: &[u8], sop: Sop) -> u8 {
    let header = u16::from_le_bytes([bytes[0], bytes[1]]);
    const GET_MANUFACTURER_INFO: u16 = header::EXTENDED | header::extended::GET_MANUFACTURER_INFO;
    let command = u32::from(bytes.get(2).copied().unwrap_or(0)) & vdm::COMMAND;
    match (sop, header & header::KIND) {
        (Sop::Cable, header::control::SOFT_RESET) => 11,
        (Sop::Cable, header::data::VENDOR_DEFINED) if command == vdm::DISCOVER_IDENTITY => 13,
        (Sop::Cable, header::data::VENDOR_DEFINED) if command == vdm::DISCOVER_SVIDS => 15,
        (Sop::Cable, header::data::VENDOR_DEFINED) => 17, // Discover Modes
        (Sop::Cable, GET_MANUFACTURER_INFO) => 19,
        (Sop::Cable, header::control::GET_STATUS) => 21,
        (Sop::CableDoublePrime, header::control::SOFT_RESET) => 23,
        (Sop::CableDoublePrime, _) => 25, // Get_Status
        _ => 0,
    }
}
impl<B: GatedBus, D: Waiter, C: Clock, P: Platform> pd_discovery::Transport
    for Session<'_, B, D, C, P>
{
    const RESPONSE_TIMEOUT_MS: u64 = P::CABLE_RESPONSE_TIMEOUT_MS;
    const SVID_NO_PROGRESS_TIMEOUT_MS: u64 = P::CABLE_SVID_NO_PROGRESS_TIMEOUT_MS;
    type Error = Error<B::Error>;
    type Packet = pd_service::Packet;
    fn fault(fault: pd_discovery::Fault) -> Self::Error {
        match fault {
            pd_discovery::Fault::Peer => Error::Peer,
            pd_discovery::Fault::Request => Error::Request,
        }
    }
    fn is_tx_timeout(error: &Self::Error) -> bool {
        matches!(error, Error::TxTimeout)
    }
    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }
    fn supports_second(&self) -> bool {
        true
    } // owner-authorized scope on this board
    async fn send(&mut self, bytes: &[u8], sop: Sop) -> Result<(), Self::Error> {
        self.send_sop(bytes, sop).await?;
        self.cable_mark(cable_step(bytes, sop));
        Ok(())
    }
    async fn wait(&mut self, timeout_ms: u64) -> Result<Option<Self::Packet>, Self::Error> {
        let packet = self.cable_wait(timeout_ms).await?;
        // A reply to the request just acknowledged: its step plus one.
        let sent = self.observation.cable_step;
        if packet.is_some() && (11..=25).contains(&sent) && sent % 2 == 1 {
            self.cable_mark(sent + 1);
        }
        Ok(packet)
    }
    fn discovery(&mut self) -> &mut pd_protocol::pd_cable_modes::Discovery {
        &mut self.trace().cable_modes
    }
    fn store(&self) -> Option<&dyn pd_protocol::pd_svids::Store> {
        self.config.svids
    }
    fn receive_id(&self) -> u8 {
        self.cable_rx_id
    }
    fn set_receive_id(&mut self, id: u8) {
        self.cable_rx_id = id;
    }
    fn phase(&self) -> CablePhase {
        self.cable_phase
    }
    fn set_phase(&mut self, phase: CablePhase) {
        self.cable_phase = phase;
    }
    fn allow_extended(&mut self, enabled: bool) {
        self.receiver.allow_cable_extended(enabled);
    }
    fn set_report(&mut self, report: Option<usbpd_traits::CableReport>) {
        self.trace().cable_report = report;
    }
    async fn recheck_power(&mut self) -> Result<(), Self::Error> {
        self.cable_safe5().await
    }
    async fn select_second(&mut self) -> Result<(), Self::Error> {
        self.checked(ConfigRegister::Control1, control1::ENSOP2)
            .await
    }
}
