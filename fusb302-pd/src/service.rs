//! Bounded receive transport for guarded RX capture and the checked SPR PHY.
//! Interrupt reads acknowledge hardware; FIFO reads consume bytes. No writes.
//! RX-only mode rejects transmission flags; SPR mode exposes them to its owner.
//! Sniffer mode is RX-only and also rejects retry/toggle/collision/TX-FIFO evidence.

use crate::pd_rx;
use crate::register::{FIFOS, INTERRUPTS, STATUS1, interrupt, interrupta, interruptb, status1};
use embedded_hal_async::i2c::I2c;
use fusb302_driver::{Address, Fusb302, register::Readable};
use fusb302_wire::{FrameError, MAX_FRAME_BYTES, ReadError, read_nonempty};
use pd_message::{HEADER_LEN, OBJECT_LEN};

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Halted,
    Bus { register: u8, source: E },
    HardReset,
    PhyFault,
    UnexpectedTransmission,
    TransmissionFault,
    RxFull,
    Fifo(FrameError),
    Frame(pd_rx::Error),
}

// One FIFO token (DS Table 42) precedes the PD header.
const DATA_START: usize = 1 + HEADER_LEN;
// Both the FIFO length and the checked data length fit in a byte.
const _: () = assert!(MAX_FRAME_BYTES <= u8::MAX as usize);

/// Owned, CRC-checked packet. No public constructor or mutable byte access.
#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    bytes: [u8; MAX_FRAME_BYTES],
    length: u8,
    header: u16,
    data_len: u8,
    source_caps: bool,
}
impl Packet {
    /// A frame that the FIFO reader has already checked, with its token and CRC.
    pub(crate) fn new(frame: &[u8]) -> Option<Self> {
        let mut bytes = [0; MAX_FRAME_BYTES];
        bytes.get_mut(..frame.len())?.copy_from_slice(frame);
        Self::checked(bytes, frame.len(), true, true).ok()
    }
    fn checked(
        bytes: [u8; MAX_FRAME_BYTES],
        length: usize,
        cable: bool,
        partner: bool,
    ) -> Result<Self, pd_rx::Error> {
        let (frame, _) = pd_rx::decode_with(&bytes[..length], cable, partner)?;
        // The borrowed Frame cannot move with its backing bytes. Retain only
        // the checked facts needed by the sniffer, including SOP/type gating.
        Ok(Self {
            length: length as u8,
            header: frame.header(),
            data_len: frame.data().len() as u8,
            source_caps: frame.source_capabilities().is_ok(),
            bytes,
        })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.length)]
    }
    pub fn header(&self) -> u16 {
        self.header
    }
    /// Checked PD data, excluding token, header, CRC and any trailing bytes.
    pub fn data(&self) -> &[u8] {
        &self.bytes[DATA_START..DATA_START + usize::from(self.data_len)]
    }
    /// Raw PDOs only for frames accepted by [`pd_rx::Frame::source_capabilities`].
    pub fn source_capabilities(
        &self,
    ) -> Result<impl ExactSizeIterator<Item = u32> + '_, pd_rx::Error> {
        if !self.source_caps {
            return Err(pd_rx::Error::NotSourceCapabilities);
        }
        let objects = self.data().as_chunks::<OBJECT_LEN>().0;
        Ok(objects.iter().map(|b| u32::from_le_bytes(*b)))
    }
    /// Invariant: a `Packet` is only built after its bytes decoded. Admitting
    /// extended frames on every address cannot reject them again: the flags
    /// only gate frames whose Extended bit was already admitted.
    pub fn frame(&self) -> pd_rx::Frame<'_> {
        pd_rx::decode_with(self.bytes(), true, true)
            .expect("packet bytes were decoded before the packet was built")
            .0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Idle,
    AwaitingCompletion,
    /// CRC-checked, out-of-range chunk. Keep draining on the next poll.
    IgnoredChunk,
    Packet(Packet),
}

/// One persistent owner per known-clean FIFO session; not a recovery mechanism.
/// At most one packet / seven transactions per poll (six for ordinary frames).
/// Caller owns the bus mutex,
/// deadlines and bounded scheduling/queue; never invoke from ISR.
/// Any error or cancellation AFTER first poll permanently halts this instance.
pub struct Receiver {
    halted: bool,
    draining: bool,
    acknowledged: [u8; 3],
    attempted_register: Option<u8>,
    active_spr: bool,
    cable_extended: bool,
    partner_extended: bool,
    sniffer: bool,
    status: u8,
}
impl Receiver {
    /// Caller must establish a clean FIFO boundary with separately reviewed PHY
    /// setup. Creating a fresh instance does not reset/flush hardware or a bus.
    pub const fn at_clean_boundary() -> Self {
        Self {
            halted: false,
            draining: false,
            acknowledged: [0; 3],
            attempted_register: None,
            active_spr: false,
            cable_extended: false,
            partner_extended: false,
            sniffer: false,
            status: 0,
        }
    }
    /// Only the reviewed SPR owner may tolerate TX/GoodCRC flags and use their
    /// completion hints. It must validate pending TX, matching ACK and faults.
    /// It frames single partner Chunks so policy can answer them (Table 7.1).
    pub const fn for_spr_boundary() -> Self {
        Self {
            active_spr: true,
            partner_extended: true,
            ..Self::at_clean_boundary()
        }
    }
    /// Passthrough sniffer (`docs/SAFETY.md`): RX-only like
    /// `at_clean_boundary`, with single partner Chunks framed for the log. Any
    /// sign that the PHY transmitted, retried, toggled, saw a TX collision or
    /// holds TX FIFO bytes halts it: the tester must never transmit.
    pub const fn for_sniffer() -> Self {
        Self {
            partner_extended: true,
            sniffer: true,
            ..Self::at_clean_boundary()
        }
    }
    pub fn allow_cable_extended(&mut self, allow: bool) {
        self.cable_extended = allow && self.active_spr;
    }
    pub fn status(&self) -> u8 {
        self.status
    }
    pub fn halted(&self) -> bool {
        self.halted
    }
    /// Last attempted address, including a cancelled operation whose hardware
    /// progress/acknowledged bits are unknowable through the I2C trait.
    pub fn attempted_register(&self) -> Option<u8> {
        self.attempted_register
    }
    /// Observed read-clear flags, OR-latched even on later error/cancellation.
    /// Coalesced bits are NOT event/packet counters. Unknown in-flight results
    /// cannot be reconstructed. Caller must record these before discarding state.
    pub fn take_acknowledged(&mut self) -> [u8; 3] {
        core::mem::take(&mut self.acknowledged)
    }

    pub async fn poll<B: I2c>(&mut self, bus: &mut B) -> Result<Outcome, Error<B::Error>> {
        if self.halted {
            return Err(Error::Halted);
        }
        // Set before the first await: dropping any pending operation cannot
        // silently reuse a potentially acknowledged/partially consumed session.
        self.halted = true;
        let mut device = Fusb302::new(bus, Address::B);
        let mut interrupts = [0; 3];
        for (i, register) in INTERRUPTS.into_iter().enumerate() {
            self.attempted_register = Some(register as u8);
            interrupts[i] = device
                .take_interrupt(register)
                .await
                .map_err(|source| Error::Bus {
                    register: register as u8,
                    source,
                })?;
            self.acknowledged[i] |= interrupts[i];
        }
        if interrupts[0] & interrupta::I_HARDRST != 0 {
            return Err(Error::HardReset);
        }
        if interrupts[0] & interrupta::I_OCP_TEMP != 0 {
            return Err(Error::PhyFault);
        }
        if !self.active_spr
            && (interrupts[0] & (interrupta::I_HARDSENT | interrupta::I_TXSENT) != 0
                || interrupts[1] & interruptb::I_GCRCSENT != 0)
        {
            return Err(Error::UnexpectedTransmission);
        }
        if self.sniffer
            && (interrupts[0] & interrupta::TX_OR_TOGGLE != 0
                || interrupts[2] & interrupt::I_COLLISION != 0)
        {
            return Err(Error::UnexpectedTransmission);
        }
        // SPR: HARDSENT/SOFTFAIL (no Hard Reset or automatic Soft Reset is ever
        // requested) and I_COLLISION are faults. I_SOFTRST (a Soft_Reset was
        // received) and I_RETRYFAIL (no GoodCRC after retries) are reported to
        // the owner through `take_acknowledged`, which must validate them.
        if self.active_spr
            && (interrupts[0] & (interrupta::I_SOFTFAIL | interrupta::I_HARDSENT) != 0
                || interrupts[2] & interrupt::I_COLLISION != 0)
        {
            return Err(Error::TransmissionFault);
        }
        self.draining |= self.active_spr
            && (interrupts[0] & interrupta::I_TXSENT != 0
                || interrupts[1] & interruptb::I_GCRCSENT != 0);
        self.draining |= interrupts[2] & interrupt::I_CRC_CHK != 0; // completion hint, not CRC proof
        self.attempted_register = Some(STATUS1);
        let status = device
            .read_register(Readable::Status1)
            .await
            .map_err(|source| Error::Bus {
                register: STATUS1,
                source,
            })?;
        self.status = status;
        if status & (status1::OVRTEMP | status1::OCP) != 0
            || (self.active_spr && status & status1::TX_FULL != 0)
        {
            return Err(Error::PhyFault);
        }
        // STATUS1 TX_EMPTY set, TX_FULL clear: nothing was ever queued to send.
        if self.sniffer && status & (status1::TX_EMPTY | status1::TX_FULL) != status1::TX_EMPTY {
            return Err(Error::UnexpectedTransmission);
        }
        if status & status1::RX_FULL != 0 {
            return Err(Error::RxFull);
        }
        let outcome = if status & status1::RX_EMPTY != 0 {
            self.draining = false;
            Outcome::Idle
        } else if !self.draining {
            // RX_EMPTY alone does not establish a complete packet boundary.
            Outcome::AwaitingCompletion
        } else {
            self.attempted_register = Some(FIFOS);
            let mut bytes = [0; MAX_FRAME_BYTES];
            match read_nonempty(&mut device, &mut bytes).await {
                Ok(frame) => {
                    // Enforce the session's extended-address opt-ins as well.
                    let length = frame.fifo_len();
                    let packet =
                        Packet::checked(bytes, length, self.cable_extended, self.partner_extended)
                            .map_err(Error::Frame)?;
                    Outcome::Packet(packet)
                }
                // Ignore invalid chunk numbers (PD Table 6.57). Only this error
                // preserves CRC and framing, so keep any coalesced GoodCRC.
                Err(ReadError::Frame(FrameError::InvalidChunkNumber)) => Outcome::IgnoredChunk,
                Err(ReadError::Frame(error)) => return Err(Error::Fifo(error)),
                Err(ReadError::Bus(source)) => {
                    return Err(Error::Bus {
                        register: FIFOS,
                        source,
                    });
                }
            }
        };
        // Keep draining across coalesced events until observed empty; if a later
        // partial/malformed tail exists, software CRC/error handling halts rather
        // than scanning for tokens, retrying FIFO reads or resetting hardware.
        self.halted = false;
        Ok(outcome)
    }
}
