//! Hard Reset signaling, session restart and transitions to default after reset or BIST.
use super::{
    CablePhase, Clock, Error, GatedBus, Lifecycle, Platform, RequestStage, ResetStep, Session,
    Waiter,
};
use crate::config::Setting;
use crate::register::{self, interrupt, interrupta, interruptb};
use crate::{observation as pd, service as pd_service, snapshot};
use fusb302_driver::{
    Address, Fusb302, Reset,
    control::{Control1, Control3},
    register::Readable,
};

// BIST Carrier Mode length: nominal tBISTContMode (30-60 ms, Table 7.10); the
// carrier must stop within tBISTContMode of starting (section 7.31.6.2).
const BIST_CARRIER_MS: u32 = 45;
/// Hard Reset timer cases are re-checked against the minimum of each timer
/// (Table 7.10): tSenderResponse 27 ms, tPSTransition (SPR) 450 ms.
const SENDER_RESPONSE_MIN_MS: u64 = 27;
const PS_TRANSITION_MIN_MS: u64 = 450;
/// EPR tPSTransition minimum and tTypeCSinkWaitCap minimum (USB PD Table 7.10).
const EPR_PS_TRANSITION_MIN_MS: u64 = 830;
const EPR_WAIT_CAP_MIN_MS: u64 = 310;
/// tHardResetComplete max (Table 7.10): without I_HARDSENT by then, the
/// Hard Reset counts as sent (section 7.31.10.1).
const HARD_RESET_COMPLETE_MS: u64 = 5;
/// SPR Hard Reset (§4.4.1, Tables 4.7, 4.9 and 7.10): allow margin over
/// tPSHardReset + tSafe0V (35 + 650 ms) to reach vSafe0V (≤0.8 V), then
/// tSrcRecover + tSrcTurnOn (1000 + 275 ms) to recover. The local 4.5–5.5 V
/// window widens the vSafe5V minimum of 4.75 V.
const VBUS_SAFE0_MV: u32 = 800;
const VBUS_OFF_MS: u64 = 1_000;
/// EPR tPSHardReset max 35 ms plus tPSSourceOff max 1400 ms, rounded up
/// to allow the sensor/poll boundary (USB PD Table 7.10).
const EPR_VBUS_OFF_MS: u64 = 1_500;
const VBUS_ON_MS: u64 = 1_500;

impl<'a, B: GatedBus, D: Waiter, C: Clock, P: Platform> Session<'a, B, D, C, P> {
    // Reset only the protocol logic, never the device or its CC routing.
    async fn reset_pd_logic(&mut self) -> Result<(), Error<B::Error>> {
        self.register = Some(register::RESET);
        Fusb302::new(&mut *self.bus, Address::B)
            .reset(Reset::PdLogic)
            .await
            .map_err(|source| Error::Bus {
                address: snapshot::ADDRESS,
                register: register::RESET,
                source,
            })
    }

    /// PE_SNK_Hard_Reset (section 9.2.4.8), only in a mandatory case
    /// (`docs/SAFETY.md`) re-checked here: one armed by a Protocol
    /// Error, or a response timer past its minimum (SenderResponseTimer after the
    /// GoodCRC of our Request or Soft_Reset, PSTransitionTimer after Accept).
    /// Never for SinkWaitCapTimer, never through the SinkTxOK gate (section 7.1.3).
    pub(super) async fn send_hard_reset(&mut self) -> Result<(), Error<B::Error>> {
        P::set_rx_idle(false);
        let now = self.clock.now_ms();
        let since = |at: Option<u64>, min: u64| at.is_some_and(|at| now.saturating_sub(at) >= min);
        let timed_out = ((self.request == Some(RequestStage::AwaitReply)
            || self.reset == Some(ResetStep::AwaitAccept))
            && since(self.t_ack, SENDER_RESPONSE_MIN_MS))
            || (self.request == Some(RequestStage::TransitionSink)
                && since(
                    self.t_accept,
                    if self.epr_wire.active() {
                        EPR_PS_TRANSITION_MIN_MS
                    } else {
                        PS_TRANSITION_MIN_MS
                    },
                ))
            || self.epr_wire.awaiting_keep_alive()
                && since(self.epr_ack_ms, SENDER_RESPONSE_MIN_MS)
            || (self.epr_wire.awaiting_capabilities() || self.epr_wire.awaiting_exit())
                && since(self.epr_ack_ms, EPR_WAIT_CAP_MIN_MS);
        let startup_reset = matches!(
            self.reset,
            Some(ResetStep::AcceptPartner | ResetStep::WaitCapsAfterReset)
        );
        if !(self.config.persistent || self.unheard_restart)
            || (self.trace().peer_revision.is_none() && !startup_reset && !self.unheard_restart)
            || self.pending_tx.is_some()
            || self.cable_phase != CablePhase::Idle
            || !(self.hard_reset_armed || timed_out)
        {
            return Err(Error::Request);
        }
        // Only seen if the tester stays powered through the VBUS drop.
        if let Some(publish) = self.config.publish {
            let mut observation = self.observation;
            observation.restore_unverified = self.unverified;
            publish(observation);
        }
        let control3 = Control3::from_bits(self.byte(Readable::Control3).await?);
        // SEND_HARD_RESET clears itself, so this write cannot be read back.
        self.unverified = true;
        self.hard_reset_sent = true; // before the await: it may have gone out
        Fusb302::new(&mut *self.bus, Address::B)
            .send_hard_reset_with_control3(control3)
            .await
            .map_err(|source| Error::Bus {
                address: snapshot::ADDRESS,
                register: Readable::Control3 as u8,
                source,
            })?;
        // Section 7.31.10.1: without I_HARDSENT within tHardResetComplete, the
        // Hard Reset counts as sent.
        let began = self.clock.now_ms();
        loop {
            let flags = self
                .take_interrupt(fusb302_driver::register::Interrupt::A)
                .await?; // read-clear
            self.observation.rx_flags[0] |= flags;
            if flags & interrupta::I_HARDRST != 0 {
                self.hard_reset_received = true; // the Source's crossed ours
            }
            if flags & interrupta::I_HARDSENT != 0 {
                return Ok(());
            }
            if self.clock.now_ms().saturating_sub(began) >= HARD_RESET_COMPLETE_MS {
                return Ok(());
            }
            self.delay.delay_ms(1).await;
        }
    }
    /// The caller's restart from the idle contract the stop path reached
    /// (`Error::StopRequested`, `docs/SAFETY.md`): Hard Reset Signaling, after
    /// which the Source cycles VBUS and VCONN and starts over as at attach
    /// (section 7.1.3). `transition_to_default` follows, as for any sent one.
    pub async fn restart(&mut self) -> Result<(), Error<B::Error>> {
        if self.stopped() {
            return Err(Error::Stopped);
        }
        self.lifecycle = Lifecycle::Halted;
        self.arm_hard_reset();
        self.send_hard_reset().await
    }
    /// The caller's restart of a Source it never answered, right after
    /// `start` (`docs/SAFETY.md`): even a Source in PE_SRC_Disabled between
    /// idle offers responds to Hard Reset Signaling and restarts negotiation
    /// (sections 9.2.3.7 and 7.32.4). Refused once anything was received.
    /// `transition_to_default` follows.
    pub async fn restart_unheard(&mut self) -> Result<(), Error<B::Error>> {
        if self.stopped() {
            return Err(Error::Stopped);
        }
        if self.observation.rx_packets != 0 || self.trace().peer_revision.is_some() {
            return Err(Error::Request);
        }
        self.lifecycle = Lifecycle::Halted;
        self.unheard_restart = true;
        self.arm_hard_reset();
        self.send_hard_reset().await
    }
    /// BIST Carrier Mode (sections 5.4.1, 9.2.28.1.1), once per classified
    /// request: CONTROL1 BIST_MODE2 then CONTROL0 TX_START (as Chromium EC's
    /// FUSB302 driver), BIST_CARRIER_MS, BIST_MODE2 cleared (checked). Then
    /// PE_SNK_Transition_to_default without Hard Reset: PD_RESET, read-clear the
    /// flags (I_HARDRST or a fault ends here), a fresh receiver, VBUS still in
    /// the local 5 V window, and only fresh Source_Capabilities may follow.
    pub(super) async fn send_bist_carrier(&mut self) -> Result<(), Error<B::Error>> {
        if !core::mem::take(&mut self.bist_carrier_armed)
            || self.pending_tx.is_some()
            || self.reset_in_progress()
            || self.cable_phase != CablePhase::Idle
            || self.queue.iter().any(Option::is_some)
            || self.contract_object != Some(1)
            || self.bist_test_data
        {
            return Err(Error::Request);
        }
        let mut control1 = Control1::from_bits(self.byte(Readable::Control1).await?);
        control1.bist_mode2 = true;
        self.checked(Setting::Control1(control1)).await?;
        // The session excludes pending TX and just verified BIST_MODE2.
        // Pulse TX_START without interposing extra control or status reads.
        self.register = Some(Readable::Control0 as u8);
        self.trace().failed_address = snapshot::ADDRESS;
        Fusb302::new(&mut *self.bus, Address::B)
            .start_tx()
            .await
            .map_err(|source| Error::Bus {
                address: snapshot::ADDRESS,
                register: Readable::Control0 as u8,
                source,
            })?;
        self.delay.delay_ms(BIST_CARRIER_MS).await;
        control1.bist_mode2 = false;
        self.checked(Setting::Control1(control1)).await?;
        self.trace().bist_carriers = self.trace().bist_carriers.saturating_add(1);
        self.reset_pd_logic().await?;
        let flags = self.take_boundary_flags().await?;
        if flags[0] & interrupta::I_HARDRST != 0 {
            self.hard_reset_received = true;
            return Err(Error::Rx(pd_service::Error::HardReset));
        }
        // I_OCP_TEMP; TX completion flags from the carrier are not documented.
        if flags[0] & interrupta::I_OCP_TEMP != 0 {
            return Err(Error::Rx(pd_service::Error::PhyFault));
        }
        self.receiver = pd_service::Receiver::for_spr_boundary();
        if !(4500..=5500).contains(&self.vbus_mv().await?) {
            return Err(Error::BistCarrierVbus);
        }
        self.begin_reset();
        self.recovering = false;
        self.reset = Some(ResetStep::WaitCapsAfterCarrier);
        Ok(())
    }
    /// PE_SNK_Transition_to_default (section 9.2.4.9) after Hard Reset Signaling
    /// was sent or received: reset the FUSB302 PD logic (section 7.1.3, the
    /// protocol layer), restore the boot baseline without touching Rd, then see
    /// VBUS fall to vSafe0V and return to the local 5 V window. The caller then
    /// resets the MCU, so the next session starts like a power-up at 5 V. On VBUS
    /// power the tester loses power during the wait instead.
    pub async fn transition_to_default(&mut self) -> Result<(), Error<B::Error>> {
        if self.lifecycle == Lifecycle::Finished
            || !(self.hard_reset_sent || self.hard_reset_received)
        {
            return Err(Error::Stopped);
        }
        P::set_rx_idle(false);
        let vbus_off_ms = if self.epr_wire.active() {
            EPR_VBUS_OFF_MS
        } else {
            VBUS_OFF_MS
        };
        self.epr_wire = pd_protocol::pd_spr::EprWire::new();
        self.trace().epr_state = pd_protocol::pd_spr::EprState::Spr;
        self.lifecycle = Lifecycle::Finished;
        self.unverified = true;
        self.reset_pd_logic().await?;
        self.restore_baseline().await?;
        let began = self.clock.now_ms();
        let mut lowest = self.vbus_mv().await?;
        while lowest >= VBUS_SAFE0_MV {
            if self.clock.now_ms().saturating_sub(began) >= vbus_off_ms {
                self.trace().reset_timeout = Some(pd::ResetTimeout::NoDrop {
                    lowest_mv: lowest.min(u16::MAX.into()) as u16,
                });
                return Err(Error::HardResetVbus);
            }
            self.delay.delay_ms(5).await;
            lowest = lowest.min(self.vbus_mv().await?);
        }
        let off = self.clock.now_ms();
        loop {
            let mv = self.vbus_mv().await?;
            if (4500..=5500).contains(&mv) {
                break;
            }
            if self.clock.now_ms().saturating_sub(off) >= VBUS_ON_MS {
                self.trace().reset_timeout = Some(pd::ResetTimeout::NoReturn {
                    last_mv: mv.min(u16::MAX.into()) as u16,
                });
                return Err(Error::HardResetVbus);
            }
            self.delay.delay_ms(5).await;
        }
        // Read-clear the latched flags so the next start sees a clean boundary.
        // Only the Hard Reset's own (I_HARDRST, I_HARDSENT) and TOGDONE may be set.
        let flags = self.take_boundary_flags().await?;
        if flags[0] & !(interrupta::I_TOGDONE | interrupta::I_HARDSENT | interrupta::I_HARDRST) != 0
            || flags[1] & interruptb::I_GCRCSENT != 0
            || flags[2] & interrupt::I_COLLISION != 0
        {
            return Err(Error::Rx(pd_service::Error::TransmissionFault));
        }
        self.unverified = false;
        Ok(())
    }
}
