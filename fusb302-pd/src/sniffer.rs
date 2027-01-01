//! Receive-only passthrough sniffer (`docs/SAFETY.md`). Starts only from the
//! verified passive release (SWITCHES0=00, `pd_cc::Passive`).
//!
//! Write allowlist: POWER 07/09, SWITCHES0 04/08 (measure CC1/CC2; no Rd, Rp or
//! VCONN), one CONTROL1 RX_FLUSH. SWITCHES1 (AUTO_CRC, TXCC), CONTROL0
//! (TX_START), CONTROL2 (TOGGLE), CONTROL3 (Hard Reset), RESET, MEASURE, the masks
//! and the FIFO are never written, so the tester never transmits or acknowledges
//! (no GoodCRC). Errors/cancellation halt without retry or cleanup writes.
use crate::pd_sniff;
use crate::register::{self, interrupt, interrupta, interruptb, status1, switches0};
use crate::{config as pd_cc, service as pd_service, snapshot as pd};
use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use fusb302_driver::{Power, Sop, register::Readable};
use pd_cc::Setting;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Stopped,
    /// Startup STATUS0 samples, CC1 then CC2; no safe listening candidate.
    Orientation([u8; 2]),
    /// Receiver off before routing: not RX/TX empty, or full/fault bits set.
    Boundary {
        status: u8,
    },
    Config(pd_cc::Error<E>),
    /// Periodic read-only check found a configuration byte changed.
    Drift {
        register: u8,
        value: u8,
    },
    Rx(pd_service::Error<E>),
}

/// Configuration while listening: passive values plus measure/receiver power.
pub const fn listening(baseline: [u8; 11], cc: u8) -> [u8; 11] {
    let mut values = baseline;
    // Indices follow `snapshot::REGISTERS`: 1 is SWITCHES0, 7 is POWER.
    values[1] = if cc == 1 {
        switches0::MEAS_CC1
    } else {
        switches0::MEAS_CC2
    };
    values[7] = Power::Measure as u8;
    values
}

/// One sniffer per boot: `start` consumes it, so it cannot be started twice.
pub struct Sniffer {
    baseline: [u8; 11],
    measure: u8,
}

/// Why `start` failed, with what it observed before failing.
#[derive(Debug, PartialEq, Eq)]
pub struct StartFailure<E> {
    pub error: Error<E>,
    /// A write was attempted and the full listening configuration is not verified.
    pub unverified: bool,
    pub cc_status: Option<[u8; 2]>,
    /// Read-clear flags acknowledged during start, OR-latched.
    pub flags: [u8; 3],
}

/// What `start` has observed so far, kept whether or not it succeeds.
#[derive(Default)]
struct Evidence {
    unverified: bool,
    cc_status: Option<[u8; 2]>,
    acknowledged: [u8; 3],
}

async fn read<B: I2c>(bus: &mut B, reg: Readable) -> Result<u8, Error<B::Error>> {
    pd_cc::read(bus, reg).await.map_err(Error::Config)
}

/// The first snapshot register that differs from `expected`, with its value.
async fn mismatch<B: I2c>(
    bus: &mut B,
    expected: [u8; 11],
) -> Result<Option<(u8, u8)>, Error<B::Error>> {
    let snapshot = pd::snapshot(bus).await.map_err(|f| {
        Error::Config(pd_cc::Error::Bus {
            register: f.register,
            source: f.source,
        })
    })?;
    Ok(expected
        .iter()
        .zip(snapshot.values)
        .zip(pd::REGISTERS)
        .find(|((expected, value), _)| *expected != value)
        .map(|((_, value), register)| (register, value)))
}

impl Sniffer {
    pub const fn once(baseline: [u8; 11], measure: u8) -> Self {
        Self { baseline, measure }
    }
    /// Orientation, clean FIFO boundary, then listen on one CC at a time.
    /// `released` is the verified post-release snapshot.
    pub async fn start<B: I2c, D: DelayNs>(
        self,
        bus: &mut B,
        delay: &mut D,
        released: pd::Snapshot,
    ) -> Result<ActiveSniffer, StartFailure<B::Error>> {
        let mut evidence = Evidence::default();
        self.listen(&mut evidence, bus, delay, released)
            .await
            .map_err(|error| StartFailure {
                error,
                unverified: evidence.unverified,
                cc_status: evidence.cc_status,
                flags: evidence.acknowledged,
            })
    }
    async fn listen<B: I2c, D: DelayNs>(
        &self,
        evidence: &mut Evidence,
        bus: &mut B,
        delay: &mut D,
        released: pd::Snapshot,
    ) -> Result<ActiveSniffer, Error<B::Error>> {
        for (i, expected) in self.baseline.into_iter().enumerate() {
            if released.values[i] != expected {
                return Err(Error::Config(pd_cc::Error::Baseline {
                    register: pd::REGISTERS[i],
                    value: released.values[i],
                }));
            }
        }
        let measure = read(bus, Readable::Measure).await?;
        if measure != self.measure {
            return Err(Error::Config(pd_cc::Error::Baseline {
                register: register::MEASURE,
                value: measure,
            }));
        }
        evidence.unverified = true; // before the first write, even if NACKed/cancelled
        let cc = pd_cc::sample_cc(bus, delay, 0)
            .await
            .map_err(Error::Config)?;
        evidence.cc_status = Some(cc);
        let (pin, searching) = match pd_sniff::orientation(cc) {
            Some(pin) => (pin, false),
            // Both quiet pins look like Rp. Start where sample_cc finished,
            // but don't report a pin or current until a packet proves it.
            None if cc.iter().all(|&s| pd_sniff::rp(s).is_some()) => (2, true),
            None => return Err(Error::Orientation(cc)),
        };
        route(bus, self.baseline, pin, &mut evidence.acknowledged, true).await?;
        Ok(ActiveSniffer {
            receiver: pd_service::Receiver::for_sniffer(),
            acknowledged: evidence.acknowledged,
            cc_status: cc,
            pin,
            searching,
            baseline: self.baseline,
            stopped: false,
        })
    }
}

/// Change the measurement route with the receiver off. Only startup flushes:
/// a late frame at a subsequent boundary must never be discarded or attributed
/// to the next pin. Check both FIFOs and all read-clear flags before switching.
async fn route<B: I2c>(
    bus: &mut B,
    baseline: [u8; 11],
    selected: u8,
    acknowledged: &mut [u8; 3],
    initial: bool,
) -> Result<(), Error<B::Error>> {
    pd_cc::write_checked(bus, Setting::Power(Power::WakeAndOscillator))
        .await
        .map_err(Error::Config)?;
    if initial {
        pd_cc::write_checked(bus, Setting::Control1Flush)
            .await
            .map_err(Error::Config)?;
    }
    let status = read(bus, Readable::Status1).await?;
    if status & status1::FIFOS_AND_FAULTS != status1::IDLE {
        return Err(Error::Boundary { status });
    }
    for (i, register) in register::INTERRUPTS.into_iter().enumerate() {
        acknowledged[i] |= pd_cc::take_interrupt(bus, register)
            .await
            .map_err(Error::Config)?;
    }
    if acknowledged[0] & interrupta::I_HARDRST != 0 {
        return Err(Error::Rx(pd_service::Error::HardReset));
    }
    if acknowledged[0] & interrupta::I_OCP_TEMP != 0 {
        return Err(Error::Rx(pd_service::Error::PhyFault));
    }
    if acknowledged[0] & interrupta::TX_OR_TOGGLE != 0
        || acknowledged[1] & interruptb::I_GCRCSENT != 0
        || acknowledged[2] & interrupt::I_COLLISION != 0
    {
        return Err(Error::Rx(pd_service::Error::UnexpectedTransmission));
    }
    let pin = if selected == 1 {
        switches0::MEAS_CC1
    } else {
        switches0::MEAS_CC2
    };
    pd_cc::apply(
        bus,
        &[Setting::Switches0(pin), Setting::Power(Power::Measure)],
    )
    .await
    .map_err(Error::Config)?;
    if let Some((register, value)) = mismatch(bus, listening(baseline, selected)).await? {
        return Err(Error::Config(pd_cc::Error::Verify { register, value }));
    }
    Ok(())
}

/// A started sniffer. Errors or cancellation stop it for good.
pub struct ActiveSniffer {
    receiver: pd_service::Receiver,
    acknowledged: [u8; 3],
    cc_status: [u8; 2],
    pin: u8,
    searching: bool,
    baseline: [u8; 11],
    stopped: bool,
}
impl ActiveSniffer {
    /// Confirmed CC only. During a search neither the route nor its Rp is evidence.
    pub fn selected(&self) -> Option<u8> {
        (!self.searching).then_some(self.pin)
    }
    pub fn cc_status(&self) -> [u8; 2] {
        self.cc_status
    }
    /// Read-clear flags observed so far, OR-latched (not event counts).
    pub fn flags(&mut self) -> [u8; 3] {
        for (known, received) in self
            .acknowledged
            .iter_mut()
            .zip(self.receiver.take_acknowledged())
        {
            *known |= received;
        }
        self.acknowledged
    }
    /// One receive poll and a STATUS0 sample. During a search the caller can
    /// request the other pin at the end of a listening window. Verify before
    /// polling so a packet arriving during the check wins over the switch.
    pub async fn poll<B: I2c>(
        &mut self,
        bus: &mut B,
        try_other_cc: bool,
    ) -> Result<(pd_service::Outcome, u8), Error<B::Error>> {
        if self.stopped {
            return Err(Error::Stopped);
        }
        if self.searching && try_other_cc {
            self.check(bus).await?;
        }
        self.stopped = true; // persistent halt if this future is cancelled
        let result = self.receiver.poll(bus).await;
        self.flags(); // account observed flags even if a later operation failed
        let outcome = result.map_err(Error::Rx)?;
        let status0 = read(bus, Readable::Status0).await?;
        if self.searching {
            match &outcome {
                // The receiver has checked framing and CRC. Keep this first
                // partner packet for the normal decoder and log.
                pd_service::Outcome::Packet(packet)
                    if Sop::from_token(packet.bytes()[0]) == Some(Sop::Partner) =>
                {
                    self.searching = false;
                }
                pd_service::Outcome::Idle if try_other_cc && pd_sniff::quiet(status0) => {
                    let next = if self.pin == 1 { 2 } else { 1 };
                    route(bus, self.baseline, next, &mut self.acknowledged, false).await?;
                    self.pin = next;
                }
                _ => {}
            }
        }
        self.stopped = false;
        Ok((outcome, status0))
    }
    /// One read-only STATUS1 sample: whether a full [`Self::poll`] is needed
    /// now, because a message is arriving or a FIFO or fault bit is set. The
    /// read-clear interrupt flags stay latched in the PHY until that poll.
    pub async fn pending<B: I2c>(&mut self, bus: &mut B) -> Result<bool, Error<B::Error>> {
        if self.stopped {
            return Err(Error::Stopped);
        }
        self.stopped = true;
        let status = read(bus, Readable::Status1).await?;
        self.stopped = false;
        Ok(status & status1::FIFOS_AND_FAULTS != status1::IDLE)
    }
    /// Read-only re-check of the 11 configuration bytes against the listening set.
    pub async fn check<B: I2c>(&mut self, bus: &mut B) -> Result<(), Error<B::Error>> {
        if self.stopped {
            return Err(Error::Stopped);
        }
        self.stopped = true;
        if let Some((register, value)) = mismatch(bus, listening(self.baseline, self.pin)).await? {
            return Err(Error::Drift { register, value });
        }
        self.stopped = false;
        Ok(())
    }
}
