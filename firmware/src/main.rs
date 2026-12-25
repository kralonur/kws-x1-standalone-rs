//! Async meter firmware with passive boot, receive-only passthrough and
//! explicitly selected fixed/PPS sink sessions.
//!
//! The application owns clock startup, pins, shared I2C3, display and tasks.
//! Portable PD policy and the controller PHY independently authorize traffic.
//! The vector table starts at the bootloader's application entry; SysTick
//! drives Embassy time. Bus faults latch closed rather than retrying.

#![no_std]
#![no_main]

mod bus;
mod clock_setup;
#[cfg(not(feature = "charging-logs"))]
mod csv_lite;
mod dm_sniff;
mod energy_store;
mod flash;
#[cfg(feature = "flash-probe")]
mod flash_probe;
mod ina226;
mod line_adc;
mod lis3dh;
#[cfg(feature = "charging-logs")]
mod logger;
const CHARGING_LOGS: bool = cfg!(feature = "charging-logs");
mod usb_bus;
mod usb_export;
// Both application variants use MSC only on export boot. The unpacker uses HID.
const USB_EP1_BULK: bool = true;
#[path = "panel.rs"]
mod panel;
mod pd;
mod pd_cc;
mod pd_spr_phy;
mod pd_task;
mod pd_trial;
mod protocol;
mod qc_drive;
mod reset_release;
mod single_wire_drive;

mod pd_service;
mod pd_sniff;
mod render;
mod ripple;
mod settings_store;
mod storage_diag;
mod tasks;
use meter_ui as ui;
mod upper;

use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_executor::{InterruptExecutor, Spawner};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;
use hc32f460_hal::gpio::{self, AlternateMode, AlternatePin, InputPin, Port};
// The `#[cortex_m_rt::interrupt]` expansion checks `interrupt::INT0xx`, and the
// PAC exposes the generated `Interrupt` enum through that path.
#[cfg(feature = "charging-logs")]
use bus::read_meter;
use bus::{BUS_LATCH, I2C3, write_meter, write_sensor};
use button_logic::Detail;
use embassy_time::Instant;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};
use firmware_core::buttons as button_logic;
use firmware_core::calibration::Mean;
use firmware_core::settings::{NextBoot, ScpFindings};
use hc32f460_pac::interrupt;
use panel::Orientation;
#[cfg(not(any(feature = "pd-boot-diagnostic", feature = "cable-log")))]
use panic_halt as _;
use render::Frame;

/// Return addresses the walk accepts: the application image after its initial
/// stack pointer word, up to the end of the flash tool's application erase
/// envelope.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
const RETURN_RANGE: core::ops::Range<u32> = firmware_core::APP_BASE + 4..0x44000;
/// BL encoding T1: first halfword 11110xxx_xxxxxxxx, second 11x1xxxx_xxxxxxxx
/// (Armv7-M ARM A7.7.18).
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
const BL_FIRST: (u16, u16) = (0xf800, 0xf000);
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
const BL_SECOND: (u16, u16) = (0xd000, 0xd000);
/// BLX (register) encoding T1: 01000111_1xxxx000 (Armv7-M ARM A7.7.19).
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
const BLX: (u16, u16) = (0xff87, 0x4780);

/// `pd-boot-diagnostic`: return addresses on the stack above `sp`, innermost
/// first: odd words inside the application image whose preceding instruction
/// is a BL or BLX. They map to functions with the image's ELF. The panic
/// message and location are not used, so their formatting code is not linked.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
fn return_addresses(mut sp: usize, out: &mut [u32]) {
    unsafe extern "C" {
        static _stack_start: u32;
    }
    let top = core::ptr::addr_of!(_stack_start) as usize;
    let half = |address: u32| unsafe { (address as *const u16).read_volatile() };
    let is = |address: u32, (mask, value): (u16, u16)| half(address) & mask == value;
    let mut n = 0;
    while sp + 4 <= top && n < out.len() {
        let value = unsafe { (sp as *const u32).read_volatile() };
        let ret = value & !1;
        if value & 1 == 1 && RETURN_RANGE.contains(&ret) {
            let bl = is(ret - 4, BL_FIRST) && is(ret - 2, BL_SECOND);
            let blx = is(ret - 2, BLX);
            if bl || blx {
                out[n] = ret;
                n += 1;
            }
        }
        sp += 4;
    }
}

/// `pd-boot-diagnostic`: record the call chain of a panic in the flash log,
/// then halt (as `panic-halt` does in normal builds).
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    let mut chain = [0; 5];
    return_addresses(cortex_m::register::msp::read() as usize, &mut chain);
    flash_log::fatal(flash_log::PANIC, chain);
    loop {
        cortex_m::asm::nop();
    }
}

/// Exception basic frame: eight words (Armv7-M ARM B1.5.6). An extended frame
/// with FP state is larger; the walk then also scans that state, where a word
/// is only reported if it passes the range and BL/BLX checks.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
const BASIC_FRAME_BYTES: usize = 8 * 4;

/// `pd-boot-diagnostic`: record the faulting PC, LR and the return addresses
/// above the exception frame, then halt.
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
#[cortex_m_rt::exception]
unsafe fn HardFault(frame: &cortex_m_rt::ExceptionFrame) -> ! {
    cortex_m::interrupt::disable();
    let mut chain = [frame.pc(), frame.lr(), 0, 0, 0];
    return_addresses(
        core::ptr::from_ref(frame) as usize + BASIC_FRAME_BYTES,
        &mut chain[2..],
    );
    flash_log::fatal(flash_log::FAULT, chain);
    loop {
        cortex_m::asm::nop();
    }
}

/// Heartbeat dot colours, alternating with each pulse.
const ALIVE_A: Rgb565 = Rgb565::WHITE;
const ALIVE_B: Rgb565 = Rgb565::new(8, 16, 8);
/// Heartbeat colour while the I2C3 latch is tripped.
const FAULT: Rgb565 = Rgb565::RED;

/// 240 x 135 RGB565 frame, memory byte order expected by `panel::flush`.
/// It lives alone in SRAM2 (`memory.x`): in SRAMH+SRAM1 it left the stack only
/// ~7.9 KiB, and the deepest PD paths overflowed into the timer queue just
/// below it (HardFault at PC 0 in a timer wake, `docs/SAFETY.md`).
/// Not zeroed by the runtime: `main` zeroes it before any task reads it.
// SAFETY: memory.x reserves SRAM2 for this frame; startup initializes it before use.
#[unsafe(link_section = ".sram2.framebuffer")]
static mut FRAMEBUFFER: core::mem::MaybeUninit<Frame> = core::mem::MaybeUninit::uninit();
/// Incremented by `pulse_task` every [`PULSE_MS`].
static PULSES: AtomicU32 = AtomicU32::new(0);
/// `button_task` sends the input state when it changes; the renderer and PD
/// trial read it.
static BUTTON_STATE: Watch<CriticalSectionRawMutex, button_logic::Input, 1> = Watch::new();
/// Last settings-save result, published by the input task for its status line.
static SETTINGS_SAVE: Watch<CriticalSectionRawMutex, settings_store::Status, 1> = Watch::new();
/// Non-blocking PD command bus: coalesces preview steps, reserves space for
/// Confirm/queries, and guarantees `PdCommand::Restart` delivery.
struct PdCommandBus {
    queue: embassy_sync::blocking_mutex::Mutex<
        CriticalSectionRawMutex,
        core::cell::RefCell<firmware_core::pd_commands::PdCommandQueue>,
    >,
    restart_wake: Signal<CriticalSectionRawMutex, ()>,
}

impl PdCommandBus {
    const fn new() -> Self {
        Self {
            queue: embassy_sync::blocking_mutex::Mutex::new(core::cell::RefCell::new(
                firmware_core::pd_commands::PdCommandQueue::new(),
            )),
            restart_wake: Signal::new(),
        }
    }

    fn send(&self, command: button_logic::PdCommand) -> bool {
        let accepted = self.queue.lock(|q| q.borrow_mut().push(command));
        if command == button_logic::PdCommand::Restart {
            self.restart_wake.signal(());
        }
        accepted
    }

    fn try_receive(&self) -> Option<button_logic::PdCommand> {
        self.queue.lock(|q| q.borrow_mut().pop())
    }

    fn clear_stale(&self) {
        self.queue.lock(|q| q.borrow_mut().clear_stale());
    }

    async fn wait_restart(&self) {
        loop {
            if self.queue.lock(|q| q.borrow_mut().take_restart()) {
                return;
            }
            self.restart_wake.wait().await;
        }
    }
}

/// PD requests from `button_task` (profile previews, confirmations, queries and
/// restart), applied by the PD session in order.
static PD_COMMANDS: PdCommandBus = PdCommandBus::new();
/// OK was held on the Cable page since boot, so a refused query can say why.
static CABLE_ASKED: AtomicBool = AtomicBool::new(false);
/// How the renderer laid out the shown detail list: `button_task` limits
/// scrolling to it and the PD trial reads the cable section in view.
static DETAIL_VIEW: Watch<CriticalSectionRawMutex, (Detail, ui::ListView), 1> = Watch::new();
// One bitmap, outside both observations and async futures.
static CABLE_SVIDS: embassy_sync::blocking_mutex::Mutex<
    embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
    core::cell::RefCell<firmware_core::pd_svids::Svids>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::RefCell::new(
    firmware_core::pd_svids::Svids::EMPTY,
));
struct CableSvidStore;
static CABLE_SVID_STORE: CableSvidStore = CableSvidStore;
impl firmware_core::pd_svids::Store for CableSvidStore {
    fn clear(&self) {
        CABLE_SVIDS.lock(|cell| cell.borrow_mut().clear());
    }
    fn response(&self, objects: &[u32]) -> Option<firmware_core::pd_svids::Progress> {
        CABLE_SVIDS.lock(|cell| cell.borrow_mut().response(objects))
    }
    fn at(&self, index: u16) -> Option<u16> {
        CABLE_SVIDS.lock(|cell| cell.borrow().at(index))
    }
    fn contains(&self, svid: u16) -> bool {
        CABLE_SVIDS.lock(|cell| cell.borrow().contains(svid))
    }
}
/// The longest panel refresh in the last full [`PEAK_WINDOW`], in nominal
/// timer milliseconds, not calibrated wall-clock measurements.
static FRAME_MS: AtomicU32 = AtomicU32::new(0);
/// The longest gap between two button polls in the last full [`PEAK_WINDOW`].
static BUTTON_GAP_MS: AtomicU32 = AtomicU32::new(0);
/// How long the System page's FRAME and BUTTON GAP peaks cover. A since-boot
/// peak kept a startup or settings-save stall on screen for the whole run,
/// and the last value alone hid a full redraw behind the next small one; two
/// seconds holds a short peak long enough to read. Chosen, not specified.
const PEAK_WINDOW: embassy_time::Duration = embassy_time::Duration::from_secs(2);

/// The largest sample of each [`PEAK_WINDOW`], published once it ends.
struct WindowPeak {
    published: &'static AtomicU32,
    end: Instant,
    peak: u32,
}

impl WindowPeak {
    fn new(published: &'static AtomicU32) -> Self {
        Self {
            published,
            end: Instant::now() + PEAK_WINDOW,
            peak: 0,
        }
    }

    /// Count `sample`, taken at `now`; a sample past the window's end closes it.
    fn add(&mut self, now: Instant, sample: u32) {
        self.peak = self.peak.max(sample);
        if now >= self.end {
            self.published.store(self.peak, Ordering::Relaxed);
            self.peak = 0;
            self.end = now + PEAK_WINDOW;
        }
    }
}
static PD_IRQ_COUNT: AtomicU32 = AtomicU32::new(0);
/// Synchronous snapshots only. No task waits for changes to this value.
/// Keep the same critical section for readers and writers, but let the
/// button poll copy just its flags instead of cloning an entire PD report.
static PD_OBSERVATION: embassy_sync::blocking_mutex::Mutex<
    CriticalSectionRawMutex,
    core::cell::RefCell<pd::Observation>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::RefCell::new(pd::Observation::new()));

/// Send the PD observation to the renderer without a flash log entry.
#[inline(never)]
fn publish_observation(observation: &pd::Observation) {
    #[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
    flash_log::note_progress(observation);
    PD_OBSERVATION.lock(|cell| *cell.borrow_mut() = *observation);
}

/// The last published PD observation.
fn latest_observation() -> pd::Observation {
    PD_OBSERVATION.lock(|cell| *cell.borrow())
}

/// Store the PD observation for the renderer. `pd-boot-diagnostic` also keeps
/// it in the boot record, so the next boot can show how far this one got.
#[inline(never)]
fn store_observation(observation: &pd::Observation) {
    #[cfg(feature = "pd-boot-diagnostic")]
    flash_log::save(observation);
    // `cable-log`: nothing is written before a cable query starts, so the
    // boot and the contract negotiation are untouched.
    #[cfg(feature = "cable-log")]
    if observation.cable_step != 0 {
        flash_log::save(observation);
    }
    publish_observation(observation);
}

#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
mod flash_log;

fn framebuffer() -> *mut u16 {
    addr_of_mut!(FRAMEBUFFER) as *mut u16
}

#[cortex_m_rt::exception]
fn SysTick() {
    hc32f460_hal::time_driver::systick_tick();
    #[cfg(feature = "cable-log")]
    stall::check();
}

/// `cable-log` stall detector, armed by the display task's first loop (a
/// boot-time hang was seen too). That task bumps `BEAT` every loop (about
/// 10 ms) and never pauses for seconds. If `BEAT` stays unchanged for 3 s,
/// this 1 ms SysTick records the return addresses above the interrupted code
/// once (flash log error 252): a busy loop shows its callers, all tasks
/// waiting shows the executor's idle loop. Silent if interrupts are off.
#[cfg(feature = "cable-log")]
mod stall {
    use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    pub static ARMED: AtomicBool = AtomicBool::new(false);
    pub static BEAT: AtomicU32 = AtomicU32::new(0);
    static SEEN: AtomicU32 = AtomicU32::new(0);
    static SINCE_MS: AtomicU32 = AtomicU32::new(0);
    static DONE: AtomicBool = AtomicBool::new(false);
    /// Unchanged `BEAT` this long, in milliseconds, is recorded as a hang.
    const HANG_MS: u32 = 3000;

    pub fn check() {
        if !ARMED.load(Ordering::Relaxed) || DONE.load(Ordering::Relaxed) {
            return;
        }
        let now = embassy_time::Instant::now().as_millis() as u32;
        let beat = BEAT.load(Ordering::Relaxed);
        if beat != SEEN.load(Ordering::Relaxed) || SINCE_MS.load(Ordering::Relaxed) == 0 {
            SEEN.store(beat, Ordering::Relaxed);
            SINCE_MS.store(now.max(1), Ordering::Relaxed);
            return;
        }
        if now.wrapping_sub(SINCE_MS.load(Ordering::Relaxed)) >= HANG_MS {
            DONE.store(true, Ordering::Relaxed);
            let mut chain = [0; 5];
            crate::return_addresses(cortex_m::register::msp::read() as usize, &mut chain);
            crate::flash_log::fatal(crate::flash_log::HANG, chain);
        }
    }
}

/// Screen orientation: `tilt_task` sends it, `meter_task` applies it.
static ORIENTATION: Watch<CriticalSectionRawMutex, Orientation, 1> = Watch::new();
/// Line voltages: `line_task` sends each scan (`None` when one fails) while
/// the lines page is shown; `meter_task` draws them.
static LINE_VOLTAGES: Watch<CriticalSectionRawMutex, Option<line_adc::LineVoltages>, 1> =
    Watch::new();
/// Experimental thermistor estimate. `line_task` is the only writer and
/// publishes `None` outside the System page or when its scan fails.
static TEMPERATURE: Watch<CriticalSectionRawMutex, Option<i16>, 1> = Watch::new();
/// ADC2 reference count; cleared when scans are idle or fail, never replaced
/// with a nominal supply voltage for the ripple estimate.
static ADC_REFERENCE: Watch<CriticalSectionRawMutex, Option<u16>, 1> = Watch::new();
/// Quick Charge trigger state: `line_task` sends it, `meter_task` draws it.
static QC_STATUS: Watch<CriticalSectionRawMutex, qc_drive::Status, 1> = Watch::new();
// Terminal SCP evidence must survive a fast transition back to an idle driver.
static SCP_RESULT: Watch<CriticalSectionRawMutex, (u8, single_wire_drive::Status), 1> =
    Watch::new();
/// Every FCP status, kept after the trigger goes idle so its result shows.
static FCP_RESULT: Watch<CriticalSectionRawMutex, (u8, single_wire_drive::Status), 1> =
    Watch::new();
/// The same for AFC.
static AFC_RESULT: Watch<CriticalSectionRawMutex, (u8, single_wire_drive::Status), 1> =
    Watch::new();
/// The meter's averaged raw reading: `meter_task` sends it, the button task
/// hands it to the calibration steps.
static METER_MEAN: Watch<CriticalSectionRawMutex, Option<Mean>, 1> = Watch::new();
/// Ripple captures: acquisition task publishes, display task consumes.
static RIPPLE: Watch<CriticalSectionRawMutex, Option<firmware_core::ripple::Reading>, 1> =
    Watch::new();

/// Startup exits after spawning tasks, but these routes belong to the firmware
/// until reset. Dropping a route would disable its NVIC line.
///
/// # Safety
/// The caller must reserve the event and vector for the rest of this boot and
/// meet the handler and source requirements of `intc::register`.
unsafe fn register_permanent(
    event: u16,
    line: hc32f460_hal::intc::Line,
    priority: u8,
) -> Result<(), hc32f460_hal::intc::IrqError> {
    // SAFETY: the caller reserves the route for this boot.
    unsafe { hc32f460_hal::intc::register(event, line, priority) }.map(core::mem::forget)
}

/// Failed `intc::register` calls. The INTC is not reset by a jump into this
/// image, so a `SEL` entry left mapped by the bootloader makes routing fail;
/// this must stay 0 now that startup clears the table first.
static IRQ_REG_FAILURES: AtomicU32 = AtomicU32::new(0);

/// External interrupt channels: PB12 carries the PD controller's alert, PB13
/// the tilt sensor's INT1. Channel n is also interrupt event n (RM Table 10-2).
const PD_EIRQ: u8 = 12;
const TILT_EIRQ: u8 = 13;
/// NVIC lines; each must match its `INTnnn` handler below.
const PD_LINE: hc32f460_hal::intc::Line = line(4);
/// D−'s edge interrupt (PB0, EIRQ0); each must match its handler below.
/// Not line 0: the image check takes its vector as the default handler.
const DM_LINE: hc32f460_hal::intc::Line = line(1);
const TILT_LINE: hc32f460_hal::intc::Line = line(13);
/// ADC2 end of scan (event 452): group 14's window is lines 116..=121
/// (RM Table 10-2).
const ADC2_EOCA: u16 = 452;
const ADC_LINE: hc32f460_hal::intc::Line = line(116);
/// The panel's DMA completion and error events (DMA2 TC0 = 36 and
/// DMA2_ERR = 49, group 1, whose window is lines 38..=43; RM Table 10-2).
const PANEL_DMA_EVENTS: [(u16, hc32f460_hal::intc::Line); 2] = [
    (
        panel::DMA_UNIT.complete_event(panel::DMA_CHANNEL).id(),
        line(38),
    ),
    (panel::DMA_UNIT.error_event().id(), line(39)),
];
/// DMA1 TC0 = 32 and ERR = 48 share group 1's lines 38..=43 with the
/// panel; use separate lines so each handler touches only its own unit.
const RIPPLE_DMA_EVENTS: [(u16, hc32f460_hal::intc::Line); 2] = [
    (
        ripple::DMA_UNIT.complete_event(ripple::DMA_CHANNEL).id(),
        line(40),
    ),
    (ripple::DMA_UNIT.error_event().id(), line(41)),
];
/// NVIC priorities (lower is more urgent). Both stay below SysTick (0), so
/// timing never starves; bus and tilt wakes rank ahead of the PD alert.
const BUS_PRIORITY: u8 = 8;
const PD_PRIORITY: u8 = 9;
/// D− edge timestamps: the most urgent after SysTick, so no other handler
/// delays one past the decoder's 8 µs allowance. Its handler takes about a
/// microsecond, and only while another device sends FCP/SCP.
const DM_PRIORITY: u8 = 1;
/// The PD session's executor: above thread mode, so a frame draw (measured
/// at up to 42 ms, uninterrupted) cannot hold back a reply past the source's
/// SenderResponseTimer (at least 27 ms, USB PD Table 7.10), which a source
/// answers with a Hard Reset; below the bus and PD alert wakes it waits on.
const PD_EXECUTOR_PRIORITY: u8 = 10;
/// NVIC line pended only by `PD_EXECUTOR`: startup clears every `SEL`, and
/// nothing routes an event to it.
const PD_EXECUTOR_LINE: interrupt = interrupt::INT031;
static PD_EXECUTOR: InterruptExecutor = InterruptExecutor::new();

/// PB12 / EIRQ12: acknowledge/latch/wake only. No I2C or PHY service in ISR.
#[cortex_m_rt::interrupt]
fn INT004() {
    if hc32f460_hal::exti::on_interrupt(PD_EIRQ) {
        PD_IRQ_COUNT.fetch_add(1, Ordering::Relaxed);
    }
}

/// PB0 / EIRQ0: timestamp and decode a D− edge; see [`dm_sniff`].
#[cortex_m_rt::interrupt]
fn INT001() {
    // Keep the vector layout used by the installer. In PD-only the
    // external route is never registered; mask any stray IRQ defensively.
    if cfg!(feature = "pd-only") {
        cortex_m::peripheral::NVIC::mask(interrupt::INT001);
    } else {
        dm_sniff::on_interrupt(interrupt::INT001);
    }
}

/// PB13 external interrupt: the async driver clears the flag and wakes
/// `tilt_task`.
#[cortex_m_rt::interrupt]
fn INT013() {
    hc32f460_hal::exti::on_interrupt(TILT_EIRQ);
}

/// Runs the PD session's executor; see [`PD_EXECUTOR_PRIORITY`].
#[cortex_m_rt::interrupt]
fn INT031() {
    // SAFETY: the handler of `PD_EXECUTOR_LINE`, unmasked only by `start`.
    unsafe { PD_EXECUTOR.on_interrupt() }
}

/// I2C3 events (RXI 428, TXI 429, TEI 430, EEI 431) on lines 110..=113: the
/// async driver only needs a wakeup, then it re-reads `SR` itself.
#[cortex_m_rt::interrupt]
fn INT110() {
    hc32f460_hal::i2c::on_interrupt();
}

#[cortex_m_rt::interrupt]
fn INT111() {
    hc32f460_hal::i2c::on_interrupt();
}

#[cortex_m_rt::interrupt]
fn INT112() {
    hc32f460_hal::i2c::on_interrupt();
}

#[cortex_m_rt::interrupt]
fn INT113() {
    hc32f460_hal::i2c::on_interrupt();
}

/// ADC2 end of scan, on `ADC_LINE`.
#[cortex_m_rt::interrupt]
fn INT116() {
    hc32f460_hal::adc::on_interrupt();
}

/// The panel DMA's completion and error events, on `PANEL_DMA_EVENTS`' lines.
#[cortex_m_rt::interrupt]
fn INT038() {
    hc32f460_hal::dma::on_interrupt(panel::DMA_UNIT);
}
#[cortex_m_rt::interrupt]
fn INT039() {
    hc32f460_hal::dma::on_interrupt(panel::DMA_UNIT);
}

/// Ripple DMA completion and error events.
#[cortex_m_rt::interrupt]
fn INT040() {
    hc32f460_hal::dma::on_interrupt(ripple::DMA_UNIT);
}
#[cortex_m_rt::interrupt]
fn INT041() {
    hc32f460_hal::dma::on_interrupt(ripple::DMA_UNIT);
}

/// SPI3 TX-empty, physical idle and error sources (group 9, lines 86..88).
#[cortex_m_rt::interrupt]
fn INT086() {
    hc32f460_hal::spi::on_interrupt();
}
#[cortex_m_rt::interrupt]
fn INT087() {
    hc32f460_hal::spi::on_interrupt();
}
#[cortex_m_rt::interrupt]
fn INT088() {
    hc32f460_hal::spi::on_interrupt();
}

/// Peak stack use since boot and the stack size, in bytes. The reset handler
/// paints `[_stack_end, _stack_start)` (`cortex-m-rt` `paint-stack`); the scan
/// stops at the first scrubbed word, so it reads at most the unused part.
fn stack_use() -> (u32, u32) {
    unsafe extern "C" {
        static _stack_end: u32;
        static _stack_start: u32;
    }
    let low = core::ptr::addr_of!(_stack_end) as usize;
    let words = (core::ptr::addr_of!(_stack_start) as usize - low) / 4;
    let peak = firmware_core::stack::peak_bytes(words, |i| unsafe {
        (low as *const u32).add(i).read_volatile()
    });
    (peak as u32, (words * 4) as u32)
}

/// PH2 Func4 is TIMA_4_PWM7 (HC32 Datasheet Table 2-1): TimerA4 channel 7.
const BACKLIGHT_FUNCTION: u8 = 4;
const BACKLIGHT_CHANNEL: u8 = 7;
/// TimerA4 counts PCLK1 / 256 (RM 21.5.4, set up by the HAL), so 1875 counts
/// give 125 Hz at a 60 MHz PCLK1, 156 Hz at 75 MHz. Retained, hardware-tested.
const BACKLIGHT_PERIOD: u16 = 1875;

/// Reset cause flags other than power-on, the reset pin and "multiple"
/// (bits 2 to 13, `render::RESET_FLAGS`). Nothing clears the flags, so any
/// of these means the MCU reset without losing power since it powered up.
const RESET_WITHOUT_POWER_LOSS: u16 = 0x3ffc;

/// The reset cause flags, read only: nothing here clears them.
fn reset_flags() -> u16 {
    // SAFETY: a read of a status register that no other code accesses.
    unsafe { hc32f460_pac::Rmu::steal() }.rstf0().read().bits()
}

/// FUSB302B seven-bit address and the registers `release_early` uses (DS
/// Tables 15 and 16). Reads auto-increment (DS Figure 15), so one two-byte
/// read from DEVICE_ID also returns SWITCHES0.
const FUSB302B: u8 = 0x22;
const DEVICE_ID: u8 = 0x01;
const SWITCHES0: u8 = 0x02;

/// Passthrough after a power-up: release the PD controller's power-on Rd
/// before the upper check, in main-region code (the PD stack is not checked
/// yet) and with the bus helpers main already has. A narrower gate than the
/// PD task's: DEVICE_ID and SWITCHES0 must read their power-on values. The
/// task then checks every register against the released baseline, and halts
/// on any mismatch. A bus error latches the bus off, as everywhere else.
async fn release_early(bus: &mut hc32f460_hal::i2c::I2c3) -> pd::Early {
    let pair = |switches0| u16::from_be_bytes([pd_cc::EXPECTED[0], switches0]);
    match bus.read_register(FUSB302B, DEVICE_ID).await {
        Ok(value) if value == pair(pd_cc::EXPECTED[1]) => {}
        // Already released at reset (`reset_release`).
        Ok(value) if value == pair(pd_cc::PASSIVE_SWITCHES0) => return pd::Early::Released(0),
        Ok(_) => return pd::Early::Passthrough,
        Err(error) => {
            bus::note_bus_failure(bus, error);
            return pd::Early::Passthrough;
        }
    }
    let written = match bus
        .write_register8(FUSB302B, SWITCHES0, pd_cc::PASSIVE_SWITCHES0)
        .await
    {
        Ok(()) => bus.read_register(FUSB302B, DEVICE_ID).await,
        Err(error) => Err(error),
    };
    match written {
        Ok(value) if value == pair(pd_cc::PASSIVE_SWITCHES0) => {
            pd::Early::Released(Instant::now().as_millis().min(u64::from(u16::MAX)) as u16)
        }
        Ok(_) => pd::Early::Unverified,
        Err(error) => {
            bus::note_bus_failure(bus, error);
            pd::Early::Unverified
        }
    }
}

unsafe fn init_backlight(
    compare: u16,
) -> Result<(hc32f460_hal::pwm::TimerA4Pwm, AlternatePin), hc32f460_hal::pwm::Error> {
    unsafe {
        let mut pwm = hc32f460_hal::pwm::TimerA4Pwm::new(
            hc32f460_pac::Tmra4::steal(),
            BACKLIGHT_CHANNEL,
            BACKLIGHT_PERIOD,
        )?;

        let pin = AlternatePin::new(Port::H, 2, BACKLIGHT_FUNCTION, AlternateMode::DigitalOutput);
        pwm.start(compare)?;
        Ok((pwm, pin))
    }
}

/// An interrupt line checked at compile time: call it inside `const { }` so a
/// number past the last NVIC line fails the build instead of panicking.
const fn line(n: u8) -> hc32f460_hal::intc::Line {
    match hc32f460_hal::intc::Line::new(n) {
        Some(line) => line,
        None => panic!("interrupt line out of range"),
    }
}

/// Heartbeat period in milliseconds; the meter page shows the pulse count.
const PULSE_MS: u64 = 500;
/// Meter task tick in milliseconds: inputs and the screen are checked this often.
const METER_TICK_MS: u64 = 10;
/// INA226 read pace; a deadline, so a slow frame never queues extra reads.
const METER_READ_PERIOD: embassy_time::Duration = embassy_time::Duration::from_millis(100);
/// Line task pace while SCP enters, writes, refreshes or stops. Chosen:
/// each step may block for one ~30 ms SCP transaction, and this gap lets
/// the display and buttons run between them. VBUS still updates only every
/// INA226 conversion (64 averages of 1.1 ms bus + shunt, about 141 ms).
const SCP_STEP_PERIOD: embassy_time::Duration = embassy_time::Duration::from_millis(20);
/// How long D− stays unwatched after an edge storm. Chosen: noise that
/// persists then costs one millisecond of interrupts per second.
const STORM_BACKOFF: embassy_time::Duration = embassy_time::Duration::from_secs(1);
/// I2C3 clock in Hz: Fast-mode 400 kHz, the LIS3DH maximum (LIS Table 8);
/// the FUSB302B (DS Table 14) and INA226 accept faster clocks.
const I2C3_HZ: u32 = 400_000;

/// Backlight compare for a settings level, inside `1..BACKLIGHT_PERIOD`.
fn backlight_compare(settings: firmware_core::settings::Settings) -> u16 {
    (u32::from(BACKLIGHT_PERIOD) * u32::from(settings.brightness_percent()) / 100) as u16
}

/// PB14 and PB15 pin functions: Func48 I2C3_SDA and Func49 I2C3_SCL in
/// Func_Grp2 (HC32 Datasheet Tables 2-1 and 2-2).
const I2C3_SDA: u8 = 48;
/// Mode slider's input pin on port C.
const MODE_SLIDER_PIN: u8 = 13;
const I2C3_SCL: u8 = 49;

/// SRAM wait control, wait protection and check protection registers (RM 8.2).
const SRAM_WTCR: *mut u16 = 0x4005_0800 as *mut u16;
const SRAM_WTPR: *mut u16 = 0x4005_0804 as *mut u16;
const SRAM_CKPR: *mut u16 = 0x4005_080c as *mut u16;
/// WTPR/CKPR write key 0x3b in bits 7:1 (RM 8.2.2, 8.2.4).
const SRAM_KEY: u16 = 0x3b << 1;
/// Key plus WTPRC/CKPRC (bit 0) set: WTCR/CKCR writes enabled.
const SRAM_UNLOCK: u16 = SRAM_KEY | 1;
/// Key with WTPRC/CKPRC clear: WTCR/CKCR writes disabled.
const SRAM_LOCK: u16 = SRAM_KEY;
/// WTCR SRAM3_RWT and SRAM3_WWT = 001b: one wait (2-cycle) read and write
/// (RM 8.2.1); SRAM1/2/3 need a wait above 100 MHz (RM Table 8-1).
const SRAM3_ONE_WAIT: u16 = 1 << 12 | 1 << 8;
/// CPACR CP10 and CP11 = 11b: full FPU access.
const FPU_FULL_ACCESS: u32 = 0xf << 20;
/// NVIC ICER masks covering the 144 external IRQs of the PAC vector table:
/// four full banks, then the low 16 bits of the fifth.
const IRQ_CLEAR_MASKS: [u32; 5] = [!0, !0, !0, !0, 0xffff];

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    unsafe {
        // SRAM wait states for high frequency: unlock WTCR and CKCR, set the
        // SRAM3 waits, then lock both again.
        SRAM_WTPR.write_volatile(SRAM_UNLOCK);
        SRAM_CKPR.write_volatile(SRAM_UNLOCK);
        SRAM_WTCR.write_volatile(SRAM3_ONE_WAIT);
        SRAM_WTPR.write_volatile(SRAM_LOCK);
        SRAM_CKPR.write_volatile(SRAM_LOCK);

        // Enable CP10/CP11 for the FPU (matches SystemInit).
        let scb = &*cortex_m::peripheral::SCB::PTR;
        scb.cpacr.modify(|cpacr| cpacr | FPU_FULL_ACCESS);

        // Disable every external IRQ; this image uses none of them.
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for (icer, &mask) in nvic.icer.iter().zip(&IRQ_CLEAR_MASKS) {
            icer.write(mask);
        }
        scb.vtor.write(firmware_core::APP_BASE);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }

    // A clock error leaves startup fail-stopped; dependent drivers stay inactive.
    // SAFETY: SRAM timing is configured; startup owns clocks with IRQs/drivers inactive.
    let Ok(clocks) = (unsafe { clock_setup::init() }) else {
        loop {
            cortex_m::asm::wfi();
        }
    };
    unsafe {
        hc32f460_hal::init(clocks);
    }
    unsafe {
        cortex_m::interrupt::enable();
    }
    // SAFETY: startup owns these pins and releases JTAG before assigning them.
    let button_inputs = unsafe {
        gpio::release_jtag();
        [
            InputPin::new_pull_up(Port::B, 2),
            InputPin::new_pull_up(Port::B, 10),
            InputPin::new_pull_up(Port::H, 0),
            InputPin::new_pull_up(Port::C, 14),
        ]
    };
    let boot_keys = button_inputs
        .iter()
        .enumerate()
        .fold(0, |mask, (i, pin)| mask | (u8::from(pin.is_low()) << i));
    let csv_clear = !CHARGING_LOGS && boot_keys == button_logic::SNAPSHOT_CHORD;
    let logger_boot = boot_keys == button_logic::LOG_CHORD || csv_clear;
    #[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
    if !logger_boot {
        flash_log::start();
    }
    // Each task is spawned once, here, into its default one-slot pool, so a
    // token is always free (`SpawnError::Busy` needs a second instance).
    const ONE_SPAWN: &str = "each task is spawned once into its one-slot pool";

    // A boot after a power-up, not a reset that kept power (`reset_flags`).
    let powered_up = reset_flags() & RESET_WITHOUT_POWER_LOSS == 0;

    // Passthrough releases the PD controller's power-on Rd as early as it can:
    // with a device's own Rd on the same CC the pair can read as Ra (USB
    // Type-C Table 4-36), and a strict charger may remove VBUS first. So the
    // INTC and I2C3 come first, then the early release (`release_early`), the
    // upper check and the PD task, all before the flash work below; startup
    // waits for the task's slider samples (and passthrough's check) before
    // it, so no transfer is in flight while a flash write masks interrupts.
    // The task then waits for `pd_task::STARTED`.
    let pd_input;
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    CPU_HZ.store(clocks.hclk, core::sync::atomic::Ordering::Relaxed);
    let pc13_input;
    unsafe {
        // PC13 input + pull-up, no INTE, as the original firmware configures it.
        // Read-only slider sense (the original shows "Switch To Sink Mode" while
        // it reads high; observed low with the slider ON).
        pc13_input = InputPin::new_pull_up(Port::C, MODE_SLIDER_PIN);
        // The INTC is not reset by a jump into this image, so a bootloader or an
        // earlier image can leave `SEL` entries mapped; `register` then refuses
        // those lines. Start from a clean slate: this application owns the INTC
        // and installs every handler it uses.
        hc32f460_hal::intc::clear_routes();
        // PB12, not nearby PC13, supplies EIRQ12 (original firmware configuration).
        pd_input = hc32f460_hal::exti::ExtiInput::from_input(
            InputPin::new_pull_up(Port::B, 12),
            hc32f460_hal::intc::EirqTrigger::Falling,
        );
        if register_permanent(u16::from(PD_EIRQ), PD_LINE, PD_PRIORITY).is_err() {
            IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
        }

        // I2C3 first (PB14/PB15, FCG1), as in the original startup order. The
        // async master publishes itself; every later use goes through that lock.
        let pins = [
            AlternatePin::new(Port::B, 15, I2C3_SCL, AlternateMode::FunctionOnly),
            AlternatePin::new(Port::B, 14, I2C3_SDA, AlternateMode::FunctionOnly),
        ];
        if let Ok(bus) = hc32f460_hal::i2c::I2c3::new(clocks.pclk[3], I2C3_HZ, pins) {
            *I2C3.try_lock().expect("startup owns I2C3") = Some(bus);
        } else {
            // Keep running: the meter screen stays alive without measurements,
            // but the latch makes the missing bus visible (red heartbeat dot).
            BUS_LATCH.fail();
        }

        // I2C3 wake sources: group 13's window is lines 110..=115 (RM Table 10-2),
        // so each event gets its own line and handler. They must be live before
        // the PD task's first transfer.
        const I2C3_EVENTS: [(u16, hc32f460_hal::intc::Line); 4] = [
            (428, line(110)),
            (429, line(111)),
            (430, line(112)),
            (431, line(113)),
        ];
        for (event, line) in I2C3_EVENTS {
            if register_permanent(event, line, BUS_PRIORITY).is_err() {
                // Never ignore this: an unrouted line means a wake that never
                // arrives, which is a hang, not an error code.
                IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    // Only a power-up leaves the controller fresh from its own power-on; the
    // log chord's boot leaves it alone. One high sample selects passthrough,
    // as in the PD task, which then skips its own samples.
    let early = if powered_up && !logger_boot && pc13_input.is_high() {
        let mut guard = I2C3.try_lock().expect("startup owns I2C3");
        match guard.as_mut() {
            Some(bus) if !bus::bus_failed() => release_early(bus).await,
            _ => pd::Early::Passthrough,
        }
    } else {
        pd::Early::NotTried
    };
    // Checked before any task: the PD stack's code lives in the upper region.
    let upper_installed = !logger_boot && upper::installed();
    if upper_installed {
        // The task runs on `PD_EXECUTOR`, whose priority is set before `start`
        // unmasks its line, as `InterruptExecutor::start` requires.
        // SAFETY: only this line's priority byte is written, while it is masked.
        unsafe {
            cortex_m::Peripherals::steal().NVIC.set_priority(
                PD_EXECUTOR_LINE,
                PD_EXECUTOR_PRIORITY << (u8::BITS as u8 - hc32f460_pac::NVIC_PRIO_BITS),
            );
        }
        PD_EXECUTOR
            .start(PD_EXECUTOR_LINE)
            .spawn(pd_task::run(pd_input, pc13_input, early).expect(ONE_SPAWN));
        pd_task::SAMPLED.wait().await;
    }
    // SRAM2 holds only the frame buffer; write all of it before any read
    // (SRAM parity, RM section 8: uninitialized words must not be read). The
    // first readers, the panel and the logger, start below. Clearing it here,
    // at full clock and after passthrough's release, keeps 64.8 KiB of writes
    // at the power-on clock out of the time the pull-downs stay on.
    unsafe {
        core::ptr::write_bytes(framebuffer(), 0, firmware_core::panel::PIXELS);
    }
    // Migrate only legacy logs in the energy pair before any display DMA or
    // bus transfer runs (the PD task waits for `pd_task::STARTED`). No blanket
    // cleanup of other occupied sectors.
    let (energy_store, energy_save_status) = if upper_installed {
        energy_store::open()
    } else {
        (None, energy_store::Status::Occupied)
    };

    // A restart (`PdCommand::Restart`) left the mode of this boot and the
    // screen it opens on in the saved settings. What only this boot needed
    // and the carried Quick Charge result are cleared here, before any task:
    // the flash write masks interrupts, which must not happen in the PD
    // session's start window, when the charger asks the cable question.
    let (mut store, mut settings) = settings_store::Store::open_for_boot();
    settings.prepare_protocols();
    let requested = settings.next_boot;
    let resume = settings.resume;
    // A normal new attachment must not inherit another charger's results.
    // Carry evidence only through explicit scan continuations.
    let scan = matches!(
        requested,
        NextBoot::ScanQuickCharge { .. } | NextBoot::ScanPd | NextBoot::CableTest
    );
    let qc_findings = settings.qc_findings.filter(|_| scan);
    let scp_findings = settings.scp_findings.filter(|_| scan);
    let scp_ratings = settings
        .scp_ratings
        .filter(|_| scp_findings == Some(ScpFindings::Confirmed));
    let fcp_findings = settings.fcp_findings.filter(|_| scan);
    let afc_findings = settings.afc_findings.filter(|_| scan);
    // Retain QC across source restarts during the SCP, FCP and AFC stages. The
    // final PD/cable boot consumes the results and displays them from RAM.
    if !matches!(requested, NextBoot::ScanQuickCharge { .. }) {
        settings.clear_findings();
    }
    settings.finish_boot();
    // Compaction may erase the inactive sector. Never start it in the
    // read-only export or before the upper image has been verified.
    let cleared = upper_installed && store.save(settings);
    SETTINGS_SAVE.sender().send(store.status());
    // The cable test runs only on a boot after a power-up (the restart's power
    // cycle), with its request verifiably cleared first. A reset during that
    // clear, or any other reset without power loss, cannot repeat it: that
    // boot runs normally and the button task clears the request once up.
    // The silent modes stay until left: a charger may restart the meter
    // before it gives up on PD.
    let boot = match requested {
        NextBoot::CableTest if !(powered_up && cleared) => NextBoot::Normal,
        NextBoot::ScanPd if !cleared => NextBoot::Normal,
        requested => requested,
    };
    let cable_test_skipped = requested == NextBoot::CableTest && boot != NextBoot::CableTest;

    let backlight_pwm;
    let line_adc;
    let mut ripple_adc;
    #[cfg(not(feature = "pd-only"))]
    let qc_trigger;
    let tilt_input;
    unsafe {
        tilt_input = InputPin::new_pull_up(Port::B, 13);
        // PA5, PA6, PA7, PB0 and PB1 become analog inputs owned by ADC2.
        let Ok(adc) =
            line_adc::LineAdc::new(hc32f460_pac::Adc2::steal(), DM_LINE, DM_PRIORITY).await
        else {
            // Do not start protocol tasks without a valid line-voltage reader.
            loop {
                core::hint::spin_loop();
            }
        };
        line_adc = adc;
        // Independent PA2 capture. Failure leaves only ripple unavailable.
        ripple_adc = ripple::new().await.ok();
        // PB3, PB4, PB8 and PB9 (free after the JTAG release) drive D+/D−
        // only for the Quick Charge page.
        #[cfg(not(feature = "pd-only"))]
        {
            qc_trigger = qc_drive::Trigger::new();
        }
        // Initialize all four pins with output disabled as on a full boot.
        // No driver handle survives in the passive variant.
        #[cfg(feature = "pd-only")]
        let _ = qc_drive::Trigger::new();

        // INTC validation (vendor-documented sequence, RM 10.4.2 + Errata
        // 2.4.1/2.4.2):
        //   1. Errata 2.4.1: a pin position may only have one port's INTE set,
        //      and the lowest port number wins, so clear channel 13 elsewhere.
        //   2. Enable the peripheral side (PCR.INTE + EIRQCR) first.
        //   3. Then claim the line, clear pending and enable NVIC (register()).
        // The timer arguments are constants, so this only fails on an edit
        // that breaks them; stop like a failed clock or panel start.
        let Ok(backlight) = init_backlight(backlight_compare(settings)) else {
            loop {
                core::hint::spin_loop();
            }
        };

        // The line ADC waits for its scans on this wake.
        if register_permanent(ADC2_EOCA, ADC_LINE, BUS_PRIORITY).is_err() {
            IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
        }

        // The panel waits on these for its pixel transfers.
        for (event, line) in PANEL_DMA_EVENTS {
            if register_permanent(event, line, BUS_PRIORITY).is_err() {
                IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
            }
        }

        for (event, line) in RIPPLE_DMA_EVENTS {
            if register_permanent(event, line, BUS_PRIORITY).is_err() {
                IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
                // Never start DMA when its wake sources are not both routed.
                ripple_adc = None;
            }
        }

        // Configure the INA226 and the LIS3DH over the async master.
        for (reg, value) in ina226::INIT {
            if !write_meter(reg, value).await {
                break;
            }
        }
        if logger_boot {
            // Wait for the first INA226 average (~141 ms), as in the tested export.
            write_meter(ina226::CONFIGURATION, ina226::AVERAGED).await;
            const SETTLE_MS: u64 = 160;
            embassy_time::Timer::after_millis(SETTLE_MS).await;
            #[cfg(not(feature = "charging-logs"))]
            {
                let ready = panel::init(backlight.1).await;
                csv_lite::boot(clocks.hclk, &button_inputs, csv_clear, ready).await;
            }
            #[cfg(feature = "charging-logs")]
            {
                let export = logger::check_export().await;
                if panel::init(backlight.1).await {
                    logger::boot_notice(export).await;
                }
                if export.is_ok() {
                    usb_export::run(clocks.hclk, logger::export_disk());
                }
            }
            return;
        }
        for (reg, value) in lis3dh::INIT {
            if !write_sensor(reg, value).await {
                break;
            }
        }

        // The PD session or sniffer starts before the panel's sleep-out wait:
        // in passthrough the charger's first offer is due within
        // tFirstSourceCap (250 ms, USB PD Table 7.10) of VBUS reaching
        // vSafe5V. The meter boots from that same VBUS.
        if upper_installed {
            #[cfg(feature = "charging-logs")]
            if settings.log_enabled {
                logger::arm_boot_capture();
            }
            pd_task::STARTED.signal(pd_task::Startup {
                boot,
                cable_test_skipped,
            });
        }
        backlight_pwm = backlight.0;
        if !panel::init(backlight.1).await {
            // Backlight is already on, so a lit blank screen means the panel
            // sequence failed; a dark screen means we failed before this point.
            loop {
                core::hint::spin_loop();
            }
        }
        // The first single-sample reading is in; average from here on.
        write_meter(ina226::CONFIGURATION, ina226::AVERAGED).await;
    }

    spawner.spawn(
        tasks::meter::meter_task(
            backlight_pwm,
            (
                qc_findings,
                tasks::meter::ScpScan {
                    findings: scp_findings,
                    ratings: scp_ratings,
                },
                fcp_findings,
                afc_findings,
            ),
            upper_installed,
            settings,
            energy_store,
            energy_save_status,
            ripple_adc.as_ref().map(|_| clocks.pclk[2]),
        )
        .expect(ONE_SPAWN),
    );
    // The other tasks reach PD state and pages; none runs without the upper region.
    if !upper_installed {
        return;
    }
    spawner.spawn(tasks::pulse_task().expect(ONE_SPAWN));
    spawner.spawn(tasks::tilt_task(tilt_input).expect(ONE_SPAWN));
    #[cfg(feature = "pd-only")]
    spawner.spawn(tasks::lines::passive_line_task(line_adc).expect(ONE_SPAWN));
    #[cfg(not(feature = "pd-only"))]
    spawner.spawn(tasks::lines::line_task(line_adc, qc_trigger).expect(ONE_SPAWN));
    spawner.spawn(ripple::run(ripple_adc, clocks.pclk[2]).expect(ONE_SPAWN));
    spawner.spawn(
        tasks::buttons::button_task(button_inputs, store, settings, requested, resume)
            .expect(ONE_SPAWN),
    );
}

#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
static CPU_HZ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
