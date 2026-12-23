//! Readback-checked FUSB302 configuration writes; no board baseline defaults.
use crate::snapshot as pd;
use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use fusb302_driver::{
    Address, Fusb302, Power,
    control::Control1,
    register::Readable,
    tx::{GoodCrcRevision, Transmitter},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Baseline { register: u8, value: u8 },
    Bus { register: u8, source: E },
    Verify { register: u8, value: u8 },
}

pub(crate) async fn read<B: I2c>(bus: &mut B, reg: Readable) -> Result<u8, Error<B::Error>> {
    Fusb302::new(bus, Address::B)
        .read_register(reg)
        .await
        .map_err(|source| Error::Bus {
            register: reg as u8,
            source,
        })
}

pub(crate) async fn take_interrupt<B: I2c>(
    bus: &mut B,
    reg: fusb302_driver::register::Interrupt,
) -> Result<u8, Error<B::Error>> {
    Fusb302::new(bus, Address::B)
        .take_interrupt(reg)
        .await
        .map_err(|source| Error::Bus {
            register: reg as u8,
            source,
        })
}

#[derive(Clone, Copy)]
pub(crate) enum Setting {
    Power(Power),
    /// The CC comparator's threshold (DS Table 20).
    Measure(u8),
    Switches0(u8),
    Transmitter(Transmitter),
    Control1(Control1),
    Control1Flush,
}

impl Setting {
    pub(crate) fn register(self) -> Readable {
        match self {
            Self::Power(_) => Readable::Power,
            Self::Measure(_) => Readable::Measure,
            Self::Switches0(_) => Readable::Switches0,
            Self::Transmitter(_) => Readable::Switches1,
            Self::Control1(_) | Self::Control1Flush => Readable::Control1,
        }
    }
}

/// Each write is checked before proceeding. No retry or cleanup on failure.
pub(crate) async fn apply<B: I2c>(
    bus: &mut B,
    settings: &[Setting],
) -> Result<(), Error<B::Error>> {
    for &setting in settings {
        write_checked(bus, setting).await?;
    }
    Ok(())
}

/// How often to look for a gap between the source's messages, 1 ms apart. A message
/// and its retries take less than 10 ms, and gaps in between are about 1 ms long.
const GAP_TRIES: usize = 20;

/// Measure CC1 then CC2, preserving the caller's passive or sink terminations.
/// A message in progress hides the level, so each is read in a gap if there is one.
pub(crate) async fn sample_cc<B: I2c, D: DelayNs>(
    bus: &mut B,
    delay: &mut D,
    terminations: u8,
) -> Result<[u8; 2], Error<B::Error>> {
    use crate::register::{status0, switches0};
    write_checked(bus, Setting::Power(Power::Measure)).await?;
    let mut cc = [0; 2];
    for (sample, pin) in cc
        .iter_mut()
        .zip([switches0::MEAS_CC1, switches0::MEAS_CC2])
    {
        write_checked(bus, Setting::Switches0(terminations | pin)).await?;
        delay.delay_ms(10).await; // nominal settling; comparator levels only
        for _ in 0..GAP_TRIES {
            *sample = read(bus, Readable::Status0).await?;
            if *sample & status0::ACTIVITY == 0 {
                break;
            }
            delay.delay_ms(1).await;
        }
    }
    Ok(cc)
}

pub(crate) async fn write_checked<B: I2c>(
    bus: &mut B,
    setting: Setting,
) -> Result<(), Error<B::Error>> {
    let register = setting.register();
    let address = register as u8;
    let bus_error = |source| Error::Bus {
        register: address,
        source,
    };
    // Encode first so all settings share a single asynchronous write/readback.
    let expected = match setting {
        Setting::Power(power) => power as u8,
        Setting::Control1(control) => control.bits(),
        // Keep GoodCRC SPECREV=01 independently of the packet revision.
        Setting::Transmitter(mode) => mode.bits(GoodCrcRevision::Rev2),
        Setting::Control1Flush => Control1::default().bits(),
        Setting::Measure(value) | Setting::Switches0(value) => value,
    };
    // RX_FLUSH self-clears (DS Table 23). Also clear SOP'/SOP'' reception.
    const RX_FLUSH: u8 = 1 << 2;
    let value = if matches!(setting, Setting::Control1Flush) {
        expected | RX_FLUSH
    } else {
        expected
    };
    bus.write(pd::ADDRESS, &[address, value])
        .await
        .map_err(bus_error)?;
    let actual = read(bus, register).await?;
    if actual != expected {
        return Err(Error::Verify {
            register: address,
            value: actual,
        });
    }
    Ok(())
}
