//! Passthrough after a power-up: release the PD controller's power-on Rd at
//! reset, before RAM initialization and clock setup (`__pre_init`). With a
//! device's own Rd on the same CC the pair can read as Ra, and a strict
//! charger may remove VBUS within its short detach debounce, so the release
//! cannot wait for the rest of startup. `release_early` then finds SWITCHES0
//! already 0x00 and the PD task checks every register as before.
//!
//! It runs before `.data`/`.bss` exist, so it touches no static: only MMIO,
//! the stack and constants. I2C3's pins (PB15 SCL, PB14 SDA) are driven as
//! open drain by switching their output enable over a low output latch,
//! relying on the bus's external pull-ups. It writes the FUSB302B only after a
//! power-up, with the slider in passthrough (PC13 high), without the log
//! chord (Left+Right held), on an idle bus, after reading DEVICE_ID 0x91 and
//! SWITCHES0 0x03; any NACK or other value leaves the chip alone.

const GPIO: usize = 0x4005_3800;
const PIDR: usize = 0x00;
const POER: usize = 0x06;
const PORR: usize = 0x0a;
const PORT_STRIDE: usize = 0x10;
const PCR_BASE: usize = 0x400;
const PCR_PORT_STRIDE: usize = 0x40;
const PCR_PIN_STRIDE: usize = 4;
const PFSR_OFFSET: usize = 2;
const PWPR: usize = 0x3fc;
const PWPR_LOCK: u16 = 0xa500;
const PWPR_UNLOCK: u16 = PWPR_LOCK | 1;
/// PCR: PUU, the internal pull-up.
const PCR_PUU: u16 = 1 << 6;

const PORT_B: usize = 1;
const PORT_C: usize = 2;
const SDA: u16 = 1 << 14;
const SCL: u16 = 1 << 15;
const LEFT: u16 = 1 << 2; // PB2
const RIGHT: u16 = 1 << 10; // PB10
const SLIDER: u16 = 1 << 13; // PC13

/// RMU RSTF0 and the flags of a reset that kept power (`RESET_WITHOUT_POWER_LOSS`).
const RSTF0: usize = 0x4005_40c0;
const RESET_WITHOUT_POWER_LOSS: u16 = 0x3ffc;
/// CMU CKSWR: system clock source, 5 = MPLL (up to 200 MHz); otherwise an
/// RC oscillator of at most 20 MHz.
const CKSWR: usize = 0x4005_4026;
const CKSW_MPLL: u8 = 5;

const ADDRESS: u8 = 0x22 << 1;
const DEVICE_ID: u8 = 0x01;
const SWITCHES0: u8 = 0x02;
const EXPECTED: [u8; 2] = [0x91, 0x03];

#[inline(always)]
fn read16(address: usize) -> u16 {
    // SAFETY: documented, halfword-aligned GPIO/RMU registers.
    unsafe { (address as *const u16).read_volatile() }
}
#[inline(always)]
fn write16(address: usize, value: u16) {
    // SAFETY: documented, halfword-aligned GPIO registers.
    unsafe { (address as *mut u16).write_volatile(value) }
}
fn pins(port: usize) -> u16 {
    read16(GPIO + port * PORT_STRIDE + PIDR)
}
fn pcr(port: usize, pin: usize) -> usize {
    GPIO + PCR_BASE + port * PCR_PORT_STRIDE + pin * PCR_PIN_STRIDE
}

struct Bus {
    /// Cycles per quarter bit: about 400 kHz at the top of the clock range.
    quarter: u32,
}
impl Bus {
    fn wait(&self) {
        cortex_m::asm::delay(self.quarter);
    }
    /// Drive low (`true`) or release (`false`) the pins in `mask`.
    fn drive(&self, mask: u16, low: bool) {
        let address = GPIO + PORT_B * PORT_STRIDE + POER;
        let enabled = read16(address);
        write16(address, if low { enabled | mask } else { enabled & !mask });
        self.wait();
    }
    fn sda(&self) -> bool {
        pins(PORT_B) & SDA != 0
    }
    /// Release SCL; false if it did not rise (the FUSB302B never stretches).
    fn clock_high(&self) -> bool {
        self.drive(SCL, false);
        pins(PORT_B) & SCL != 0
    }
    fn start(&self) -> bool {
        self.drive(SDA, false);
        if !self.clock_high() {
            return false;
        }
        self.drive(SDA, true);
        self.drive(SCL, true);
        true
    }
    fn stop(&self) {
        self.drive(SDA, true);
        let _ = self.clock_high();
        self.drive(SDA, false);
    }
    /// Clock one bit out (`Some`) or in (`None`), returning SDA while SCL is high.
    fn bit(&self, out: Option<bool>) -> Option<bool> {
        self.drive(SDA, out == Some(false));
        if !self.clock_high() {
            return None;
        }
        let level = self.sda();
        self.drive(SCL, true);
        Some(level)
    }
    /// Send a byte; true on ACK.
    fn send(&self, byte: u8) -> bool {
        for i in (0..8).rev() {
            if self.bit(Some(byte & (1 << i) != 0)).is_none() {
                return false;
            }
        }
        self.bit(None) == Some(false)
    }
    /// Receive a byte, then ACK (`more`) or NACK it.
    fn receive(&self, more: bool) -> Option<u8> {
        let mut byte = 0;
        for _ in 0..8 {
            byte = (byte << 1) | u8::from(self.bit(None)?);
        }
        self.bit(Some(!more))?;
        Some(byte)
    }
    /// DEVICE_ID and SWITCHES0 in one auto-increment read.
    fn read_pair(&self) -> Option<[u8; 2]> {
        let ok = self.start()
            && self.send(ADDRESS)
            && self.send(DEVICE_ID)
            && self.start()
            && self.send(ADDRESS | 1);
        let pair = if ok {
            self.receive(true)
                .and_then(|id| self.receive(false).map(|switches| [id, switches]))
        } else {
            None
        };
        self.stop();
        pair
    }
    fn release(&self) {
        let _ = self.start() && self.send(ADDRESS) && self.send(SWITCHES0) && self.send(0x00);
        self.stop();
    }
}

/// cortex-m-rt calls this right after reset, before RAM initialization.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __pre_init() {
    if read16(RSTF0) & RESET_WITHOUT_POWER_LOSS != 0 {
        return;
    }
    // GPIO function, digital, pull-ups on the slider and the chord's buttons;
    // PB14/PB15 GPIO with the output latch low and the driver off.
    write16(GPIO + PWPR, PWPR_UNLOCK);
    for (port, pin, control) in [
        (PORT_C, 13, PCR_PUU),
        (PORT_B, 2, PCR_PUU),
        (PORT_B, 10, PCR_PUU),
        (PORT_B, 14, 0),
        (PORT_B, 15, 0),
    ] {
        write16(pcr(port, pin) + PFSR_OFFSET, 0);
        write16(pcr(port, pin), control);
    }
    write16(GPIO + PWPR, PWPR_LOCK);
    let enable = GPIO + PORT_B * PORT_STRIDE + POER;
    write16(enable, read16(enable) & !(SDA | SCL));
    write16(GPIO + PORT_B * PORT_STRIDE + PORR, SDA | SCL);
    // SAFETY: CKSWR is a documented byte register.
    let mpll = unsafe { (CKSWR as *const u8).read_volatile() } & 0x7 == CKSW_MPLL;
    let bus = Bus {
        quarter: if mpll { 125 } else { 13 },
    };
    // Let the pull-ups settle.
    cortex_m::asm::delay(if mpll { 20_000 } else { 2_000 });
    let buttons = pins(PORT_B);
    if pins(PORT_C) & SLIDER == 0
        || buttons & (LEFT | RIGHT) == 0
        || buttons & (SDA | SCL) != SDA | SCL
    {
        return;
    }
    if bus.read_pair() == Some(EXPECTED) {
        bus.release();
    }
}
