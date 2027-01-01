//! ADC2 line-voltage/reference/temperature scanning and legacy trigger stepping.

use embassy_time::{Instant, Timer};
use firmware_core::buttons::{self as button_logic, Detail, View};
use firmware_core::settings::CheckpointStage;

use crate::bus::{bus_failed, read_meter};
use crate::{
    ADC_REFERENCE, AFC_RESULT, BUTTON_STATE, FAST_LINE_PERIOD, FCP_RESULT, LINE_VOLTAGES,
    METER_READ_PERIOD, QC_PHASE, QC_PHASE_HANDLED, QC_STATUS, SCP_RESULT, STORM_BACKOFF,
    TEMPERATURE, dm_sniff, ina226, line_adc, qc_drive, single_wire_drive,
};

/// Scan the line voltages, reference and experimental thermistor estimate at
/// the meter's read pace while the overview, lines, live ripple, System or a Quick
/// Charge tab is shown or the trigger runs, ADC2 idle otherwise, and step the
/// Quick Charge trigger toward the request in force, whichever tab is shown.
/// The thermistor channel is included only for a System-page scan; every
/// other scan publishes `None` for temperature. Without a request it releases
/// D+/D−.
#[embassy_executor::task]
pub async fn line_task(mut adc: line_adc::LineAdc, mut trigger: qc_drive::Trigger) {
    let lines_sender = &LINE_VOLTAGES;
    let reference_sender = &ADC_REFERENCE;
    let temperature_sender = &TEMPERATURE;
    let status_sender = &QC_STATUS;
    let mut status = qc_drive::Status::Off;
    // After an edge storm, D− is not watched again before this.
    let mut listen_after = Instant::now();
    loop {
        let input = BUTTON_STATE.get();
        let request = input.and_then(button_logic::Input::qc_request);
        if dm_sniff::take_storm() {
            listen_after = Instant::now() + STORM_BACKOFF;
        }
        // Decode another device's FCP/SCP while this meter leaves D− alone.
        adc.listen(
            request.is_none()
                && matches!(status, qc_drive::Status::Off)
                && Instant::now() >= listen_after,
        );
        let show_temperature = input.is_some_and(|input| {
            matches!(
                input.page.view(),
                View::Detail {
                    page: Detail::System,
                    ..
                }
            )
        });
        // The trigger watches D− during its handshake. Ripple also needs a
        // current ADC2 reference, but it never takes ownership of that ADC.
        let scan = if request.is_some()
            || show_temperature
            || input.is_some_and(|input| {
                let view = input.page.view();
                view.shows_lines() || (matches!(view, View::Ripple) && !input.ripple_hold)
            }) {
            adc.read(show_temperature).await
        } else {
            None
        };
        let lines = scan.map(|(lines, _, _)| lines);
        lines_sender.send(lines);
        reference_sender.send(scan.map(|(_, reference, _)| reference));
        temperature_sender.send(
            scan.and_then(|(_, _, count)| count)
                .and_then(firmware_core::temperature::estimate_c),
        );
        // The trigger judges requests by the output, read here rather than
        // at the meter page's frame pace.
        let vbus_mv = match request.is_some() || trigger.single_wire_active() {
            true => read_meter(ina226::BUS_VOLTAGE)
                .await
                .filter(|_| !bus_failed())
                .map(|raw| u16::try_from(ina226::bus_millivolts(raw)).unwrap_or(u16::MAX)),
            false => None,
        };
        let now_ms = Instant::now().as_millis();
        let phase = input.and_then(|input| match input.settings.scan_checkpoint?.stage {
            CheckpointStage::Qc(phase) => Some(phase),
            _ => None,
        });
        // A cancellation during the ADC or I2C awaits wins over the old scan.
        if (phase.is_some() || matches!(request, Some(button_logic::QcTarget::Recover(_))))
            && BUTTON_STATE.get().and_then(button_logic::Input::qc_request) != request
        {
            continue;
        }
        let was_checking_divider = trigger.checking_divider();
        status = match trigger.update(now_ms, request, lines, vbus_mv, &mut adc, phase) {
            Ok(status) => status,
            Err(next) => {
                QC_PHASE.signal(next);
                QC_PHASE_HANDLED.wait().await;
                // Re-read the request, ADC and VBUS even after a slow rollover.
                continue;
            }
        };
        if let qc_drive::Status::Scp(
            attempt,
            terminal @ (single_wire_drive::Status::Detected(_)
            | single_wire_drive::Status::Failed(_)),
        ) = status
        {
            SCP_RESULT.send((attempt, terminal));
        }
        if let qc_drive::Status::Fcp(attempt, fcp) = status {
            FCP_RESULT.send_changed((attempt, fcp));
        }
        if let qc_drive::Status::Afc(attempt, afc) = status {
            AFC_RESULT.send_changed((attempt, afc));
        }
        status_sender.send(status);
        // Sample immediately after pulling D+ low. If D− is still high,
        // recheck at the faster line cadence rather than polling in a loop.
        if trigger.checking_divider() && !was_checking_divider {
            continue;
        }
        Timer::after(if trigger.fast_poll() {
            FAST_LINE_PERIOD
        } else {
            METER_READ_PERIOD
        })
        .await;
    }
}
