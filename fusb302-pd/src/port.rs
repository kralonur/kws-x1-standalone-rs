//! The FUSB302 as the radio of the `pd-sink` engine.
//!
//! [`start`] takes the controller from its checked baseline to a listening sink.
//! [`drive`] owns it from then on, and [`Port`] is the engine's handle. Both run
//! side by side and share a [`Shared`], so that dropping `Port::receive` neither
//! interrupts a bus transfer nor loses a message.
mod cable;
mod drive;
mod plug;
mod start;
mod tap;

use core::cell::{Cell, RefCell};

use embassy_sync::{blocking_mutex::raw::NoopRawMutex, channel::Channel, signal::Signal};
use embassy_time::{Duration, Instant, Timer};
use fusb302_wire::arbitration::{REPLY_LIMIT_MS, is_response_to};
use pd_inspect::pd_cable_modes::Modes;
use pd_message::Header;
use pd_phy::{Phy, Received, RxError, SinkPhy, Sop, TxError, TxMode};

pub use cable::Cable;
pub use drive::drive;
pub use fusb302_driver::{Status, tx::GatedBus};
pub use start::{Error, START_MV, Setup, overhear, overheard, restore, send_hard_reset, start};

/// Message header and seven objects, the most without unchunked messages.
pub const MAX_MESSAGE: usize = 30;
/// Messages that wait for the engine. It reads each one before it answers, so
/// more than the few of a crossing exchange mean that it is stuck.
const INBOX: usize = 6;
/// VBUS below vSinkDisconnect at 5 V (USB Type-C Table 4-3), and the least that a
/// source at vSafe5V delivers through a cable, in mV.
const VBUS_GONE_MV: u32 = 3_670;
const VBUS_PRESENT_MV: u32 = 4_000;
/// How often to look at the last reading, well below tSinkDisconnect (40 ms).
const VBUS_CHECK_MS: u64 = 5;

/// What the caller knows about the board around the controller.
#[derive(Debug, Clone, Copy)]
pub struct Board {
    /// Register values the controller must have before the session, in
    /// `snapshot::REGISTERS` order, and that [`restore`] returns to.
    pub baseline: [u8; 11],
    pub measure: u8,
    /// MEASURE for a CC voltage between SinkTxNG and SinkTxOK, for the Rd in use:
    /// 42 mV for each step, one step for zero (DS Table 20).
    pub sink_tx_ok: u8,
    /// Nonstandard: permit SinkTxNG only after 100 ms of observed quiet.
    pub stale_sink_tx_ng: bool,
    pub inspection: Inspection,
}

/// How this board powers a cable plug for inspection, without a VCONN_Swap.
#[derive(Debug, Clone, Copy)]
pub struct Inspection {
    /// The only CC pin of the source (1 or 2) for which that works.
    pub pin: u8,
    /// SWITCHES0 with VCONN on the other pin.
    pub switches0: u8,
    /// Like [`Board::sink_tx_ok`], for the Rd that is left then.
    pub sink_tx_ok: u8,
}

/// Why the driver has given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Bus,
    /// Controller setup or recovery could not be verified.
    Unstable(&'static str),
    Stopped,
}

/// Something that happened on the wire, for the display and the log.
#[derive(Debug, Clone, Copy)]
pub enum Trace {
    Received(Message),
    /// Acknowledged this long after the engine asked for it.
    Sent(Header, Duration),
    Unacknowledged(Header),
    Withheld(Header, Cause),
    Recovered(&'static str),
}

/// Why a message was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The source did not permit it.
    Refused,
    /// The source's message was already there, or came before ours was on the wire.
    Busy,
    Overtaken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardReset {
    Sent,
    Received,
}

#[derive(Debug, Clone, Copy)]
pub struct Message {
    bytes: [u8; MAX_MESSAGE],
    len: usize,
}

impl Message {
    const EMPTY: Self = Self {
        bytes: [0; MAX_MESSAGE],
        len: 0,
    };

    fn new(bytes: &[u8]) -> Option<Self> {
        let mut message = Self::EMPTY;
        message.bytes.get_mut(..bytes.len())?.copy_from_slice(bytes);
        message.len = bytes.len();
        Some(message)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub fn header(&self) -> Header {
        Header::from_bytes([self.bytes[0], self.bytes[1]])
    }

    /// The data objects, or the data block of a single-chunk extended message
    /// (USB PD Table 6.57: Data Size in bits 8..0).
    pub fn body(&self) -> &[u8] {
        const EXTENDED: u8 = 1 << 7;
        const DATA_SIZE: u16 = 0x1ff;
        let data = self.bytes().get(2..).unwrap_or_default();
        if self.bytes[1] & EXTENDED == 0 {
            return data;
        }
        let Some((&extended, block)) = data.split_first_chunk() else {
            return &[];
        };
        let size = usize::from(u16::from_le_bytes(extended) & DATA_SIZE);
        &block[..size.min(block.len())]
    }
}

#[derive(Clone, Copy)]
enum Order {
    Message(Message, TxMode),
    HardReset,
    Carrier,
}

type Sent = Result<Instant, TxError<Stop>>;
type Arrived = Result<(Message, Instant), RxError<Stop>>;

/// What [`drive`] and [`Port`] have in common.
pub struct Shared {
    inbox: Channel<NoopRawMutex, Arrived, INBOX>,
    order: Signal<NoopRawMutex, Order>,
    sent: Signal<NoopRawMutex, Sent>,
    inspect: Signal<NoopRawMutex, Option<u16>>,
    policy_changed: Signal<NoopRawMutex, ()>,
    cable: RefCell<Cable>,
    current: Cell<Message>,
    /// Latest start of an answer to `current`.
    answer_by: Cell<Instant>,
    vbus_mv: Cell<u32>,
    level: tap::Level,
    flags: Cell<[u8; 3]>,
    hard_reset: Cell<Option<HardReset>>,
    // Unlike the telemetry latch, cleared by whichever PHY call reports it.
    reset_queued: Cell<bool>,
    ended: Cell<Option<Stop>>,
    stop: Cell<bool>,
}

impl Shared {
    pub fn new(board: &Board) -> Self {
        Self {
            inbox: Channel::new(),
            order: Signal::new(),
            sent: Signal::new(),
            inspect: Signal::new(),
            policy_changed: Signal::new(),
            cable: RefCell::new(Cable::EMPTY),
            current: Cell::new(Message::EMPTY),
            answer_by: Cell::new(Instant::MAX),
            vbus_mv: Cell::new(0),
            level: tap::Level::new(board.sink_tx_ok, board.stale_sink_tx_ng),
            flags: Cell::new([0; 3]),
            hard_reset: Cell::new(None),
            reset_queued: Cell::new(false),
            ended: Cell::new(None),
            stop: Cell::new(false),
        }
    }

    /// Report the measured VBUS.
    pub fn set_vbus(&self, millivolts: u32) {
        self.vbus_mv.set(millivolts);
    }

    /// The message that the engine has read last.
    pub fn message(&self) -> Message {
        self.current.get()
    }

    /// Whether the engine has read everything that has arrived.
    pub fn is_quiet(&self) -> bool {
        self.inbox.is_empty()
    }

    /// Hard Reset Signaling that was on the wire. Nothing else counts after it.
    pub fn hard_reset(&self) -> Option<HardReset> {
        self.hard_reset.get()
    }

    /// Interrupt flags so far: INTERRUPTA, INTERRUPTB, INTERRUPT.
    pub fn flags(&self) -> [u8; 3] {
        self.flags.get()
    }

    /// Whether the last transmission only went out because SinkTxNG was stale.
    pub fn overridden(&self) -> bool {
        self.level.overridden.get()
    }

    /// Identify the cable, or read one mode of a known one. Only while the engine is
    /// idle on a fixed 5 V contract. [`Self::cable`] shows the progress.
    pub fn inspect(&self, mode: Option<u16>) {
        self.cable.borrow_mut().active = true;
        self.inspect.signal(mode);
    }

    /// Ask the engine's command waiter to recheck its state after a control
    /// request or cable completion. Multiple notifications may coalesce.
    pub fn wake_policy(&self) {
        self.policy_changed.signal(());
    }

    /// Single waiter, on the same executor as the driver and controls.
    pub async fn policy_changed(&self) {
        self.policy_changed.wait().await;
    }

    pub fn cable(&self) -> Cable {
        *self.cable.borrow()
    }

    /// Show a mode that is known already, or about to be read.
    pub fn show_mode(&self, mode: Modes) {
        self.cable.borrow_mut().modes.mode = mode;
    }

    /// Let [`drive`] return after the transfer in progress.
    pub fn stop(&self) {
        self.stop.set(true);
    }

    fn note_flags(&self, flags: [u8; 3]) {
        let mut all = self.flags.get();
        for (all, new) in all.iter_mut().zip(flags) {
            *all |= new;
        }
        self.flags.set(all);
    }
}

/// The policy engine's side.
pub struct Port<'a>(pub &'a Shared);

impl Port<'_> {
    fn check(&self) -> Result<(), Stop> {
        self.0.ended.get().map_or(Ok(()), Err)
    }

    async fn order(&mut self, order: Order) -> Sent {
        self.check().map_err(TxError::Phy)?;
        self.0.sent.reset();
        self.0.order.signal(order);
        self.0.sent.wait().await
    }
}

impl Phy for Port<'_> {
    type Error = Stop;

    async fn receive(&mut self, buf: &mut [u8]) -> Result<Received, RxError<Stop>> {
        if self.0.inbox.is_empty() {
            self.check().map_err(RxError::Phy)?;
        }
        let arrived = self.0.inbox.receive().await;
        self.0.reset_queued.set(false);
        let (message, acknowledged_at) = arrived?;
        self.0.current.set(message);
        self.0
            .answer_by
            .set(acknowledged_at + Duration::from_millis(REPLY_LIMIT_MS));
        buf[..message.len].copy_from_slice(message.bytes());
        Ok(Received {
            sop: Sop::Sop,
            len: message.len,
            acknowledged_at,
        })
    }

    async fn transmit(&mut self, sop: Sop, frame: &[u8], mode: TxMode) -> Sent {
        let (Sop::Sop, Some(message)) = (sop, Message::new(frame)) else {
            return Err(TxError::InvalidFrame);
        };
        let received = self.0.current.get().header();
        if mode != TxMode::Normal || !is_response_to(received.0, message.bytes()) {
            self.0.answer_by.set(Instant::MAX);
        }
        let result = self.order(Order::Message(message, mode)).await;
        self.0.answer_by.set(Instant::MAX);
        result
    }

    async fn transmit_hard_reset(&mut self) -> Result<(), TxError<Stop>> {
        self.order(Order::HardReset).await.map(|_| ())
    }

    async fn transmit_bist_carrier(&mut self) -> Result<(), TxError<Stop>> {
        self.order(Order::Carrier).await.map(|_| ())
    }
}

impl SinkPhy for Port<'_> {
    /// From the last poll, about a millisecond ago. The controller is asked again
    /// right before the message goes out.
    async fn sink_tx_ok(&mut self) -> Result<bool, Stop> {
        self.check()?;
        Ok(self.0.is_quiet() && self.0.level.permits())
    }

    async fn wait_for_vbus(&mut self, present: bool) -> Result<(), Stop> {
        loop {
            self.check()?;
            let vbus = self.0.vbus_mv.get();
            if present && vbus >= VBUS_PRESENT_MV || !present && vbus < VBUS_GONE_MV {
                return Ok(());
            }
            Timer::after_millis(VBUS_CHECK_MS).await;
        }
    }
}
