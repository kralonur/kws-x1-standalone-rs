//! Reading the cable's e-marker without a VCONN_Swap, between two exchanges.
use embassy_time::{Duration, Instant, Timer};
use fusb302_driver::tx::GatedBus;
use fusb302_wire::{
    MAX_FRAME_BYTES, Sop as Wire,
    arbitration::Access,
    cable::{FIRST_PLUG, PARTNER, SECOND_PLUG},
    transport::{Error, Start, Tx},
};
use pd_inspect::{
    pd_cable::{CableReport, CableStatus},
    pd_cable_modes::{Discovery, Sync},
    pd_discovery::{self, Fault, Phase},
    pd_rx::Sop,
    pd_svids::Store,
};

use super::{
    Cause, Stop, Trace,
    drive::{Driver, Link},
    start::listening,
};
use crate::{
    config::{self, Setting, write_checked},
    header::{self, vdm},
    service::Packet,
};

/// tVCONNStable (USB Type-C Table 4-32), before the first message to the plug.
const VCONN_SETTLE: Duration = Duration::from_millis(50);
/// How long to wait for the source's permission. Longer than the time after which a
/// board may take a refusal for stale.
const PERMISSION: Duration = Duration::from_millis(150);
/// How long to wait for an answer, and for progress of a repeating list of SVIDs.
const ANSWER_MS: u64 = 51;
const PROGRESS_MS: u64 = 1_000;
/// VBUS during an inspection, in mV.
pub(super) const SAFE_MV: core::ops::RangeInclusive<u32> = 4_750..=5_500;

/// What is known about the cable.
#[derive(Debug, Clone, Copy)]
pub struct Cable {
    pub active: bool,
    pub vconn_on: bool,
    pub report: Option<CableReport>,
    pub modes: Discovery,
    /// How far the last inspection got: 10 VCONN, 11 to 25 requests with their
    /// answers in between, 27 finished, 28 VCONN off again.
    pub step: u8,
    pub queries: u8,
}

impl Cable {
    pub const EMPTY: Self = Self {
        active: false,
        vconn_on: false,
        report: None,
        modes: Discovery::EMPTY,
        step: 0,
        queries: 0,
    };
}

pub(super) enum Failure<E> {
    Link(Error<E>),
    Setup(config::Error<E>),
    NoGoodCrc,
    /// The source did not permit it, talked itself, or VBUS was not at 5 V.
    Interrupted,
    /// The plug does not answer like one, or the request makes no sense.
    Invalid,
    Stop(Stop),
}

impl<E> From<config::Error<E>> for Failure<E> {
    fn from(error: config::Error<E>) -> Self {
        Self::Setup(error)
    }
}

pub(super) struct Inspector<'d, 'a, B: GatedBus, W> {
    pub driver: &'d mut Driver<'a, B, W>,
    pub link: &'d mut Link<'a, B>,
    phase: Phase,
    receive_id: u8,
    modes: Discovery,
    report: Option<CableReport>,
    reply: Option<Packet>,
    /// The source has said something.
    interrupted: bool,
}

impl<'d, 'a, B: GatedBus + Clone, W: FnMut(Instant, Trace)> Inspector<'d, 'a, B, W> {
    pub fn new(driver: &'d mut Driver<'a, B, W>, link: &'d mut Link<'a, B>) -> Self {
        let modes = driver.shared.cable().modes;
        Self {
            driver,
            link,
            phase: Phase::Identity,
            receive_id: 0,
            modes,
            report: None,
            reply: None,
            interrupted: false,
        }
    }

    fn update(&self, change: impl FnOnce(&mut Cable)) {
        change(&mut self.driver.shared.cable.borrow_mut());
    }

    fn mark(&self, step: u8) {
        self.update(|cable| {
            cable.step = cable.step.max(step);
            cable.modes = self.modes;
        });
    }

    /// Only an error that the caller has to handle for the next exchange.
    pub async fn run(mut self, mode: Option<u16>) -> Result<(), Failure<B::Error>> {
        let inspection = self.driver.board.inspection;
        let previous = self.driver.shared.cable().report;
        let unanswered = |status| CableReport {
            status,
            objects: [0; 7],
            count: 0,
            revision: 0,
        };
        if self.driver.setup.pin as u8 != inspection.pin || self.driver.setup.plug.is_some() {
            self.modes.sync = Sync::NotSent;
            self.update(|cable| {
                cable.report = Some(unanswered(CableStatus::Timeout));
                cable.modes = self.modes;
                cable.active = false;
            });
            return Ok(());
        }
        if pd_discovery::begin(&mut self, mode, previous).is_err() {
            self.update(|cable| cable.active = false);
            return Ok(());
        }
        self.update(|cable| {
            cable.report = None;
            cable.step = 0;
            cable.queries = cable.queries.saturating_add(1);
        });
        self.mark(10);
        let result = self.powered(mode, previous).await;
        self.mark(27);
        let restored = self.restore().await;
        let report = match &result {
            Ok(report) => *report,
            Err(Failure::Interrupted) => {
                self.modes = Discovery::EMPTY;
                if let Some(store) = self.driver.store {
                    store.clear();
                }
                unanswered(CableStatus::Deferred)
            }
            Err(_) => self
                .report
                .unwrap_or_else(|| unanswered(CableStatus::Timeout)),
        };
        self.update(|cable| {
            cable.report = Some(report);
            cable.vconn_on = false;
            cable.active = false;
        });
        self.mark(28);
        restored?;
        match result {
            Err(error @ (Failure::Link(_) | Failure::Setup(_))) => Err(error),
            _ => Ok(()),
        }
    }

    async fn powered(
        &mut self,
        mode: Option<u16>,
        previous: Option<CableReport>,
    ) -> Result<CableReport, Failure<B::Error>> {
        let inspection = self.driver.board.inspection;
        self.check_vbus()?;
        let mut bus = self.driver.bus.clone();
        config::apply(
            &mut bus,
            &[
                Setting::Measure(inspection.sink_tx_ok),
                Setting::Switches0(inspection.switches0),
            ],
        )
        .await?;
        self.driver
            .shared
            .level
            .configure(inspection.sink_tx_ok, self.driver.board.stale_sink_tx_ng);
        self.update(|cable| cable.vconn_on = true);
        let until = Instant::now() + VCONN_SETTLE;
        while Instant::now() < until {
            Timer::after_millis(1).await;
            self.poll().await?;
        }
        write_checked(&mut bus, Setting::Control1(FIRST_PLUG)).await?;
        pd_discovery::inspect(self, mode, previous).await
    }

    async fn restore(&mut self) -> Result<(), config::Error<B::Error>> {
        let mut bus = self.driver.bus.clone();
        let settings = [
            Setting::Control1(PARTNER),
            Setting::Switches0(listening(self.driver.setup.pin)),
            Setting::Measure(self.driver.board.sink_tx_ok),
        ];
        config::apply(&mut bus, &settings).await?;
        self.driver.shared.level.configure(
            self.driver.board.sink_tx_ok,
            self.driver.board.stale_sink_tx_ng,
        );
        Ok(())
    }

    fn check_vbus(&self) -> Result<(), Failure<B::Error>> {
        if SAFE_MV.contains(&self.driver.shared.vbus_mv.get()) {
            Ok(())
        } else {
            Err(Failure::Interrupted)
        }
    }

    /// One look at the controller. The source's messages end the inspection, once
    /// nothing of ours is on the wire any more (USB PD section 7.3).
    async fn poll(&mut self) -> Result<Tx, Failure<B::Error>> {
        let mut buffer = [0; MAX_FRAME_BYTES];
        let mut at = Instant::now();
        let report = Driver::<B, W>::poll_wire(self.link, &mut buffer, &mut at)
            .await
            .map_err(Failure::Link)?;
        let tx = report.tx;
        let mut reply = 0;
        if let Some(frame) = &report.received {
            if frame.sop() == Wire::Partner {
                self.driver.arrived(frame, at).map_err(Failure::Link)?;
                self.interrupted = true;
            } else if frame.header() & header::POWER_ROLE != 0 {
                reply = frame.fifo_len();
            }
        }
        if reply > 0 {
            self.reply = Packet::new(&buffer[..reply]);
        }
        if tx != Tx::Waiting && self.interrupted {
            return Err(Failure::Interrupted);
        }
        Ok(tx)
    }
}

/// See [`Cable::step`]: the odd ones. The answer is the next even one.
fn step(bytes: &[u8], sop: Sop) -> u8 {
    const MANUFACTURER_INFO: u16 = header::EXTENDED | header::extended::GET_MANUFACTURER_INFO;
    let kind = u16::from_le_bytes([bytes[0], bytes[1]]) & header::KIND;
    let command = u32::from(bytes.get(2).copied().unwrap_or(0)) & vdm::COMMAND;
    match (sop, kind) {
        (Sop::Cable, header::control::SOFT_RESET) => 11,
        (Sop::Cable, header::data::VENDOR_DEFINED) => match command {
            vdm::DISCOVER_IDENTITY => 13,
            vdm::DISCOVER_SVIDS => 15,
            _ => 17,
        },
        (Sop::Cable, MANUFACTURER_INFO) => 19,
        (Sop::Cable, _) => 21,
        (_, header::control::SOFT_RESET) => 23,
        _ => 25,
    }
}

impl pd_discovery::Packet for Packet {
    fn frame(&self) -> pd_inspect::pd_rx::Frame<'_> {
        Packet::frame(self)
    }
}

impl<B: GatedBus + Clone, W: FnMut(Instant, Trace)> pd_discovery::Transport
    for Inspector<'_, '_, B, W>
{
    const RESPONSE_TIMEOUT_MS: u64 = ANSWER_MS;
    const SVID_NO_PROGRESS_TIMEOUT_MS: u64 = PROGRESS_MS;
    type Error = Failure<B::Error>;
    type Packet = Packet;

    fn fault(_: Fault) -> Self::Error {
        Failure::Invalid
    }

    fn is_tx_timeout(error: &Self::Error) -> bool {
        matches!(error, Failure::NoGoodCrc)
    }

    fn now_ms(&self) -> u64 {
        Instant::now().as_millis()
    }

    fn supports_second(&self) -> bool {
        true
    }

    async fn send(&mut self, bytes: &[u8], sop: Sop) -> Result<(), Self::Error> {
        let address = match sop {
            Sop::Cable => Wire::Cable,
            Sop::CableDoublePrime => Wire::CableDoublePrime,
            _ => return Err(Failure::Invalid),
        };
        let until = Instant::now() + PERMISSION;
        loop {
            self.check_vbus()?;
            let start = Driver::<B, W>::start_wire(
                self.link,
                address,
                bytes,
                Access::StartPd3Contract,
                self.driver.shared,
            )
            .await
            .map_err(Failure::Link)?;
            if start == Start::Submitted {
                break;
            }
            self.poll().await?;
            if Instant::now() >= until {
                let header = u16::from_le_bytes([bytes[0], bytes[1]]);
                self.driver
                    .log(Trace::Withheld(pd_message::Header(header), Cause::Refused));
                return Err(Failure::Interrupted);
            }
            Timer::after_millis(1).await;
        }
        self.reply = None;
        loop {
            match self.poll().await? {
                Tx::Waiting => embassy_futures::yield_now().await,
                Tx::Acknowledged { .. } => break,
                Tx::Idle | Tx::NotAcknowledged | Tx::Interrupted => {
                    return Err(Failure::NoGoodCrc);
                }
            }
        }
        self.mark(step(bytes, sop));
        Ok(())
    }

    async fn wait(&mut self, timeout_ms: u64) -> Result<Option<Packet>, Self::Error> {
        let until = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if let Some(reply) = self.reply.take() {
                let sent = self.driver.shared.cable().step;
                self.mark(sent + sent % 2);
                return Ok(Some(reply));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            Timer::after_millis(1).await;
            self.poll().await?;
        }
    }

    fn discovery(&mut self) -> &mut Discovery {
        &mut self.modes
    }

    fn store(&self) -> Option<&dyn Store> {
        self.driver.store
    }

    fn receive_id(&self) -> u8 {
        self.receive_id
    }

    fn set_receive_id(&mut self, id: u8) {
        self.receive_id = id;
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
    }

    /// The transport takes them from any address.
    fn allow_extended(&mut self, _: bool) {}

    fn set_report(&mut self, report: Option<CableReport>) {
        self.report = report;
    }

    async fn recheck_power(&mut self) -> Result<(), Self::Error> {
        self.check_vbus()
    }

    async fn select_second(&mut self) -> Result<(), Self::Error> {
        let mut bus = self.driver.bus.clone();
        Ok(write_checked(&mut bus, Setting::Control1(SECOND_PLUG)).await?)
    }
}
