//! Serving the controller next to the engine.
use embassy_futures::{
    select::{Either, select},
    yield_now,
};
use embassy_time::{Duration, Instant, Timer};
use fusb302_driver::{
    Address, Fusb302,
    control::{Control1, Control3, Retries},
    register::{interrupta, status0, status1},
    tx::{GatedBus, Packet},
};
use fusb302_wire::{
    Frame, MAX_FRAME_BYTES, Sop,
    arbitration::{Access, LINE_BUSY_MS},
    cable::{FIRST_PLUG, PARTNER},
    read_nonempty,
    transport::{Error, Start, Transport, Tx},
};
use pd_inspect::pd_svids::Store;
use pd_phy::{RxError, TxError, TxMode};

use super::{
    Board, Cause, HardReset, Message, Order, Sent, Setup, Shared, Stop, Trace,
    cable::{Failure, Inspector},
    plug::Plug,
    start::signal_hard_reset,
    tap::Tap,
};
use crate::config::{self, Setting, write_checked};

/// How long an own message may wait for a free line.
const LINE_BUSY: Duration = Duration::from_millis(LINE_BUSY_MS);
/// Look often while an exchange goes on, and leave the bus alone otherwise. The
/// source waits at least 24 ms for an answer (USB PD Table 7.10).
const BUSY_POLL: Duration = Duration::from_millis(1);
const IDLE_POLL: Duration = Duration::from_millis(4);
const EXCHANGE: Duration = Duration::from_millis(30);
/// tBISTContMode, 30 to 60 ms (USB PD Table 7.10).
const BIST_CARRIER: Duration = Duration::from_millis(45);
/// nRetryCount for a plug's answer in PD 3.x (USB PD Table 7.12), and the longest
/// that all of its attempts take.
const PLUG_RETRIES: Retries = Retries::Two;
const PLUG_REPLY: Duration = Duration::from_millis(10);

pub(super) type Link<'a, B> = Transport<Tap<'a, B>>;

fn name<E>(error: &Error<E>) -> &'static str {
    match error {
        Error::Bus(_) => "I2C",
        Error::Frame(_) => "bad frame",
        Error::Encode(_) => "encode",
        Error::InvalidTx => "invalid TX",
        Error::Busy => "busy",
        Error::Halted => "halted",
        Error::HardReset => "hard reset",
        Error::Collision => "collision",
        Error::Fault => "fault or FIFO full",
        Error::UnexpectedTx => "unexpected TX event",
        Error::UnexpectedAck => "unexpected GoodCRC",
        Error::MissingReset => "missing Soft_Reset",
        Error::RetryConfiguration => "retry setup",
        Error::Timeout => "TX timeout",
        Error::NotQuiescent => "not quiet",
        Error::RecoveryIncomplete => "recovery",
        Error::UnexpectedRx => "unexpected RX",
    }
}

fn setup_failed<E>(error: &config::Error<E>) -> Stop {
    match error {
        config::Error::Bus { .. } => Stop::Bus,
        _ => Stop::Unstable("setup"),
    }
}

/// The transmission that the engine waits for.
struct Outgoing {
    message: Message,
    mode: TxMode,
    since: Instant,
    submitted: bool,
}

pub(super) struct Driver<'a, B, W> {
    pub shared: &'a Shared,
    pub board: &'a Board,
    /// Used between two polls of the link, never during one.
    pub bus: Tap<'a, B>,
    pub setup: Setup,
    pub store: Option<&'a dyn Store>,
    watch: W,
    outgoing: Option<Outgoing>,
    plug: Option<Plug>,
    /// The last sign of an exchange.
    active: Instant,
}

impl<'a, B: GatedBus + Clone, W: FnMut(Instant, Trace)> Driver<'a, B, W> {
    pub fn log(&mut self, trace: Trace) {
        (self.watch)(Instant::now(), trace);
    }

    fn finish(&mut self, result: Sent) {
        if let Some(out) = self.outgoing.take() {
            let header = out.message.header();
            self.log(match result {
                Ok(at) => Trace::Sent(header, at.saturating_duration_since(out.since)),
                Err(TxError::NoGoodCrc) => Trace::Unacknowledged(header),
                Err(TxError::Deferred) => Trace::Withheld(header, Cause::Refused),
                Err(_) if out.submitted => Trace::Withheld(header, Cause::Overtaken),
                Err(_) => Trace::Withheld(header, Cause::Busy),
            });
            self.shared.sent.signal(result);
        }
    }

    pub fn arrived(&mut self, frame: &Frame<'_>, at: Instant) -> Result<(), Error<B::Error>> {
        let mut message = Message::EMPTY;
        message.len = 2 + frame.data().len();
        // Without unchunked messages nothing is longer.
        let payload = message
            .bytes
            .get_mut(2..message.len)
            .ok_or(Error::UnexpectedRx)?;
        payload.copy_from_slice(frame.data());
        message.bytes[..2].copy_from_slice(&frame.header().to_le_bytes());
        self.active = at;
        self.log(Trace::Received(message));
        // Preserve the older frames. Recover the radio rather than declaring
        // the hardware dead because the policy task fell behind.
        self.shared
            .inbox
            .try_send(Ok((message, at)))
            .map_err(|_| Error::UnexpectedRx)
    }

    fn chip(&self) -> Fusb302<Tap<'a, B>> {
        Fusb302::new(self.bus.clone(), Address::B)
    }

    /// Share the exact wire path (including the gated write) between SOP and both plugs.
    pub(super) async fn start_wire(
        link: &mut Link<'a, B>,
        sop: Sop,
        bytes: &[u8],
        access: Access,
        shared: &Shared,
    ) -> Result<Start, Error<B::Error>> {
        // The board has a nonstandard Rd. Keep all wire line/fault gates, but
        // qualify PD3 starts by the board comparator instead of the 3 A band.
        let start = link
            .start_with_vbus(
                sop,
                bytes,
                Access::ResponseOrContinuation,
                || Instant::now().as_millis(),
                |status| {
                    let permitted = shared.level.observe(status);
                    let ready = if sop == Sop::Partner {
                        Instant::now() < shared.answer_by.get()
                    } else {
                        super::cable::SAFE_MV.contains(&shared.vbus_mv.get())
                    };
                    ready && (access != Access::StartPd3Contract || permitted)
                },
            )
            .await?;
        if start == Start::Submitted {
            shared
                .level
                .note_submission(access == Access::StartPd3Contract);
        }
        Ok(start)
    }

    pub(super) async fn poll_wire<'b>(
        link: &mut Link<'a, B>,
        buffer: &'b mut [u8; MAX_FRAME_BYTES],
    ) -> Result<(fusb302_wire::transport::Report<'b>, Instant), Error<B::Error>> {
        // Every successful poll samples the clock after IRQ observation, before RX.
        let mut at = Instant::MIN;
        let report = link
            .poll(buffer, || {
                at = Instant::now();
                at.as_millis()
            })
            .await?;
        Ok((report, at))
    }

    /// Hand the engine's message to the controller, unless something is in the way.
    async fn submit(&mut self, link: &mut Link<'a, B>) -> Result<(), Error<B::Error>> {
        let Some(out) = self.outgoing.as_mut().filter(|out| !out.submitted) else {
            return Ok(());
        };
        if Instant::now() >= self.shared.answer_by.get() {
            // Still poll once for a real displacement before giving up.
            return Ok(());
        }
        let access = match out.mode {
            TxMode::StartAms => Access::StartPd3Contract,
            TxMode::Normal => Access::ResponseOrContinuation,
        };
        let start =
            Self::start_wire(link, Sop::Partner, out.message.bytes(), access, self.shared).await?;
        out.submitted = start == Start::Submitted;
        Ok(())
    }

    /// One look at the controller. Returns whether there is more to do at once.
    async fn poll(&mut self, link: &mut Link<'a, B>) -> Result<bool, Error<B::Error>> {
        self.submit(link).await?;
        let mut buffer = [0; MAX_FRAME_BYTES];
        let (report, at) = Self::poll_wire(link, &mut buffer).await?;
        let mut received = false;
        let mut reply = None;
        if let Some(frame) = &report.received {
            if frame.sop() == Sop::Partner {
                received = true;
                self.arrived(frame, at)?;
            } else if let Some(plug) = &mut self.plug {
                self.active = at;
                reply = plug.answer(frame);
            }
        }
        match report.tx {
            Tx::Idle | Tx::Waiting => {}
            Tx::Acknowledged { at_ms } => self.finish(Ok(Instant::from_millis(at_ms))),
            // A plug Soft_Reset cannot satisfy the promise of a queued SOP.
            Tx::Interrupted if received => self.finish(Err(TxError::Discarded)),
            Tx::NotAcknowledged | Tx::Interrupted => self.finish(Err(TxError::NoGoodCrc)),
        }
        if let Some(out) = self.outgoing.as_ref().filter(|out| !out.submitted) {
            let expired = at >= out.since + LINE_BUSY || at >= self.shared.answer_by.get();
            if received {
                self.finish(Err(TxError::Discarded));
            } else if out.mode == TxMode::StartAms && (expired || !report.rx_pending) {
                self.finish(Err(TxError::Deferred));
            } else if expired {
                self.finish(Err(TxError::NoGoodCrc));
            }
        }
        let busy = report.rx_pending || self.outgoing.is_some();
        if let Some(reply) = reply.filter(|_| report.tx != Tx::Waiting) {
            self.speak_as_plug(&reply).await?;
        }
        Ok(busy)
    }

    /// The link only knows a port's messages, so follow this one here. Without a
    /// GoodCRC the source asks again.
    async fn speak_as_plug(&mut self, reply: &[u8]) -> Result<(), Error<B::Error>> {
        self.shared.level.forget();
        let packet = Packet::new(Sop::Cable, reply)?;
        let mut chip = self.chip();
        let settings = Control3 {
            auto_retry: true,
            retries: PLUG_RETRIES,
            ..Control3::default()
        };
        chip.set_control3(settings).await.map_err(Error::Bus)?;
        let until = Instant::now() + PLUG_REPLY;
        while !chip
            .submit_if(&packet, |status| {
                Instant::now() < until && Access::ResponseOrContinuation.line_ready(status)
            })
            .await
            .map_err(Error::Bus)?
        {
            if Instant::now() >= until {
                return Ok(());
            }
            Timer::after(BUSY_POLL).await;
        }
        self.shared.level.note_submission(false);
        const DONE: u8 = interrupta::I_TXSENT | interrupta::I_RETRYFAIL;
        let until = Instant::now() + PLUG_REPLY;
        let mut seen = 0;
        loop {
            let events = chip.take_interrupts().await.map_err(Error::Bus)?;
            self.shared.note_flags([events.a, events.b, events.main]);
            seen |= events.a;
            if seen & interrupta::I_HARDRST != 0 {
                return Err(Error::HardReset);
            }
            let late = Instant::now() >= until;
            if (seen & DONE != 0 || late) && self.drain(&mut chip).await? {
                if seen & interrupta::I_TXSENT != 0
                    && let Some(plug) = &mut self.plug
                {
                    plug.acknowledged();
                }
                return Ok(());
            }
            if late {
                return Err(Error::Timeout);
            }
            yield_now().await;
        }
    }

    /// Take the GoodCRC and what came after it from the FIFO. Returns whether that
    /// is all, with nothing on the line.
    async fn drain(&mut self, chip: &mut Fusb302<Tap<'a, B>>) -> Result<bool, Error<B::Error>> {
        const GOOD_CRC: u16 = crate::header::control::GOOD_CRC;
        loop {
            let status = chip.status().await.map_err(Error::Bus)?;
            if status.status0 & status0::ACTIVITY != 0 {
                return Ok(false);
            }
            if status.status1 & status1::RX_EMPTY != 0 {
                return Ok(true);
            }
            let mut buffer = [0; MAX_FRAME_BYTES];
            let frame = match read_nonempty(chip, &mut buffer).await {
                Ok(frame) => frame,
                Err(fusb302_wire::ReadError::Bus(error)) => return Err(Error::Bus(error)),
                Err(fusb302_wire::ReadError::Frame(error)) => return Err(Error::Frame(error)),
            };
            if frame.sop() == Sop::Partner && frame.header() & crate::header::KIND_COUNT != GOOD_CRC
            {
                self.arrived(&frame, Instant::now())?;
            }
        }
    }

    /// The alternating pattern for a compliance tester (USB PD section 5.4.1).
    async fn carrier(&mut self) -> Result<(), config::Error<B::Error>> {
        let mut bus = self.bus.clone();
        let filters = if self.plug.is_some() {
            FIRST_PLUG
        } else {
            PARTNER
        };
        let pattern = Control1 {
            bist_mode2: true,
            ..filters
        };
        write_checked(&mut bus, Setting::Control1(pattern)).await?;
        self.chip()
            .start_tx()
            .await
            .map_err(|source| config::Error::Bus {
                register: fusb302_driver::register::Readable::Control0 as u8,
                source,
            })?;
        Timer::after(BIST_CARRIER).await;
        write_checked(&mut bus, Setting::Control1(filters)).await
    }

    /// Returns whether the controller has to start over.
    async fn accept(&mut self, order: Order) -> Result<bool, Stop> {
        self.active = Instant::now();
        // A peer reset clears the queue, so its notification is always at
        // the front. Consume just that entry. Later SOP frames and latched
        // telemetry stay intact.
        if self.shared.reset_queued.replace(false) {
            let _ = self.shared.inbox.try_receive();
            self.shared.sent.signal(Err(TxError::HardReset));
            return Ok(false);
        }
        let done = match order {
            Order::Message(message, mode) => {
                self.outgoing = Some(Outgoing {
                    message,
                    mode,
                    since: self.active,
                    submitted: false,
                });
                // The engine has not seen the last message yet, which comes first
                // (USB PD section 7.3).
                if !self.shared.is_quiet() {
                    self.finish(Err(TxError::Discarded));
                }
                return Ok(false);
            }
            Order::HardReset => {
                self.shared.answer_by.set(Instant::MAX);
                // Known before it is on the wire: it may be, whatever happens next.
                self.shared.hard_reset.set(Some(HardReset::Sent));
                self.shared.inbox.clear();
                signal_hard_reset(&mut self.bus.clone()).await
            }
            Order::Carrier => self.carrier().await,
        };
        done.map_err(|error| setup_failed(&error))?;
        self.shared.sent.signal(Ok(Instant::now()));
        Ok(true)
    }

    /// Let the engine know, and forget what came before.
    fn hard_reset(&mut self) -> Result<(), Stop> {
        self.shared.answer_by.set(Instant::MAX);
        if self.shared.hard_reset().is_none() {
            self.shared.hard_reset.set(Some(HardReset::Received));
        }
        self.shared.inbox.clear();
        if self.outgoing.is_some() {
            self.finish(Err(TxError::HardReset));
            return Ok(());
        }
        self.shared.reset_queued.set(true);
        self.shared
            .inbox
            .try_send(Err(RxError::HardReset))
            .map_err(|_| Stop::Unstable("inbox full"))
    }

    async fn run(&mut self) -> Stop {
        let mut link = Transport::new(self.chip());
        loop {
            if self.shared.stop.get() && self.outgoing.is_none() {
                return Stop::Stopped;
            }
            let result = self.poll(&mut link).await;
            self.shared.note_flags(link.take_flags());
            let error = match result {
                Ok(true) => {
                    yield_now().await;
                    continue;
                }
                Ok(false) => match self.next(&mut link).await {
                    Ok(false) => continue,
                    Ok(true) => None,
                    Err(Failure::Link(error)) => Some(error),
                    Err(Failure::Setup(error)) => return setup_failed(&error),
                    Err(Failure::Stop(stop)) => return stop,
                    Err(_) => continue,
                },
                Err(error) => Some(error),
            };
            if matches!(error, Some(Error::Bus(_))) {
                return Stop::Bus;
            }
            self.shared.level.forget();
            let recovered = link.recover_attached().await;
            self.shared.note_flags(link.take_flags());
            let reset = match recovered {
                Ok(()) => false,
                Err(Error::HardReset) => true,
                Err(Error::Bus(_)) => return Stop::Bus,
                Err(failure) => return Stop::Unstable(name(&failure)),
            };
            if reset || matches!(error, Some(Error::HardReset)) {
                if let Err(stop) = self.hard_reset() {
                    return stop;
                }
                continue;
            }
            let Some(error) = error else { continue };
            // A bad peer packet cannot turn verified hardware into a fatal error.
            self.log(Trace::Recovered(name(&error)));
            // Only an AMS start that never reached the FIFO can retain its ID.
            let unsent = self
                .outgoing
                .as_ref()
                .is_some_and(|out| !out.submitted && out.mode == TxMode::StartAms);
            self.finish(Err(if unsent {
                TxError::Deferred
            } else {
                TxError::NoGoodCrc
            }));
        }
    }

    /// Between two exchanges: wait for the next order or look. Returns whether the
    /// controller has to start over.
    async fn next(&mut self, link: &mut Link<'a, B>) -> Result<bool, Failure<B::Error>> {
        if self.shared.is_quiet()
            && !self.shared.order.signaled()
            && let Some(mode) = self.shared.inspect.try_take()
        {
            let result = Inspector::new(self, link).run(mode).await;
            self.shared.note_flags(link.take_flags());
            self.shared.wake_policy();
            return result.map(|()| false);
        }
        // The interrupt pin would do as well, but the timer is needed anyway: an
        // event can hide behind an earlier one.
        let pause = if self.active.elapsed() < EXCHANGE {
            BUSY_POLL
        } else {
            IDLE_POLL
        };
        match select(self.shared.order.wait(), Timer::after(pause)).await {
            Either::First(order) => self.accept(order).await.map_err(Failure::Stop),
            Either::Second(()) => Ok(false),
        }
    }
}

/// Serve the controller after [`start`](super::start) until something fails or
/// [`Shared::stop`] is called. `store` keeps the cable's SVIDs, `watch` sees every
/// message.
pub async fn drive<'a, B: GatedBus + Clone>(
    shared: &'a Shared,
    board: &'a Board,
    setup: Setup,
    bus: B,
    store: Option<&'a dyn Store>,
    watch: impl FnMut(Instant, Trace),
) -> Stop {
    let mut driver = Driver {
        shared,
        board,
        bus: Tap {
            bus,
            level: Some(&shared.level),
        },
        setup,
        store,
        watch,
        outgoing: None,
        plug: setup.plug.map(Plug::new),
        active: Instant::now(),
    };
    let stop = driver.run().await;
    shared.ended.set(Some(stop));
    driver.finish(Err(TxError::Phy(stop)));
    // An order may be on its way, and somebody may be waiting for a message.
    shared.sent.signal(Err(TxError::Phy(stop)));
    let _ = shared.inbox.try_send(Err(RxError::Phy(stop)));
    stop
}
