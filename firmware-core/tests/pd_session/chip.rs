//! The controller's registers (DS Tables 16-42) with a charger and a cable on CC1,
//! and the charger's side of the same wire for the `pd-source` engine.
use std::{
    cell::RefCell,
    collections::VecDeque,
    convert::Infallible,
    pin::pin,
    task::{Context, Poll, Waker},
};

use embassy_futures::yield_now;
use embassy_time::{Duration, Instant, Timer};
use embedded_hal_async::i2c::{ErrorType, I2c, Operation};
use fusb302_pd::port::{GatedBus, Status};
use pd_message::pdo::SourcePdo;
use pd_phy::{Phy, Received, Rp, RxError, Sop, SourcePhy, TxError, TxMode};

/// Virtual time in whole milliseconds, like the board's clock. Each transfer on the
/// bus lets the others run once.
struct Clock;

/// About 0.25 ms for one transfer at 400 kHz.
const POLLS_PER_MS: u32 = 4;

thread_local! {
    static NOW_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(1_000) };
}

impl embassy_time_driver::Driver for Clock {
    fn now(&self) -> u64 {
        NOW_MS.get() * embassy_time_driver::TICK_HZ / 1_000
    }

    /// [`simulate`] polls all the time.
    fn schedule_wake(&self, _: u64, _: &Waker) {}
}

embassy_time_driver::time_driver_impl!(static CLOCK: Clock = Clock);

pub fn simulate<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    let mut polls = 0;
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        polls += 1;
        if polls % POLLS_PER_MS == 0 {
            NOW_MS.set(NOW_MS.get() + 1);
        }
    }
}

const CRC: crc::Crc<u32> = crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC);
/// Air time of a message with its GoodCRC.
const AIR: Duration = Duration::from_millis(1);

const SWITCHES0: usize = 0x02;
const SWITCHES1: usize = 0x03;
const MEASURE: usize = 0x04;
const CONTROL1: usize = 0x07;
const CONTROL3: usize = 0x09;
const RESET: usize = 0x0c;
const FIFO: usize = 0x43;
const VCONN_CC2: u8 = 1 << 5;
/// POWERROLE, bit 8 of every GoodCRC: Cable Plug on SOP'.
const CABLE_PLUG: u8 = 1 << 7;
/// Message type with the number of objects and the extended bit.
const KIND: u16 = EXTENDED | 7 << 12 | 0x1f;
const EXTENDED: u16 = 1 << 15;
const SOFT_RESET: u16 = 13;

/// The first two of these also select SOP' and SOP'' in CONTROL1.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum To {
    Near,
    Far,
    Port,
}

impl To {
    fn token(self) -> u8 {
        match self {
            Self::Near => 0xc0,
            Self::Far => 0xa0,
            Self::Port => 0xe0,
        }
    }
}

pub struct Chip {
    registers: [u8; 0x44],
    /// INTERRUPTA, INTERRUPTB, INTERRUPT.
    pub events: [u8; 3],
    /// In passthrough the external endpoints set both STATUS0 levels.
    pub passive_cc: Option<[u8; 2]>,
    pub reset_during_recovery: bool,
    pub gate_delay_ms: u64,
    pub gate_fault: bool,
    /// The charger sends this right after the next flush of a recovery.
    pub after_flush: Option<Vec<u8>>,
    rx: VecDeque<u8>,
    pub rp: Rp,
    /// The charger never permits this port to start.
    pub strict: bool,
    pub vbus: u32,
    /// Identity VDOs of the e-marker.
    pub marker: Option<[u32; 4]>,
    marker_id: u16,
    marker_reply: Option<(Instant, Vec<u8>)>,
    talking: bool,
    /// Another message of the charger covers this many reads of the CC level.
    pub covered: usize,
    to_source: VecDeque<Option<(To, Vec<u8>, Instant)>>,
    /// The charger asks something before it answers Get_Source_Cap_Extended.
    pub interrupts: bool,
    /// How many of the charger's next GoodCRCs get lost.
    pub deaf: usize,
    /// What the port has sent: address and header.
    pub sent: Vec<(To, u16)>,
}

/// The registers with a value other than zero after a reset, as on the board.
const DEFAULTS: [(usize, u8); 9] = [
    (1, 0x91),
    (SWITCHES0, 3),
    (SWITCHES1, 0x20),
    (MEASURE, 0x31),
    (5, 0x60),
    (6, 0x24),
    (8, 2),
    (CONTROL3, 6),
    (0xb, 1),
];

impl Chip {
    pub fn new() -> Self {
        let mut chip = Self {
            registers: [0; 0x44],
            events: [0; 3],
            passive_cc: None,
            reset_during_recovery: false,
            gate_delay_ms: 0,
            gate_fault: false,
            after_flush: None,
            rx: VecDeque::new(),
            rp: Rp::TypeC,
            strict: false,
            vbus: 5_000,
            marker: None,
            marker_id: 0,
            marker_reply: None,
            talking: false,
            covered: 0,
            to_source: VecDeque::new(),
            interrupts: false,
            deaf: 0,
            sent: Vec::new(),
        };
        chip.reset();
        chip
    }

    fn reset(&mut self) {
        self.registers = [0; 0x44];
        for (register, value) in DEFAULTS {
            self.registers[register] = value;
        }
        self.rx.clear();
    }

    fn vconn(&self) -> bool {
        self.registers[SWITCHES0] & VCONN_CC2 != 0
    }

    fn push(&mut self, to: To, frame: &[u8]) {
        self.rx.push_back(to.token());
        self.rx.extend(frame);
        self.rx.extend(CRC.checksum(frame).to_le_bytes());
        self.events[2] |= 0x10;
    }

    /// A message for the port. Returns whether it was acknowledged, as a plug on SOP'.
    pub fn hear(&mut self, to: To, frame: &[u8]) -> bool {
        if to != To::Port && self.registers[CONTROL1] & 1 << to as u8 == 0 {
            return false;
        }
        self.push(to, frame);
        let acknowledged = self.registers[SWITCHES1] & 7 == 5;
        self.events[1] |= u8::from(acknowledged);
        let plug = self.registers[SWITCHES1] & CABLE_PLUG != 0;
        acknowledged && (to == To::Port || self.vconn() || plug)
    }

    /// The meter's Rd acts like 2.9 kOhm. While it powers the plug, about 5.9 kOhm
    /// are left.
    fn cc1_mv(&self) -> u32 {
        let microamps = match self.rp {
            Rp::SinkTxNg => 180,
            _ if self.strict => 180,
            _ => 330,
        };
        let ohms = if self.registers[SWITCHES0] & 1 != 0 {
            2_900
        } else {
            5_900
        };
        if self.registers[SWITCHES0] & 1 << 2 != 0 {
            microamps * ohms / 1_000
        } else {
            0
        }
    }

    fn read(&mut self, register: usize) -> u8 {
        match register {
            0x3e => std::mem::take(&mut self.events[0]),
            0x3f => std::mem::take(&mut self.events[1]),
            0x42 => std::mem::take(&mut self.events[2]),
            0x40 if let Some(cc) = self.passive_cc => match self.registers[SWITCHES0] {
                4 => cc[0],
                8 => cc[1],
                _ => 0,
            },
            0x40 => {
                let millivolts = self.cc1_mv();
                let level = match millivolts {
                    0..200 => 0,
                    200..660 => 1,
                    660..1_230 => 2,
                    _ => 3,
                };
                let covered = self.covered > 0;
                self.covered -= usize::from(covered);
                let threshold = 42 * (u32::from(self.registers[MEASURE] & 0x3f) + 1);
                level
                    | u8::from(millivolts > threshold) << 5
                    | u8::from(self.talking || covered) << 6
                    | u8::from(self.vbus > 4_000) << 7
            }
            0x41 => 0x08 | u8::from(self.rx.is_empty()) << 5,
            FIFO => self.rx.pop_front().expect("read past the end of the FIFO"),
            _ => self.registers[register],
        }
    }

    fn write(&mut self, register: usize, value: u8) {
        match register {
            RESET if value & 1 != 0 => self.reset(),
            RESET if std::mem::take(&mut self.reset_during_recovery) => self.events[0] |= 1,
            RESET => {}
            0x06 => self.registers[6] = value & 0x2e,
            CONTROL1 => {
                if value & 4 != 0 {
                    self.rx.clear();
                }
                self.registers[CONTROL1] = value & 0x73;
                if value & 4 != 0
                    && let Some(frame) = self.after_flush.take()
                {
                    self.hear(To::Port, &frame);
                }
            }
            CONTROL3 => {
                if value & 0x40 != 0 {
                    self.events[0] |= 8;
                    self.to_source.push_back(None);
                }
                self.registers[CONTROL3] = value & !0x40;
            }
            _ => self.registers[register] = value,
        }
    }

    /// DS Table 41: address, PACKSYM with the length, data, CRC, EOP, TXOFF, TXON.
    fn send(&mut self, tokens: &[u8]) {
        let to = match tokens[..4] {
            [0x12, 0x12, 0x12, 0x13] => To::Port,
            [0x12, 0x12, 0x1b, 0x1b] => To::Near,
            [0x12, 0x1b, 0x12, 0x1b] => To::Far,
            _ => panic!("unknown address {tokens:x?}"),
        };
        let len = usize::from(tokens[4] & 0x1f);
        let frame = &tokens[5..5 + len];
        assert_eq!(tokens[5 + len..], [0xff, 0x14, 0xfe, 0xa1]);
        assert_eq!(self.registers[SWITCHES1] & 1, 1, "wrong CC pin");
        if self.talking {
            self.events[2] |= 2;
            return;
        }
        let header = u16::from_le_bytes([frame[0], frame[1]]);
        self.sent.push((to, header));
        let plug = header & 1 << 8 != 0;
        let heard = match to {
            To::Port if self.deaf > 0 => {
                self.deaf -= 1;
                false
            }
            To::Port => true,
            // The charger does not acknowledge what only looks like its cable.
            To::Near if plug => true,
            To::Near => self.vconn() && self.marker.is_some(),
            To::Far => false,
        };
        if !heard {
            self.events[0] |= 0x10;
            return;
        }
        if to == To::Port || plug {
            self.to_source
                .push_back(Some((to, frame.to_vec(), Instant::now())));
        } else {
            self.ask_marker(header, frame);
        }
        let good_crc =
            1 | header & 0x0e00 | 1 << 8 | header & 0xc0 | u16::from(to == To::Port) << 5;
        self.push(to, &good_crc.to_le_bytes());
        self.events[0] |= 4;
    }

    /// A passive cable that only knows Discover Identity.
    fn ask_marker(&mut self, header: u16, frame: &[u8]) {
        const VENDOR_DEFINED: u16 = 15;
        let marker = self.marker.expect("no cable");
        let vdm = frame
            .get(2..6)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        let (kind, objects) = match (header & 0x1f, vdm & 0x1f) {
            (SOFT_RESET, _) => {
                self.marker_id = 0;
                (3, vec![])
            }
            (VENDOR_DEFINED, 1) => {
                let mut objects = vec![vdm | 1 << 6];
                objects.extend(marker);
                (VENDOR_DEFINED, objects)
            }
            (VENDOR_DEFINED, _) => (VENDOR_DEFINED, vec![vdm | 2 << 6]),
            _ => (16, vec![]),
        };
        let count = objects.len() as u16;
        let reply = kind | 2 << 6 | 1 << 8 | self.marker_id << 9 | count << 12;
        self.marker_id = (self.marker_id + 1) % 8;
        let mut bytes = reply.to_le_bytes().to_vec();
        bytes.extend(objects.iter().flat_map(|o| o.to_le_bytes()));
        self.marker_reply = Some((Instant::now() + Duration::from_millis(2), bytes));
    }

    fn access(&mut self, address: u8, operations: &mut [Operation<'_>]) {
        assert_eq!(address, 0x22);
        if self.passive_cc.is_some()
            && let [Operation::Write(bytes)] = operations
        {
            // Passive release/measure, receiver power and RX_FLUSH only.
            assert!(matches!(
                *bytes,
                [0x02, 0 | 4 | 8] | [0x0b, 7 | 9] | [0x07, 4]
            ));
        }
        if let Some((at, _)) = self.marker_reply
            && Instant::now() >= at
            && let Some((_, frame)) = self.marker_reply.take()
            && self.vconn()
        {
            self.hear(To::Near, &frame);
        }
        match operations {
            [Operation::Write([0x43, tokens @ ..])] => self.send(tokens),
            [Operation::Write([register, value])] => self.write(usize::from(*register), *value),
            [Operation::Write([register]), Operation::Read(bytes)] => {
                let register = usize::from(*register);
                for (i, byte) in bytes.iter_mut().enumerate() {
                    *byte = self.read(if register == FIFO { FIFO } else { register + i });
                }
            }
            _ => panic!("unexpected transfer"),
        }
    }
}

#[derive(Clone)]
pub struct Bus<'a>(pub &'a RefCell<Chip>);

impl ErrorType for Bus<'_> {
    type Error = Infallible;
}

impl I2c for Bus<'_> {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Infallible> {
        yield_now().await;
        self.0.borrow_mut().access(address, operations);
        Ok(())
    }
}

impl GatedBus for Bus<'_> {
    async fn gated_write(
        &mut self,
        address: u8,
        register: u8,
        allow: impl FnOnce(Status) -> bool,
        bytes: &[u8],
    ) -> Result<bool, Infallible> {
        yield_now().await;
        let delay = std::mem::take(&mut self.0.borrow_mut().gate_delay_ms);
        if delay != 0 {
            Timer::after_millis(delay).await;
        }
        let mut chip = self.0.borrow_mut();
        let register = usize::from(register);
        let (status0, status1) = (chip.read(register), chip.read(register + 1));
        let status1 = status1 | u8::from(std::mem::take(&mut chip.gate_fault)); // OCP
        let allowed = allow(Status { status0, status1 });
        if allowed {
            chip.access(address, &mut [Operation::Write(bytes)]);
        }
        Ok(allowed)
    }
}

/// The charger's radio.
pub struct Source<'a> {
    chip: &'a RefCell<Chip>,
    /// Messages that the engine does not know of.
    extra: u16,
}

const MESSAGE_ID: u16 = 7 << 9;

impl<'a> Source<'a> {
    pub fn new(chip: &'a RefCell<Chip>) -> Self {
        Self { chip, extra: 0 }
    }

    /// Give an own message the next MessageID.
    fn number(&self, header: u16) -> u16 {
        header & !MESSAGE_ID | header.wrapping_add(self.extra << 9) & MESSAGE_ID
    }

    pub async fn say(&mut self, to: To, frame: &[u8]) -> Result<Instant, TxError<Infallible>> {
        self.chip.borrow_mut().talking = true;
        Timer::after(AIR).await;
        let mut chip = self.chip.borrow_mut();
        chip.talking = false;
        if !chip.hear(to, frame) {
            return Err(TxError::NoGoodCrc);
        }
        Ok(Instant::now())
    }
}

impl Phy for Source<'_> {
    type Error = Infallible;
    const VCONN_SWAP: bool = true;

    async fn set_vconn(&mut self, _: bool) -> Result<(), TxError<Infallible>> {
        Ok(())
    }

    async fn receive(&mut self, buf: &mut [u8]) -> Result<Received, RxError<Infallible>> {
        loop {
            let next = self.chip.borrow_mut().to_source.pop_front();
            if let Some(next) = next {
                let (from, frame, acknowledged_at) = next.ok_or(RxError::HardReset)?;
                if u16::from_le_bytes([frame[0], frame[1]]) & KIND == SOFT_RESET {
                    self.extra = 0;
                }
                buf[..frame.len()].copy_from_slice(&frame);
                return Ok(Received {
                    sop: match from {
                        To::Port => Sop::Sop,
                        _ => Sop::SopPrime,
                    },
                    len: frame.len(),
                    acknowledged_at,
                });
            }
            Timer::after_millis(1).await;
        }
    }

    async fn transmit(
        &mut self,
        sop: Sop,
        frame: &[u8],
        _: TxMode,
    ) -> Result<Instant, TxError<Infallible>> {
        if !self.chip.borrow().to_source.is_empty() {
            return Err(TxError::Discarded);
        }
        if sop != Sop::Sop {
            return self.say(To::Near, frame).await;
        }
        let header = u16::from_le_bytes([frame[0], frame[1]]);
        if header & KIND == SOFT_RESET {
            self.extra = 0;
        }
        if header & (EXTENDED | 0x1f) == EXTENDED | 1 && self.chip.borrow().interrupts {
            // Get_Battery_Cap for battery 0, in between.
            let question = self.number(header & !0x701f | 3 | 1 << 12).to_le_bytes();
            let data = [question[0], question[1], 1, 0x80, 0, 0];
            self.say(To::Port, &data).await?;
            self.extra += 1;
        }
        let mut frame = frame.to_vec();
        frame[..2].copy_from_slice(&self.number(header).to_le_bytes());
        self.say(To::Port, &frame).await
    }

    async fn transmit_hard_reset(&mut self) -> Result<(), TxError<Infallible>> {
        self.extra = 0;
        let mut chip = self.chip.borrow_mut();
        chip.to_source.clear();
        chip.events[0] |= 1;
        Ok(())
    }
}

impl SourcePhy for Source<'_> {
    async fn set_rp(&mut self, rp: Rp) -> Result<(), Infallible> {
        self.chip.borrow_mut().rp = rp;
        Ok(())
    }
}

pub struct Supply<'a>(pub &'a RefCell<Chip>);

impl pd_source::Supply for Supply<'_> {
    type Error = Infallible;

    async fn vbus_on(&mut self) -> Result<(), Infallible> {
        Timer::after_millis(20).await;
        self.0.borrow_mut().vbus = 5_000;
        Ok(())
    }

    async fn vbus_off(&mut self) -> Result<(), Infallible> {
        Timer::after_millis(20).await;
        self.0.borrow_mut().vbus = 0;
        Ok(())
    }

    async fn transition(&mut self, request: &pd_source::Request) -> Result<(), Infallible> {
        // tPpsSrcTransSmall is 25 ms (USB PD Table 7.10).
        let programmable = matches!(request.pdo(), SourcePdo::Pps(_));
        Timer::after_millis(if programmable { 15 } else { 30 }).await;
        self.0.borrow_mut().vbus = request.voltage().0;
        Ok(())
    }
}
