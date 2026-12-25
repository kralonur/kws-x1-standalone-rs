//! Application tasks spawned after hardware startup.

pub mod buttons;
pub mod lines;
pub mod meter;

/// Oldest selectable point in the meter task's current frozen trace.
#[cfg(not(feature = "charging-logs"))]
static HISTORY_LIMIT: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);

/// Number of fast slots in the frozen AUTO view for accelerated panning.
#[cfg(not(feature = "charging-logs"))]
static AUTO_FAST: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);

/// Choose the initial HIST zoom for the live view or its A/B snapshot.
#[cfg(not(feature = "charging-logs"))]
static AUTO_SECONDS: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);

use core::sync::atomic::Ordering;

use embassy_time::{Instant, Timer};
use firmware_core::settings::Rotation;
use hc32f460_hal::gpio::InputPin;

use crate::bus::write_sensor;
use crate::lis3dh;
use crate::panel::Orientation;
use crate::{BUS_PRIORITY, IRQ_REG_FAILURES, ORIENTATION, PULSE_MS, PULSES, TILT_EIRQ, TILT_LINE};

/// The screen orientation the `rotation` setting picks, given the sensed one.
pub(crate) fn screen_orientation(rotation: Rotation, sensed: Orientation) -> Orientation {
    match rotation {
        Rotation::Auto => sensed,
        Rotation::Normal => Orientation::Normal,
        Rotation::Flipped => Orientation::Inverted,
    }
}

#[embassy_executor::task]
pub async fn pulse_task() {
    loop {
        Timer::after_millis(PULSE_MS).await;
        PULSES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Async tilt handling: wait on the PB13 external interrupt, then hand the
/// orientation change to `meter_task` through `ORIENTATION`.
#[embassy_executor::task]
pub async fn tilt_task(input: InputPin) {
    let mut tilt = unsafe {
        hc32f460_hal::exti::ExtiInput::from_input(input, hc32f460_hal::intc::EirqTrigger::Rising)
    };
    // Errata 2.4.2: the peripheral side is already enabled by
    // `ExtiInput::new`, so claiming the line here clears pending before NVIC.
    // SAFETY: this task owns the tilt interrupt and its dedicated handler.
    let route =
        unsafe { hc32f460_hal::intc::register(u16::from(TILT_EIRQ), TILT_LINE, BUS_PRIORITY) };
    if route.is_err() {
        IRQ_REG_FAILURES.fetch_add(1, Ordering::Relaxed);
    }
    // One physical tilt makes the LIS3DH emit a burst of short pulses, and the
    // gaps inside that burst can exceed any short pre-flip window (a longer one
    // produced three flips per tilt). So the flip happens *immediately* on the
    // first edge (the sensor threshold is then reconfigured, which is what
    // actually ends the burst), and everything that follows is suppressed by a
    // refractory lockout. Edges latched during the lockout are drained so the
    // next tilt starts clean.
    //
    // INT1 is armed for the position opposite the displayed one, and in 6D
    // position mode it stays high while the device is in that position (LIS
    // Table 55). So a high level means "flip" even without a new edge: a turn
    // back during the lockout, or a device started upside down, otherwise
    // leaves the screen wrong until the next full flip.
    //
    // The sensor raises INT1 on the first sample past the threshold, and a
    // button press can jolt the device that far for a moment. So a flip also
    // needs INT1 to stay high for `SETTLE_MS`: a turn holds the new position,
    // a jolt does not.
    const REFRACTORY_MS: u64 = 1500;
    let orientation_sender = ORIENTATION.sender();
    let mut orientation = Orientation::Normal;
    loop {
        if !tilt.is_high() {
            tilt.wait_for_edge().await;
        }
        if !held_high(&tilt).await {
            continue;
        }

        // Re-arm the sensor before showing the flip: if the write fails, the
        // sensor still watches the old position, the screen stays consistent
        // with it, and the level check retries after the lockout.
        let next = orientation.flipped();
        if write_sensor(lis3dh::INT1_CFG, armed_position(next)).await {
            orientation = next;
            orientation_sender.send(orientation);
        }

        // Suppress the rest of the burst, then discard anything it latched.
        Timer::after_millis(REFRACTORY_MS).await;
        while hc32f460_hal::exti::take_edge(TILT_EIRQ) {}
    }
}

/// How long INT1 must stay high before the screen flips, in ms. Chosen, not
/// measured: well past a button press's jolt, short enough that a turn
/// still feels immediate.
const SETTLE_MS: u64 = 300;
/// Pace of the INT1 level checks while it settles, in ms; chosen.
const SETTLE_CHECK_MS: u64 = 20;

/// Whether INT1 stays high for [`SETTLE_MS`], checked every
/// [`SETTLE_CHECK_MS`].
async fn held_high(tilt: &hc32f460_hal::exti::ExtiInput) -> bool {
    let settled = Instant::now() + embassy_time::Duration::from_millis(SETTLE_MS);
    while tilt.is_high() {
        if Instant::now() >= settled {
            return true;
        }
        Timer::after_millis(SETTLE_CHECK_MS).await;
    }
    false
}

/// INT1_CFG for an orientation: raise INT1 in the position opposite it.
fn armed_position(orientation: Orientation) -> u8 {
    match orientation {
        Orientation::Normal => lis3dh::POSITION_X_LOW,
        Orientation::Inverted => lis3dh::POSITION_X_HIGH,
    }
}

#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
pub(super) static EVENT_TARGET: embassy_sync::blocking_mutex::Mutex<
    embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
    core::cell::Cell<firmware_core::lab::Target>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::Cell::new(
    firmware_core::lab::Target::NONE,
));

#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
static KEY_AT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
