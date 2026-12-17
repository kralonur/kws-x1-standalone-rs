//! Readback-checked FUSB302 configuration writes; no board baseline defaults.
use crate::snapshot as pd;
use embedded_hal_async::i2c::I2c;
use fusb302_driver::{
    Address, Fusb302, Power,
    control::{Control1, Control3},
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
    Switches0(u8),
    Transmitter(Transmitter),
    Control3(Control3),
    Control1(Control1),
    Control1Flush,
}

impl Setting {
    pub(crate) fn register(self) -> Readable {
        match self {
            Self::Power(_) => Readable::Power,
            Self::Switches0(_) => Readable::Switches0,
            Self::Transmitter(_) => Readable::Switches1,
            Self::Control3(_) => Readable::Control3,
            Self::Control1(_) | Self::Control1Flush => Readable::Control1,
        }
    }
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
    let expected = match setting {
        Setting::Power(power) => {
            Fusb302::new(&mut *bus, Address::B)
                .set_power(power)
                .await
                .map_err(bus_error)?;
            power as u8
        }
        Setting::Control1(control) => {
            Fusb302::new(&mut *bus, Address::B)
                .set_control1(control)
                .await
                .map_err(bus_error)?;
            control.bits()
        }
        Setting::Transmitter(mode) => {
            // The session already checked the baseline and selected pin.
            // Keep GoodCRC SPECREV=01 independently of the packet revision.
            let value = mode.bits(GoodCrcRevision::Rev2);
            bus.write(pd::ADDRESS, &[address, value])
                .await
                .map_err(bus_error)?;
            value
        }
        Setting::Control3(control) => {
            Fusb302::new(&mut *bus, Address::B)
                .set_control3(control)
                .await
                .map_err(bus_error)?;
            control.bits()
        }
        // RX_FLUSH self-clears (DS Table 23). Unlike a preserving flush this
        // must also clear SOP'/SOP'' reception at the clean boundary.
        Setting::Control1Flush => {
            let control = Control1::default();
            Fusb302::new(&mut *bus, Address::B)
                .flush_rx_with_control1(control)
                .await
                .map_err(bus_error)?;
            control.bits()
        }
        Setting::Switches0(value) => {
            bus.write(pd::ADDRESS, &[address, value])
                .await
                .map_err(bus_error)?;
            value
        }
    };
    let actual = read(bus, register).await?;
    if actual != expected {
        return Err(Error::Verify {
            register: address,
            value: actual,
        });
    }
    Ok(())
}
