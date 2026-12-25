//! Independent ADC1/PGA acquisition. ADC2 remains owned by the line task;
//! the bus monitor is not used for ripple.

use embassy_time::{Duration, Timer};
use firmware_core::buttons::View;
use firmware_core::ripple::{
    LIVE_PERIOD_MS, MIN_SAMPLE_CYCLES, PeakHistory, Reading, SAMPLE_COUNT, Sampling, Timebase,
    analyze_triggered, widen_eight_bit,
};
#[cfg(feature = "charging-logs")]
use firmware_core::spectrum::Spectrum;
use hc32f460_hal::adc::{Adc1, AmplifiedPin, CaptureError, SampleTime};
use hc32f460_hal::dma::{self, Unit};
use hc32f460_hal::gpio::Port;

/// Dedicated ripple DMA controller; the panel uses DMA2.
pub const DMA_UNIT: Unit = Unit::Dma1;
/// The established acquisition uses DMA1 channel 0.
pub const DMA_CHANNEL: usize = 0;
/// Established ripple pickup: ADC1_IN2 / PA2, amplified at twofold gain.
const INPUT_PIN: u8 = 2;
/// Start at the fastest sampling: 20 cycles = ceil((1 kΩ + 6 kΩ) * 7 pF *
/// ln(2^14) * 38.25 MHz + 1), from datasheet table 3-38's settling formula.
/// The 1 kΩ effective-source budget is an assumption, not a PGA guarantee;
/// 38.25 MHz includes +2% HRC tolerance on the faster 37.5 MHz profile.
/// Slower timebases only lengthen it.
const FAST_SAMPLE_TIME: SampleTime =
    SampleTime::new(MIN_SAMPLE_CYCLES).expect("20 cycles is in range");
/// A chosen generous capture bound, in milliseconds, not a sample-rate claim.
/// Even the longest settable sampling, 255 + 13 cycles per sample at the
/// slower 30 MHz clock, takes 9.2 ms for 1024 samples; the timebases use
/// at most 6.4 ms.
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(20);
/// Keep the original poll interval outside RIPPLE and during HOLD.
const IDLE_PERIOD: Duration = Duration::from_millis(100);

/// # Safety
/// Call once during startup. Hands ADC1, PA2, PWC FCG3.ADC1, DMA1 and its
/// trigger registers to this task. No other code may configure them.
pub async unsafe fn new() -> Result<Adc1, CaptureError> {
    // SAFETY: forwarded from this function's exclusive-startup contract.
    unsafe {
        let channels = dma::split(DMA_UNIT)?;
        let [channel, ..] = channels;
        let pin = AmplifiedPin::new(Port::A, INPUT_PIN)?;
        Ok(Adc1::new(
            hc32f460_pac::Adc1::steal(),
            pin,
            channel,
            FAST_SAMPLE_TIME,
            CAPTURE_TIMEOUT,
        )
        .await?)
    }
}

/// `clock_hz` is ADC1's clock, which sets each timebase's sampling.
#[embassy_executor::task]
pub async fn run(mut adc: Option<Adc1>, clock_hz: u32) {
    let sender = crate::RIPPLE.sender();
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut latched = None;
    let mut samples = [0u16; SAMPLE_COUNT];
    // The spectrum's working buffer, kept with the task rather than on the
    // stack.
    let mut scratch = [0f32; SAMPLE_COUNT];
    // The sampling set up last: cycles and 8-bit conversion.
    let mut sample_cycles = (MIN_SAMPLE_CYCLES, false);
    let mut timebase = Timebase::default();
    let mut history = PeakHistory::default();
    #[cfg(not(feature = "charging-logs"))]
    let mut fft = firmware_core::spectrum::Filter::default();
    loop {
        let live = crate::BUTTON_STATE
            .try_get()
            .filter(|input| input.page.view() == View::Ripple && !input.ripple_hold);
        // Start the timer before DMA and FFT. Use a fresh deadline each
        // iteration, so a delayed frame never queues catch-up captures.
        let next = Timer::after(if live.is_some() {
            Duration::from_millis(LIVE_PERIOD_MS)
        } else {
            IDLE_PERIOD
        });
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        if let Some(active) = live {
            if active.scope.single && latched == Some(active.scope.generation) {
                next.await;
                continue;
            }
            latched = None;
        }
        match live {
            Some(input) => {
                // Peaks at another sample rate are not comparable.
                if input.ripple_timebase != timebase {
                    timebase = input.ripple_timebase;
                    history.clear();
                }
                let reading = match (adc.as_mut(), timebase.sampling(clock_hz)) {
                    (Some(adc), Some(sampling)) => capture(
                        adc,
                        &mut samples,
                        &mut sample_cycles,
                        timebase,
                        sampling,
                        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                        input.scope,
                    )
                    .await
                    .map(|mut reading| {
                        history.add(&mut reading);
                        #[cfg(feature = "charging-logs")]
                        {
                            reading.spectrum = Spectrum::new(&samples, &mut scratch);
                        }
                        #[cfg(not(feature = "charging-logs"))]
                        {
                            reading.spectrum =
                                fft.capture(&samples, &mut scratch, timebase, input.fft);
                        }
                        reading
                    }),
                    _ => None,
                };
                #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                if let Some((id, _)) = reading.as_ref().and_then(|r| r.shot) {
                    latched = Some(id);
                }
                sender.send(reading);
            }
            // A smoothed readout restarts with the next live capture.
            None => history.clear(),
        }
        next.await;
    }
}

/// Capture with `sampling`, first switching the sample time if it changed.
async fn capture(
    adc: &mut Adc1,
    samples: &mut [u16; SAMPLE_COUNT],
    sample_cycles: &mut (u8, bool),
    timebase: Timebase,
    sampling: Sampling,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    config: firmware_core::ripple::Trigger,
) -> Option<Reading> {
    let wanted = (sampling.sample_cycles, sampling.eight_bit);
    if *sample_cycles != wanted {
        let sample_time = SampleTime::new(sampling.sample_cycles)?;
        // Also stops conversion, so the resolution can change below.
        adc.set_sample_time(sample_time).ok()?;
        // The driver captures at 12 bits and has no resolution setting:
        // CR0.ACCSEL is 0 for 12 bits and 2 for 8 (RM 16.4.2), written only
        // while this task's ADC1 is stopped.
        // SAFETY: this task owns ADC1 (see `new`), and conversion is stopped.
        unsafe {
            hc32f460_pac::Adc1::steal()
                .cr0()
                .modify(|_, w| w.accsel().bits(if sampling.eight_bit { 2 } else { 0 }));
        }
        *sample_cycles = wanted;
    }
    // SAFETY: always awaited, never leaked; no access to the task-owned
    // buffer until capture has quiesced DMA.
    unsafe { adc.capture(samples).await }.ok()?;
    if sampling.eight_bit {
        widen_eight_bit(samples);
    }
    Some(analyze_triggered(
        samples,
        timebase,
        sampling.window,
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        config,
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        crate::ADC_REFERENCE.try_get().flatten(),
    ))
}
