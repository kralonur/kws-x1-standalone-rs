//! ADC2 line-voltage/reference/temperature scanning and legacy trigger stepping.

use embassy_time::{Instant, Timer};
use firmware_core::buttons::{self as button_logic, Detail, View};

use crate::bus::{bus_failed, read_meter};
use crate::{
    ADC_REFERENCE, AFC_RESULT, BUTTON_STATE, FCP_RESULT, LINE_VOLTAGES, METER_READ_PERIOD,
    QC_STATUS, SCP_RESULT, SCP_STEP_PERIOD, STORM_BACKOFF, TEMPERATURE, dm_sniff, ina226, line_adc,
    qc_drive, single_wire_drive,
};

// ADC2 is independent of the protocol build. Keep the same cadence and
// gating for D+/D-, temperature and RIPPLE's voltage reference.
async fn scan(
    adc: &mut line_adc::LineAdc,
    input: Option<button_logic::Input>,
    requested: bool,
) -> Option<line_adc::LineVoltages> {
    let lines_sender = LINE_VOLTAGES.sender();
    let reference_sender = ADC_REFERENCE.sender();
    let temperature_sender = TEMPERATURE.sender();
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
    let scan = if requested
        || show_temperature
        || input.is_some_and(|input| {
            let view = input.page.view();
            view.shows_lines() || view == View::Ripple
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
    lines
}

// A separate future keeps the handshake states (including await points
// inside I2C transactions) out of both the task pool and the binary.
#[cfg(feature = "pd-only")]
#[embassy_executor::task]
pub async fn passive_line_task(mut adc: line_adc::LineAdc) {
    loop {
        scan(&mut adc, BUTTON_STATE.try_get(), false).await;
        Timer::after(METER_READ_PERIOD).await;
    }
}

/// Scan the line voltages, reference and experimental thermistor estimate at
/// the meter's read pace while the overview, lines, ripple, System or a Quick
/// Charge tab is shown or the trigger runs, ADC2 idle otherwise, and step the
/// Quick Charge trigger toward the request in force, whichever tab is shown.
/// The thermistor channel is included only for a System-page scan; every
/// other scan publishes `None` for temperature. Without a request it releases
/// D+/D−.
#[cfg_attr(not(feature = "pd-only"), embassy_executor::task)]
#[cfg_attr(feature = "pd-only", allow(dead_code))]
pub async fn line_task(mut adc: line_adc::LineAdc, mut trigger: qc_drive::Trigger) {
    let status_sender = QC_STATUS.sender();
    let mut status = qc_drive::Status::Off;
    // After an edge storm, D− is not watched again before this.
    let mut listen_after = Instant::now();
    loop {
        let input = BUTTON_STATE.try_get();
        let request = input.and_then(button_logic::Input::qc_request);
        if dm_sniff::take_storm() {
            listen_after = Instant::now() + STORM_BACKOFF;
        }
        // Decode another device's FCP/SCP while this meter leaves D− alone.
        adc.listen(
            request.is_none() && status == qc_drive::Status::Off && Instant::now() >= listen_after,
        );
        let lines = scan(&mut adc, input, request.is_some()).await;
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
        status = trigger.update(now_ms, request, lines, vbus_mv, &mut adc);
        if let qc_drive::Status::Scp(
            attempt,
            terminal @ (single_wire_drive::Status::Detected(_)
            | single_wire_drive::Status::Failed(_)),
        ) = status
        {
            SCP_RESULT.sender().send((attempt, terminal));
        }
        if let qc_drive::Status::Fcp(attempt, fcp) = status {
            FCP_RESULT.sender().send_if_modified(|current| {
                let changed = *current != Some((attempt, fcp));
                *current = Some((attempt, fcp));
                changed
            });
        }
        if let qc_drive::Status::Afc(attempt, afc) = status {
            AFC_RESULT.sender().send_if_modified(|current| {
                let changed = *current != Some((attempt, afc));
                *current = Some((attempt, afc));
                changed
            });
        }
        status_sender.send(status);
        Timer::after(if trigger.single_wire_busy() {
            SCP_STEP_PERIOD
        } else {
            METER_READ_PERIOD
        })
        .await;
    }
}
