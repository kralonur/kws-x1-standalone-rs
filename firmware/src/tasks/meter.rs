//! Meter sampling, energy tracking, charging log writing and frame rendering.

use core::sync::atomic::Ordering;

use embassy_time::{Instant, Timer};
use firmware_core::buttons::{self as button_logic, Detail, MAX_TABS, Page, QcTarget, Tab, View};
use firmware_core::calibration::{Average, Calibration};
use firmware_core::charger_scan::{ChargerScan, RecoveryStatus};
use firmware_core::dcp::Driven;
use firmware_core::energy::{Totals, Tracker};
use firmware_core::power_history::{self, History};
use firmware_core::settings::{AfcFindings, EnergyMemory, FcpFindings, QcFindings, ScpFindings};
use single_wire_protocols::scp::Capabilities as ScpRatings;

use crate::bus::{
    ASYNC_READS, I2C_ERRORS, I2C_FAULT_STEP, I2C_LAST_CR1, I2C_LAST_CR4, I2C_LAST_SR, I2C3,
    bus_failed, read_meter,
};
#[cfg(any(feature = "pd-boot-diagnostic", feature = "cable-log"))]
use crate::flash_log;
#[cfg(feature = "flash-probe")]
use crate::flash_probe;
use crate::panel::{self, Orientation};
use crate::render::{self, Canvas, Counters, Frame};
#[cfg(feature = "cable-log")]
use crate::stall;
use crate::tasks::screen_orientation;
use crate::{
    ADC_REFERENCE, AFC_RESULT, ALIVE_A, ALIVE_B, BUTTON_STATE, CABLE_ASKED, CABLE_SVID_STORE,
    DETAIL_VIEW, FAULT, FCP_RESULT, FRAME_MS, IRQ_REG_FAILURES, LINE_VOLTAGES, METER_MEAN,
    METER_READ_PERIOD, METER_TICK_MS, ORIENTATION, PULSES, QC_STATUS, RIPPLE, SCP_RESULT,
    SETTINGS_SAVE, TEMPERATURE, WindowPeak, dm_sniff, energy_store, flash, framebuffer, ina226,
    latest_observation, logger, pd, protocol, qc_drive, reset_flags, single_wire_drive, stack_use,
    storage_diag, ui, with_observation,
};

/// The header for `page`: the shown group's tabs, written into `tabs`, and
/// where Left/Right move.
fn header(page: Page, passthrough: bool, tabs: &mut [Tab; MAX_TABS]) -> ui::Header<'_> {
    let Some(shown) = page.tab() else {
        return ui::Header::Settings;
    };
    let group = shown.group();
    let mut count = 0;
    let mut current = 0;
    for (slot, tab) in tabs.iter_mut().zip(group.available(passthrough)) {
        *slot = tab;
        if tab.same(shown) {
            current = count;
        }
        count += 1;
    }
    ui::Header::Tabs {
        tabs: &tabs[..count],
        current,
        group: group.position(passthrough),
        level: page.level(),
        passthrough,
    }
}

/// The latest observation as the detail pages show it, with the live bus
/// voltage and, in the logging builds, the previous boot's record.
fn detail_observation(raw_vbus: Option<u16>, calibration: Calibration) -> pd::Observation {
    let mut observation = latest_observation();
    #[cfg(feature = "pd-boot-diagnostic")]
    {
        observation.last_boot = flash_log::LAST.lock(|cell| cell.get());
    }
    // `cable-log`: the previous logged boot's last record, until this boot
    // starts its own cable query.
    #[cfg(feature = "cable-log")]
    if observation
        .spr
        .is_some_and(|spr| !spr.cable_active && spr.cable_report.is_none())
    {
        observation.last_boot = flash_log::LAST
            .lock(|cell| cell.get())
            .filter(|last| last.record.is_some());
    }
    if let Some(spr) = observation.spr.as_mut() {
        spr.vbus_live_mv = raw_vbus
            .filter(|_| !bus_failed())
            .map(|raw| calibration.millivolts(raw).min(u16::MAX as u32) as u16);
    }
    observation
}

/// Meter page values from the latest raw INA226 registers, calibrated;
/// `None` until both have been read and while the bus is latched.
fn reading(
    raw_v: Option<u16>,
    raw_i: Option<u16>,
    calibration: Calibration,
) -> Option<ui::Reading> {
    let (raw_v, raw_i) = (raw_v?, raw_i?);
    if bus_failed() {
        return None;
    }
    Some(ui::Reading {
        mv: calibration.millivolts(raw_v),
        ma: calibration.milliamps(raw_i),
    })
}

/// Keep the full PD snapshot off the meter loop's stack during rendering.
#[inline(never)]
fn overview_protocol(
    lines: Option<crate::line_adc::LineVoltages>,
    driven: Option<Driven>,
    qc: qc_drive::Status,
    findings: Option<QcFindings>,
    scp: Option<ScpFindings>,
    vbus_mv: Option<u32>,
) -> (ui::Protocol, Option<u8>) {
    let observation = latest_observation();
    let protocol = protocol::identify(&protocol::Sources {
        observation: &observation,
        lines,
        driven,
        qc,
        findings,
        scp,
        vbus_mv,
    });
    (protocol, pd::attached_cc(&observation))
}

/// How the PD side of the port stands for Quick Charge.
#[inline(never)]
fn latest_qc_mode(input: &button_logic::Input) -> ui::QcMode {
    if input.scan_restart_pending() {
        return ui::QcMode::ScanPending;
    }
    with_observation(qc_mode).unwrap_or(ui::QcMode::Plain)
}

#[inline(never)]
fn latest_offer(input: &button_logic::Input) -> ui::Offer {
    let mut offer = pd::offer(&latest_observation());
    if offer.quick_charge && input.scan_restart_pending() && offer.pd_notice.is_none() {
        offer.pd_notice = Some("Scan restart pending");
    }
    offer
}

fn qc_mode(observation: &pd::Observation) -> ui::QcMode {
    if observation.quick_charge {
        ui::QcMode::Silent
    } else if observation.spr.is_some() && observation.capabilities.is_some() {
        ui::QcMode::Pd
    } else {
        ui::QcMode::Plain
    }
}

/// How long the missing-upper notice sleeps between wakes; it never changes.
const UPPER_MISSING_IDLE_S: u64 = 3600;

#[derive(Default)]
pub struct ScpScan {
    pub findings: Option<ScpFindings>,
    pub ratings: Option<ScpRatings>,
}

#[embassy_executor::task]
pub async fn meter_task(
    mut backlight: crate::Backlight,
    // Legacy results carried into the full scan's PD/cable part.
    findings: (
        Option<QcFindings>,
        ScpScan,
        Option<FcpFindings>,
        Option<AfcFindings>,
    ),
    upper_installed: bool,
    saved: firmware_core::settings::Settings,
    mut energy_store: Option<energy_store::Store>,
    mut energy_save_status: energy_store::Status,
    // ADC1's clock in Hz for the nominal ripple timebase; `None` without a capture.
    ripple_clock_hz: Option<u32>,
) {
    let (mut qc_findings, mut carried_scp, mut carried_fcp, mut carried_afc) = findings;
    let fb = framebuffer();
    let mut input_updates = BUTTON_STATE.updates();
    let mut input = button_logic::Input {
        settings: saved,
        ..Default::default()
    };
    let mut energy_memory = saved.energy_memory;
    let totals = if energy_memory.seconds().is_some() {
        energy_store
            .as_ref()
            .map_or_else(Totals::default, energy_store::Store::totals)
    } else {
        Totals::default()
    };
    let mut energy = Tracker::new(totals);
    let mut energy_reset = input.energy_reset;
    let mut next_save = energy_memory
        .seconds()
        .map(|seconds| Instant::now() + embassy_time::Duration::from_secs(seconds));
    let mut dirty = true;
    // Last raw readings, `None` until the first read; a changed reading
    // redraws the meter page.
    let mut last_raw_v: Option<u16> = None;
    let mut last_raw_i: Option<u16> = None;
    let mut line_updates = LINE_VOLTAGES.updates();
    let mut lines = None;
    let mut temperature_updates = TEMPERATURE.updates();
    let mut temperature = None;
    let mut passive_lines = firmware_core::dcp::Passive::default();
    let mut driven = None;
    let mut ripple_updates = RIPPLE.updates();
    let mut ripple_reading: Option<firmware_core::ripple::Reading> = None;
    let mut reference_updates = ADC_REFERENCE.updates();
    let mut ripple_reference = None;
    let mut qc_updates = QC_STATUS.updates();
    let mut qc_status = qc_drive::Status::Off;
    let mut scp_updates = SCP_RESULT.updates();
    let mut scp_status = None;
    let mut fcp_updates = FCP_RESULT.updates();
    let mut fcp_status = None;
    let mut afc_updates = AFC_RESULT.updates();
    let mut afc_status = None;
    // Peaks follow the meter page's reads; a reset hold on the overview
    // clears them.
    let mut peaks = ui::Peaks::default();
    let mut peaks_reset = input.peaks_reset;
    // The overview's power graph samples every read, whatever the page; a
    // reset hold on the graph clears it.
    // In a static of its own, so it never passes through the stack.
    static POWER_HISTORY: embassy_sync::mutex::Mutex<
        embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
        History,
    > = embassy_sync::mutex::Mutex::new(History::new());
    let mut power_history = POWER_HISTORY.lock().await;
    let mut graph_reset = input.graph_reset;
    let mut average = Average::default();
    let mut backlight_percent = input.settings.brightness_percent();
    // Reads are paced by an absolute deadline, never by subtracting from an
    // `Instant` (embassy-time panics on underflow, e.g. `Instant::now() - 200ms`
    // right after boot). The first read is due one period late on purpose: the
    // first frame must be drawn *before* any bus traffic, so a bus problem can
    // never leave the display uninitialized.
    let mut next_read = Instant::now() + METER_READ_PERIOD;
    let mut orientation_updates = ORIENTATION.updates();
    let mut current_rotation = Orientation::Normal;
    let mut sensed_rotation = Orientation::Normal;
    let mut last_secs = u32::MAX;
    let mut overview = ui::Meter::default();
    let mut wire_mode = ui::QcMode::Plain;
    let detail_sender = &DETAIL_VIEW;
    let mut frame_time = WindowPeak::new(&FRAME_MS);
    let mut journal = logger::Writer::new();
    let mut snapshots = logger::Snapshots::new();

    // Without this build's upper region the pages would call the PD stack's
    // missing code: show only the notice.
    if !upper_installed {
        let frame = unsafe { &mut *(fb as *mut Frame) };
        render::clear(frame);
        ui::draw_upper_missing(&mut Canvas(frame, None));
        unsafe {
            panel::flush(fb, current_rotation).await;
        }
        loop {
            Timer::after_secs(UPPER_MISSING_IDLE_S).await;
        }
    }

    if saved.log_enabled {
        // Auto-resumed sessions use boot-relative time, including PD packets
        // buffered before the display was ready.
        journal.start(Instant::MIN.as_millis());
    }

    loop {
        let now = Instant::now();
        #[cfg(feature = "cable-log")]
        {
            stall::BEAT.fetch_add(1, Ordering::Relaxed);
            stall::ARMED.store(true, Ordering::Relaxed);
        }

        // The input task owns debounce/navigation, independently of this frame.
        if let Some(update) = input_updates.next() {
            let enabled = update.settings.log_enabled;
            if input.settings.log_enabled != enabled {
                if enabled {
                    journal.start(now.as_millis());
                } else {
                    journal.flush(now.as_millis(), false).await;
                }
            }
            if input.snapshot != update.snapshot {
                snapshots.request();
            }
            if input.logs_clear != update.logs_clear {
                journal
                    .clear(
                        enabled,
                        with_observation(|observation| observation.pc13_high) == Some(Some(true)),
                    )
                    .await;
            }
            if input.ripple_hold && !update.ripple_hold {
                // A resumed capture needs a fresh ADC2 reference, not the frozen one.
                ripple_reference = None;
            }
            input = update;
            // A fresh QC result supersedes the previous boot's full scan.
            // Keep this invalidation after cancellation too: falling back
            // must not resurrect single-wire results the rescan discarded.
            if input.settings.qc_findings.is_some() {
                carried_scp = ScpScan::default();
                carried_fcp = None;
                carried_afc = None;
            }
            dirty = true;
        }
        if logger::FLUSH_FOR_RESTART.try_take().is_some() {
            journal.flush(now.as_millis(), true).await;
            logger::RESTART_READY.signal(());
            dirty = true;
        }
        let page = input.page;
        let view = match input.not_ready {
            Some(_) => View::Probe,
            None => page.view(),
        };
        let mut save_energy = false;
        // Previewing intervals must not write checkpoints on every arrow tap.
        if !matches!(
            view,
            View::Settings(button_logic::SettingsFocus::EnergyMemory)
        ) && input.settings.energy_memory != energy_memory
        {
            energy_memory = input.settings.energy_memory;
            next_save = energy_memory
                .seconds()
                .map(|seconds| now + embassy_time::Duration::from_secs(seconds));
            save_energy = energy_memory.seconds().is_some();
        }
        if input.energy_reset != energy_reset {
            energy_reset = input.energy_reset;
            energy.reset();
            save_energy = energy_memory.seconds().is_some();
        }
        if input.peaks_reset != peaks_reset {
            peaks_reset = input.peaks_reset;
            peaks = ui::Peaks::default();
        }
        if input.graph_reset != graph_reset {
            graph_reset = input.graph_reset;
            power_history.clear();
        }
        let percent = if input.screen_off {
            0
        } else {
            input.settings.brightness_percent()
        };
        if percent != backlight_percent {
            backlight_percent = percent;
            // The channel and percentage are valid by construction; on an
            // error the previous level simply stays.
            crate::set_backlight(&mut backlight, percent).ok();
        }

        // `tilt_task` owns the sensed orientation (it flipped and reconfigured
        // the sensor); this task follows it unless the settings lock one.
        if let Some(tilted) = orientation_updates.next() {
            sensed_rotation = tilted;
        }
        let rotation_now = screen_orientation(input.settings.rotation, sensed_rotation);
        if rotation_now != current_rotation {
            // Only the display task changes MADCTL, before its matching RASET.
            unsafe {
                panel::set_orientation(rotation_now).await;
            }
            current_rotation = rotation_now;
            dirty = true;
        }

        let mut changed = false;
        // Energy sampling is independent of the page. Keep the existing peak
        // updates and redraw decisions limited to their live-value pages.
        let reads_current = matches!(
            view,
            View::Overview | View::Fixed { .. } | View::Pps(_) | View::Avs { .. }
        ) || view.quick_charge();
        let pd_details = matches!(
            view,
            View::Detail {
                page: Detail::Pd,
                ..
            }
        );
        let calibrating = matches!(
            view,
            View::Settings(button_logic::SettingsFocus::Calibrate(_))
        );
        if now >= next_read {
            next_read = now + METER_READ_PERIOD;
            let raw_v = read_meter(ina226::BUS_VOLTAGE).await;
            let raw_i = read_meter(ina226::CURRENT).await;
            changed |= (reads_current || pd_details || calibrating || matches!(view, View::Ripple))
                && (raw_v != last_raw_v || raw_i != last_raw_i);
            changed |= pd_details;
            last_raw_v = raw_v;
            last_raw_i = raw_i;
            let sample = reading(raw_v, raw_i, input.settings.calibration);
            crate::METER_VBUS.send((now, sample.map(|r| r.mv)));
            // The calibration steps take the raw readings' average.
            match (raw_v, raw_i) {
                (Some(raw_v), Some(raw_i)) if !bus_failed() => average.add(raw_v, raw_i),
                _ => average.clear(),
            }
            METER_MEAN.send(average.mean());
            let read_ms = Instant::now().as_millis();
            let old = journal.message();
            journal.sample(read_ms, sample.map(|r| (r.mv, r.ma))).await;
            dirty |= old != journal.message();
            energy.sample(
                read_ms,
                sample.map(|reading| (reading.mv, reading.ma)),
                input.settings.timer_mode,
            );
            power_history.sample(
                read_ms,
                sample.map(|reading| power_history::Sample {
                    mv: u16::try_from(reading.mv).unwrap_or(u16::MAX),
                    ma: u16::try_from(reading.ma.unsigned_abs()).unwrap_or(u16::MAX),
                    mw: reading.mw(),
                }),
            );
            // The graph's readings count toward the overview's peaks.
            if (reads_current || matches!(view, View::Graph(_)))
                && let Some(reading) = sample
            {
                peaks.update(reading);
            }
        }

        if energy_memory.seconds().is_some()
            && (save_energy || next_save.is_some_and(|deadline| Instant::now() >= deadline))
        {
            // No I2C transaction may be suspended by the flash erase. Saving
            // happens before starting the next panel DMA, whose last flush
            // completed in the preceding loop.
            let _bus = I2C3.lock().await;
            // Turned on since boot, which left the stock firmware's counter alone.
            if save_energy && energy_save_status == energy_store::Status::Occupied {
                (energy_store, energy_save_status) = energy_store::open(true);
            }
            energy_save_status = match energy_store.as_mut() {
                None => energy_save_status,
                Some(store) => {
                    if store.save(energy.totals) {
                        energy_store::Status::Ready
                    } else {
                        energy_store::Status::SaveFailed
                    }
                }
            };
            next_save = energy_memory
                .seconds()
                .map(|seconds| Instant::now() + embassy_time::Duration::from_secs(seconds));
            dirty |= matches!(view, View::Energy);
        }

        while let Ok(transaction) = dm_sniff::TRANSACTIONS.try_receive() {
            passive_lines.decoded(&transaction);
        }
        let mut line_scanned = false;
        if let Some(update) = line_updates.next() {
            lines = update;
            line_scanned = true;
            changed |= view.shows_lines();
        }
        if let Some(update) = temperature_updates.next() {
            temperature = update;
        }
        // Freeze the reference together with the capture, so supply updates
        // cannot change held statistics. Drain in-flight updates without using
        // them; bus V/A above remain live, even while the trace is held.
        if let Some(update) = reference_updates.next()
            && !input.ripple_hold
        {
            ripple_reference = update;
            changed |= matches!(view, View::Ripple);
        }
        if let Some(update) = ripple_updates.next()
            && !input.ripple_hold
        {
            ripple_reading = update;
            changed |= matches!(view, View::Ripple);
        }
        if let Some(update) = scp_updates.next() {
            scp_status = Some(update);
            dirty = true;
        }
        if let Some(update) = fcp_updates.next() {
            fcp_status = Some(update);
            dirty |= matches!(view, View::Fcp { .. });
        }
        if let Some(update) = afc_updates.next() {
            afc_status = Some(update);
            dirty |= matches!(view, View::Afc { .. });
        }
        if let Some(update) = qc_updates.next() {
            qc_status = update;
            qc_findings = match update {
                qc_drive::Status::Detected(report) => Some(QcFindings::Detected(report)),
                qc_drive::Status::Failed(failure) => Some(QcFindings::Failed(failure)),
                _ => qc_findings,
            };
            changed |= view.quick_charge();
        }
        if !matches!(qc_status, qc_drive::Status::Off) {
            passive_lines.reset();
            if driven.take().is_some() {
                dirty |= matches!(view, View::Overview);
            }
        } else if line_scanned {
            let vbus_mv = reading(last_raw_v, last_raw_i, input.settings.calibration).map(|r| r.mv);
            let next = match lines {
                Some(lines) => {
                    passive_lines.update(now.as_millis(), lines.dp_mv, lines.dm_mv, vbus_mv)
                }
                None => {
                    passive_lines.idle();
                    None
                }
            };
            if next != driven {
                driven = next;
                dirty |= matches!(view, View::Overview);
            }
        }

        let secs = now.as_secs() as u32;
        let pulses = PULSES.load(Ordering::Relaxed);
        // A latched bus turns the heartbeat dot red on the meter page.
        let pulse_now = if bus_failed() {
            FAULT
        } else if pulses & 1 != 0 {
            ALIVE_A
        } else {
            ALIVE_B
        };
        // Once a second, redraw what changes without a signal: the PD
        // observation, the System screen's counters and timings.
        if secs != last_secs {
            last_secs = secs;
            dirty = true;
        }
        if matches!(view, View::Overview) {
            changed |= pulses != overview.pulses || pulse_now != overview.alive;
        }

        // Live publications can leave the displayed values unchanged. Never
        // discard a forced redraw (input, snapshot, dedicated result or timer).
        if dirty || changed {
            match view {
                View::Fcp { .. } | View::Afc { .. } => {
                    // Only the PD mode is shared with the generic live data.
                    let mode = latest_qc_mode(&input);
                    dirty |= mode != wire_mode;
                    wire_mode = mode;
                }
                View::Overview => {
                    let reading = reading(last_raw_v, last_raw_i, input.settings.calibration);
                    let (protocol, cc) = overview_protocol(
                        lines,
                        driven,
                        qc_status,
                        qc_findings,
                        input.settings.scp_findings.or(carried_scp.findings),
                        reading.map(|reading| reading.mv),
                    );
                    let next = ui::Meter {
                        reading,
                        peaks,
                        protocol,
                        cc,
                        flipped: current_rotation == Orientation::Inverted,
                        alive: pulse_now,
                        pulses,
                        reset_hold: input.reset_hold,
                    };
                    if dirty || next != overview {
                        overview = next;
                        dirty = true;
                    }
                }
                _ => dirty = true,
            }
        }
        if dirty {
            dirty = false;
            // SAFETY: this task is the sole framebuffer owner.
            let frame = unsafe { &mut *(fb as *mut Frame) };
            let mut tabs = [Tab::default(); MAX_TABS];
            let header = header(page, input.passthrough, &mut tabs);
            render::clear(frame);
            let snapshot = snapshots.begin(page, input.passthrough, secs);
            let canvas = &mut Canvas(frame, snapshot);
            if let Some(detail_view) = draw_view(
                canvas,
                &header,
                view,
                &FrameState {
                    page,
                    input: &input,
                    last_raw_v,
                    last_raw_i,
                    overview: &overview,
                    wire_mode,
                    power_history: &power_history,
                    energy_totals: energy.totals,
                    energy_memory,
                    energy_save_status,
                    lines,
                    temperature,
                    ripple_reading: ripple_reading.as_ref(),
                    ripple_reference,
                    ripple_clock_hz,
                    qc_status: match input.not_ready {
                        Some(number) => qc_drive::Status::NotReady {
                            number,
                            skip: input.scan.can_skip(),
                        },
                        None => qc_status,
                    },
                    qc_findings,
                    carried_scp: &carried_scp,
                    carried_fcp,
                    carried_afc,
                    scp_status,
                    fcp_status,
                    afc_status,
                    journal: &journal,
                },
            ) {
                detail_sender.send_changed(detail_view);
            }
            snapshots.finish(frame, secs);
            let frame_start = Instant::now();
            unsafe {
                panel::flush(fb, current_rotation).await;
            }
            frame_time.add(Instant::now(), frame_start.elapsed().as_millis() as u32);
        }

        Timer::after_millis(METER_TICK_MS).await;
    }
}

/// Snapshot of meter-task state needed to render a single frame.
struct FrameState<'a> {
    page: Page,
    input: &'a button_logic::Input,
    last_raw_v: Option<u16>,
    last_raw_i: Option<u16>,
    overview: &'a ui::Meter,
    wire_mode: ui::QcMode,
    power_history: &'a History,
    energy_totals: Totals,
    energy_memory: EnergyMemory,
    energy_save_status: energy_store::Status,
    lines: Option<crate::line_adc::LineVoltages>,
    temperature: Option<i16>,
    ripple_reading: Option<&'a firmware_core::ripple::Reading>,
    ripple_reference: Option<u16>,
    ripple_clock_hz: Option<u32>,
    qc_status: qc_drive::Status,
    qc_findings: Option<QcFindings>,
    carried_scp: &'a ScpScan,
    carried_fcp: Option<FcpFindings>,
    carried_afc: Option<AfcFindings>,
    scp_status: Option<(u8, single_wire_drive::Status)>,
    fcp_status: Option<(u8, single_wire_drive::Status)>,
    afc_status: Option<(u8, single_wire_drive::Status)>,
    journal: &'a logger::Writer,
}

/// Render the current page onto `canvas`. Returns the updated detail list
/// bounds when a detail page was drawn.
fn draw_view(
    canvas: &mut Canvas<'_>,
    header: &ui::Header<'_>,
    view: View,
    state: &FrameState<'_>,
) -> Option<(Detail, ui::ListView)> {
    let input = state.input;
    if matches!(input.scan, ChargerScan::AwaitRelease) {
        ui::draw_scan_start(canvas, header);
        return None;
    }
    let last_raw_v = state.last_raw_v;
    let last_raw_i = state.last_raw_i;
    let lines = state.lines;
    let qc_status = state.qc_status;
    let qc_findings = state.qc_findings;
    let carried_scp = state.carried_scp;
    let scp_status = state.scp_status;
    let fcp_status = state.fcp_status;
    let afc_status = state.afc_status;
    match view {
        View::Overview => {
            ui::draw_meter(canvas, header, state.overview);
            if let Some(badge) = state.journal.badge(input.settings.log_enabled) {
                ui::logger::draw_recording_badge(canvas, badge);
            }
            None
        }
        View::Graph(focus) => {
            ui::draw_graph(
                canvas,
                header,
                state.power_history,
                input.graph_trace,
                input.graph_window,
                focus,
                input.reset_hold,
            );
            None
        }
        View::Energy => {
            ui::draw_energy(
                canvas,
                header,
                state.energy_totals,
                state.energy_memory,
                state.energy_save_status,
                input.reset_hold,
            );
            None
        }
        View::Lines => {
            ui::draw_lines(canvas, header, lines);
            None
        }
        View::Ripple => {
            ui::draw_ripple(
                canvas,
                header,
                &ui::Ripple {
                    reading: state.ripple_reading,
                    reference: state.ripple_reference,
                    bus: reading(last_raw_v, last_raw_i, input.settings.calibration),
                    hold: input.ripple_hold,
                    timebase: input.ripple_timebase,
                    clock_hz: state.ripple_clock_hz,
                    scale: input.ripple_scale,
                    focus: match state.page {
                        Page::Open(button_logic::Open::Ripple(focus)) => Some(focus),
                        _ => None,
                    },
                },
            );
            None
        }
        View::Scp { probing } => {
            let result = scp_status
                .filter(|(attempt, _)| *attempt == input.scp_attempt)
                .map(|(_, status)| status);
            ui::draw_scp(
                canvas,
                header,
                &ui::Scp {
                    probing,
                    mode: latest_qc_mode(input),
                    findings: input.settings.scp_findings.or(carried_scp.findings),
                    hold_to_rescan: input.settings.scp_findings.is_some(),
                    status: match qc_status {
                        qc_drive::Status::Scp(attempt, status) if attempt == input.scp_attempt => {
                            Some(status)
                        }
                        _ => result,
                    },
                    selection: input.scp_selection,
                    focus: match input.page {
                        Page::Open(button_logic::Open::ScpSet(focus)) => Some(focus),
                        _ => None,
                    },
                    active: matches!(input.trigger, Some(QcTarget::ScpOutput { .. })),
                    reading: reading(last_raw_v, last_raw_i, input.settings.calibration),
                },
            );
            None
        }
        View::Fcp { probing, preview } => {
            ui::draw_fcp(
                canvas,
                header,
                &ui::Fcp {
                    mode: state.wire_mode,
                    probing,
                    preview,
                    adapter: input.fcp_adapter,
                    request: match input.trigger {
                        Some(QcTarget::FcpOutput { mv, .. }) => Some(mv),
                        _ => None,
                    },
                    status: fcp_status
                        .filter(|(attempt, _)| *attempt == input.fcp_attempt)
                        .map(|(_, status)| status),
                },
            );
            None
        }
        View::Afc { probing, preview } => {
            let status = afc_status
                .filter(|(attempt, _)| *attempt == input.afc_attempt)
                .map(|(_, status)| status);
            ui::draw_afc(
                canvas,
                header,
                &ui::Afc {
                    mode: state.wire_mode,
                    probing,
                    preview,
                    levels: input.afc_adapter.map(|_| ui::AFC_LEVELS_MV),
                    request: match (input.trigger, status) {
                        (Some(QcTarget::AfcOutput { mv, .. }), _) => Some(mv),
                        (_, Some(single_wire_drive::Status::Output { output, .. })) if probing => {
                            Some(output.millivolts())
                        }
                        _ => None,
                    },
                    status,
                },
            );
            None
        }
        View::Qc2(preview) => {
            let mode = latest_qc_mode(input);
            ui::draw_qc2(
                canvas,
                header,
                &ui::Qc2 {
                    preview,
                    request: input.trigger.and_then(QcTarget::volts),
                    mode,
                    status: qc_status,
                    qc: input.qc,
                },
            );
            None
        }
        View::Probe => {
            ui::draw_probe(canvas, header, qc_status);
            None
        }
        View::Qc3 { adjusting } => {
            let mode = latest_qc_mode(input);
            ui::draw_qc3(
                canvas,
                header,
                &ui::Qc3 {
                    target_mv: input.trigger.and_then(QcTarget::steps),
                    adjusting,
                    mode,
                    status: qc_status,
                    qc: input.qc,
                    lines,
                    reading: reading(last_raw_v, last_raw_i, input.settings.calibration),
                },
            );
            None
        }
        View::Fixed { choosing } => {
            ui::draw_fixed(canvas, header, &latest_offer(input), choosing);
            None
        }
        View::Pps(focus) => {
            ui::draw_pps(
                canvas,
                header,
                &latest_offer(input),
                focus,
                reading(last_raw_v, last_raw_i, input.settings.calibration),
            );
            None
        }
        View::Avs { adjusting } => {
            ui::draw_avs(
                canvas,
                header,
                &latest_offer(input),
                adjusting,
                reading(last_raw_v, last_raw_i, input.settings.calibration),
            );
            None
        }
        View::Settings(button_logic::SettingsFocus::Calibrate(wizard)) => {
            ui::draw_calibration(
                canvas,
                header,
                &wizard,
                reading(last_raw_v, last_raw_i, wizard.pending),
            );
            None
        }
        View::Settings(button_logic::SettingsFocus::Logs(focus)) => {
            let blocker = if focus == button_logic::LogFocus::Clear {
                button_logic::log_clear_blocker(input.settings.log_enabled, input.passthrough)
            } else {
                None
            };
            ui::logger::draw_menu(
                canvas,
                header,
                focus,
                input.settings.log_enabled,
                blocker.unwrap_or(state.journal.message()),
                SETTINGS_SAVE.get().unwrap_or_default(),
                input.reset_hold,
            );
            None
        }
        View::Settings(focus) => {
            ui::draw_settings(
                canvas,
                header,
                input.settings,
                focus,
                SETTINGS_SAVE.get().unwrap_or_default(),
                input.reset_hold,
            );
            None
        }
        View::Detail {
            page: detail,
            top,
            scrolling,
        } => {
            let observation = detail_observation(last_raw_v, input.settings.calibration);
            let scan_pending = input.scan_restart_pending();
            let view = match detail {
                Detail::Pd => {
                    // Offer the scan only when holding OK starts one.
                    let no_scan = scan_pending || !pd::can_scan_port(&observation);
                    ui::draw_detail(
                        canvas,
                        header,
                        detail,
                        &mut core::iter::once(pd::lines(&observation))
                            .chain(pd::startup_lines(&observation))
                            .chain(pd::caps_lines(&observation))
                            .map(pd::widen)
                            .chain(
                                (0..pd::port_sections(&observation))
                                    .map(|section| pd::port_lines(&observation, section, no_scan)),
                            ),
                        top,
                        scrolling,
                        no_scan,
                    )
                }
                Detail::Charger => {
                    // Replace the PD sections on a reset timeout. Only a
                    // scan returning from silent mode has results to keep.
                    let restart = pd::scan_restart_lines(&observation, input.settings.next_boot);
                    let before_scan = restart.is_some() && !observation.quick_charge;
                    let partner = if restart.is_some() {
                        1
                    } else {
                        pd::partner_sections(&observation)
                    };
                    let offer = partner.min(pd::CAPABILITY_SECTIONS);
                    let mode = qc_mode(&observation);
                    // A running scan shows only what it found so far.
                    let scanning = input.wire_scanning();
                    let (scp, scp_ratings) = if scanning || input.settings.scp_findings.is_some() {
                        (input.settings.scp_findings, input.settings.scp_ratings)
                    } else {
                        (carried_scp.findings, carried_scp.ratings)
                    };
                    let fcp = if scanning {
                        input.settings.fcp_findings
                    } else {
                        input.settings.fcp_findings.or(state.carried_fcp)
                    };
                    let afc = if scanning {
                        input.settings.afc_findings
                    } else {
                        input.settings.afc_findings.or(state.carried_afc)
                    };
                    let qc = input.settings.qc_findings.or(qc_findings);
                    let qc_sections = ui::qc_charger_sections(qc);
                    let scp_section = offer + qc_sections;
                    let fcp_section = scp_section + 1;
                    let afc_section = fcp_section + 1;
                    // Show a failed return to 5 V on the first screen,
                    // without duplicating the section in the list or snapshot.
                    let warning = afc
                        .filter(|f| !before_scan && f.restore_failed())
                        .map(|_| afc_section);
                    let count = if before_scan {
                        1
                    } else {
                        partner + qc_sections + 3
                    };
                    let interrupted = input.interrupted_scan.map(|checkpoint| {
                        pd::interrupted_scan_lines(checkpoint, reset_flags(), input)
                    });
                    let notices = u32::from(interrupted.is_some());
                    ui::draw_detail(
                        canvas,
                        header,
                        detail,
                        &mut (0..notices + count).map(|index| {
                            let Some(index) = index.checked_sub(notices) else {
                                return interrupted.unwrap_or([[b' '; 24]; 8]);
                            };
                            let section = match warning {
                                Some(first) if index == 0 => first,
                                Some(first) if index <= first => index - 1,
                                _ => index,
                            };
                            if section < offer {
                                restart.unwrap_or_else(|| {
                                    pd::partner_lines(&observation, section, scan_pending)
                                })
                            } else if section < scp_section {
                                // The interrupted scan's notice has the hint already.
                                let hinted = scan_pending || input.interrupted_scan.is_some();
                                ui::qc_charger_lines(qc, mode, section - offer, hinted)
                            } else if section == scp_section {
                                ui::scp_charger_lines(
                                    scp,
                                    scp_ratings,
                                    scp_status
                                        .filter(|(attempt, _)| *attempt == input.scp_attempt)
                                        .map(|(_, status)| status),
                                )
                            } else if section == fcp_section {
                                ui::fcp_charger_lines(
                                    fcp,
                                    input.fcp_adapter,
                                    fcp_status
                                        .filter(|(attempt, _)| *attempt == input.fcp_attempt)
                                        .map(|(_, status)| status),
                                )
                            } else if section == afc_section {
                                ui::afc_charger_lines(
                                    afc,
                                    afc_status
                                        .filter(|(attempt, _)| *attempt == input.afc_attempt)
                                        .map(|(_, status)| status),
                                )
                            } else {
                                pd::partner_lines(
                                    &observation,
                                    section - qc_sections - 3,
                                    scan_pending,
                                )
                            }
                        }),
                        if before_scan { 0 } else { top },
                        scrolling,
                        scan_pending
                            || input.release_keys
                            || input.recovery == RecoveryStatus::WaitingForPort,
                    )
                }
                Detail::Cable => ui::draw_detail(
                    canvas,
                    header,
                    detail,
                    &mut (0..pd::cable_sections(&observation)).map(|section| {
                        let svid = pd::cable_svid_index(&observation, section).and_then(|index| {
                            firmware_core::pd_svids::Store::at(&CABLE_SVID_STORE, index)
                        });
                        pd::cable_lines(
                            &observation,
                            section,
                            svid,
                            &CABLE_SVID_STORE,
                            CABLE_ASKED.load(Ordering::Relaxed),
                        )
                    }),
                    top,
                    scrolling,
                    false,
                ),
                Detail::System => {
                    let (stack_peak, stack_size) = stack_use();
                    let counters = Counters {
                        step: I2C_FAULT_STEP.load(Ordering::Relaxed),
                        sr: I2C_LAST_SR.load(Ordering::Relaxed),
                        cr1: I2C_LAST_CR1.load(Ordering::Relaxed),
                        cr4: I2C_LAST_CR4.load(Ordering::Relaxed),
                        stack_peak,
                        stack_size,
                        reg_failures: IRQ_REG_FAILURES.load(Ordering::Relaxed),
                        errors: I2C_ERRORS.load(Ordering::Relaxed),
                        reads: ASYNC_READS.load(Ordering::Relaxed),
                        reset_flags: reset_flags(),
                        serial: flash::serial(),
                        temperature: state.temperature,
                    };
                    let sections =
                        render::system_lines(counters, bus_failed(), env!("CARGO_PKG_VERSION"))
                            .into_iter()
                            .chain([storage_diag::lines()]);
                    let sections =
                        sections.chain(core::iter::once_with(|| state.journal.system_lines()));
                    #[cfg(feature = "flash-probe")]
                    let sections = sections.chain([flash_probe::lines()]);
                    let mut sections = sections;
                    ui::draw_detail(canvas, header, detail, &mut sections, top, scrolling, false)
                }
            };
            Some((detail, view))
        }
    }
}
