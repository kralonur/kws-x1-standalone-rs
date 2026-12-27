//! From the checked baseline to a listening sink, and back.
use embassy_time::{Duration, Instant, Timer};
use embedded_hal_async::i2c::I2c;
use fusb302_driver::{
    Address, Fusb302, Power, Reset,
    cc::Cc,
    control::Control3,
    register::{Interrupt, Readable, interrupta},
    tx::{DataRole, PowerRole, Transmitter},
};
use fusb302_wire::cable::FIRST_PLUG;

use super::{Board, tap::Tap};
use crate::{
    config::{self, Setting, apply, read, take_interrupt},
    register::{self, interrupt, interruptb, status0, status1, switches0},
    snapshot::{self, Snapshot},
    startup::Report,
};

/// VBUS at which a session may start: vSafe5V with some margin, in mV.
pub const START_MV: core::ops::RangeInclusive<u32> = 4_500..=5_500;
/// tHardResetComplete (USB PD Table 7.10): without I_HARDSENT by then, the
/// Hard Reset counts as sent (section 7.31.10.1).
const HARD_RESET_COMPLETE: Duration = Duration::from_millis(5);

#[derive(Debug)]
pub enum Error<E> {
    Config(config::Error<E>),
    /// No CC pin, or both of them without a hint which one the source talks on.
    Orientation,
    InputVoltage {
        mv: u32,
    },
    /// The FIFOs or fault flags were not clean.
    Boundary {
        status: u8,
    },
    /// Something was sent, or a reset arrived, before the session.
    Flags,
}

impl<E> From<config::Error<E>> for Error<E> {
    fn from(error: config::Error<E>) -> Self {
        Self::Config(error)
    }
}

/// What [`start`] has found out about the connection.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    /// The CC pin the source talks on.
    pub pin: Cc,
    /// Answer the source's Discover Identity as a cable plug with these objects.
    pub plug: Option<[u32; 4]>,
}

fn pin(report: &Report) -> Option<(Cc, bool)> {
    let [cc1, cc2] = report.status;
    if (cc1 | cc2) & status0::ACTIVITY != 0 {
        return None;
    }
    let traffic = report.listen.and_then(|listen| listen.traffic);
    match (
        cc1 & status0::BC_LVL != 0,
        cc2 & status0::BC_LVL != 0,
        traffic,
    ) {
        (true, false, _) => Some((Cc::Cc1, false)),
        (false, true, _) => Some((Cc::Cc2, false)),
        (true, true, Some(1)) => Some((Cc::Cc1, true)),
        (true, true, Some(2)) => Some((Cc::Cc2, true)),
        _ => None,
    }
}

/// Start to acknowledge the source's messages. Run [`super::drive`] and the engine
/// right after this: the source expects an answer to its next offer. `plug` is for a
/// port whose own plug sits in the source and thus replaces the cable.
///
/// Returns the first error together with whether a register had been written.
pub async fn start<B: I2c>(
    bus: B,
    board: &Board,
    report: &Report,
    vbus_mv: u32,
    plug: Option<[u32; 4]>,
) -> Result<Setup, (Error<B::Error>, bool)> {
    let bus = &mut Tap::plain(bus);
    let before = check(bus, board, report, vbus_mv).await;
    let (pin, both) = before.map_err(|error| (error, false))?;
    let setup = Setup {
        pin,
        plug: plug.filter(|_| both),
    };
    listen(bus, board, &setup)
        .await
        .map_err(|error| (error, true))?;
    Ok(setup)
}

async fn check<B: I2c>(
    bus: &mut B,
    board: &Board,
    report: &Report,
    vbus_mv: u32,
) -> Result<(Cc, bool), Error<B::Error>> {
    matches_baseline(&report.after, board, |register, value| {
        config::Error::Baseline { register, value }
    })?;
    let found = pin(report).ok_or(Error::Orientation)?;
    let measure = read(bus, Readable::Measure).await?;
    if measure != board.measure {
        return Err(Error::Config(config::Error::Baseline {
            register: register::MEASURE,
            value: measure,
        }));
    }
    if !START_MV.contains(&vbus_mv) {
        return Err(Error::InputVoltage { mv: vbus_mv });
    }
    Ok(found)
}

async fn listen<B: I2c>(bus: &mut B, board: &Board, setup: &Setup) -> Result<(), Error<B::Error>> {
    apply(
        bus,
        &[
            Setting::Power(Power::WakeAndOscillator),
            Setting::Control1Flush,
        ],
    )
    .await?;
    let status = read(bus, Readable::Status1).await?;
    if status & status1::FIFOS_AND_FAULTS != status1::IDLE {
        return Err(Error::Boundary { status });
    }
    let flags = take_flags(bus).await?;
    if flags[0] & !interrupta::I_TOGDONE != 0
        || flags[1] & interruptb::I_GCRCSENT != 0
        || flags[2] & interrupt::I_COLLISION != 0
    {
        return Err(Error::Flags);
    }
    // One bit fills bit 8 of every GoodCRC: Cable Plug on SOP′, which a source may
    // insist on, and Port Power Role on SOP, which it never verifies (USB PD Table 6.2).
    let power = match setup.plug {
        Some(_) => PowerRole::Source,
        None => PowerRole::Sink,
    };
    let route = [
        Setting::Measure(board.sink_tx_ok),
        Setting::Switches0(listening(setup.pin)),
        Setting::Transmitter(Transmitter::AutoGoodCrc {
            pin: setup.pin,
            power,
            data: DataRole::Ufp,
        }),
        Setting::Power(Power::All),
        Setting::Control1(FIRST_PLUG),
    ];
    apply(bus, &route[..4 + usize::from(setup.plug.is_some())]).await?;
    Ok(())
}

/// SWITCHES0 of a sink: Rd on both pins, the source's one measured.
pub(super) fn listening(pin: Cc) -> u8 {
    switches0::PDWN1 | switches0::PDWN2 | pin.measurement_bit()
}

async fn take_flags<B: I2c>(bus: &mut B) -> Result<[u8; 3], config::Error<B::Error>> {
    let mut flags = [0; 3];
    for (flags, register) in flags.iter_mut().zip(register::INTERRUPTS) {
        *flags = take_interrupt(bus, register).await?;
    }
    Ok(flags)
}

fn matches_baseline<E>(
    found: &Snapshot,
    board: &Board,
    error: impl Fn(u8, u8) -> config::Error<E>,
) -> Result<(), config::Error<E>> {
    for (index, &expected) in board.baseline.iter().enumerate() {
        if found.values[index] != expected {
            return Err(error(snapshot::REGISTERS[index], found.values[index]));
        }
    }
    Ok(())
}

/// End the session: a controller reset leads back to the power-on baseline, with
/// Rd on both pins. Nothing is acknowledged any more.
pub async fn restore<B: I2c>(bus: B, board: &Board) -> Result<Snapshot, config::Error<B::Error>> {
    let bus = &mut Tap::plain(bus);
    Fusb302::new(&mut *bus, Address::B)
        .reset(Reset::Device)
        .await
        .map_err(|source| config::Error::Bus {
            register: register::RESET,
            source,
        })?;
    let after = snapshot::snapshot(bus)
        .await
        .map_err(|failure| config::Error::Bus {
            register: failure.register,
            source: failure.source,
        })?;
    let error = |register, value| config::Error::Verify { register, value };
    matches_baseline(&after, board, error)?;
    let measure = read(bus, Readable::Measure).await?;
    if measure != board.measure {
        return Err(error(register::MEASURE, measure));
    }
    Ok(after)
}

/// After [`restore`], receive on the CC `pin` (1 or 2) without acknowledging anything.
pub async fn overhear<B: I2c>(bus: B, pin: Option<u8>) -> Result<(), config::Error<B::Error>> {
    let pin = if pin == Some(2) { Cc::Cc2 } else { Cc::Cc1 };
    let route = [
        Setting::Switches0(listening(pin)),
        Setting::Power(Power::All),
    ];
    apply(&mut Tap::plain(bus), &route).await
}

/// Whether the source has sent a valid message since [`overhear`]. It then has no
/// contract, or not for long: without one it keeps offering its capabilities, and in
/// one a message without GoodCRC leads to a Soft Reset and its own Hard Reset.
pub async fn overheard<B: I2c>(bus: B) -> bool {
    let flags = take_interrupt(&mut Tap::plain(bus), Interrupt::Main).await;
    matches!(flags, Ok(flags) if flags & interrupt::I_CRC_CHK != 0)
}

/// Hard Reset Signaling (USB PD section 7.1.3). Never waits for the source's
/// permission.
pub async fn send_hard_reset<B: I2c>(bus: B) -> Result<(), config::Error<B::Error>> {
    signal_hard_reset(&mut Tap::plain(bus)).await
}

pub(super) async fn signal_hard_reset<B: I2c>(bus: &mut B) -> Result<(), config::Error<B::Error>> {
    let control3 = Control3::from_bits(read(bus, Readable::Control3).await?);
    Fusb302::new(&mut *bus, Address::B)
        .send_hard_reset_with_control3(control3)
        .await
        .map_err(|source| config::Error::Bus {
            register: Readable::Control3 as u8,
            source,
        })?;
    let began = Instant::now();
    loop {
        let flags = take_interrupt(bus, Interrupt::A).await?;
        if flags & interrupta::I_HARDSENT != 0 || began.elapsed() >= HARD_RESET_COMPLETE {
            return Ok(());
        }
        Timer::after_millis(1).await;
    }
}
