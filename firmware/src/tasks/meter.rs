//! Meter sampling, energy tracking, charging log writing and frame rendering.

use core::sync::atomic::Ordering;

use embassy_time::{Instant, Timer};
use embedded_graphics::pixelcolor::Rgb565;
use firmware_core::buttons::{self as button_logic, Detail, MAX_TABS, Page, QcTarget, Tab, View};
use firmware_core::calibration::{Average, Calibration};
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
#[cfg(feature = "charging-logs")]
use crate::logger;
use crate::panel::{self, Orientation};
use crate::render::{self, Canvas, Counters, Frame};
#[cfg(feature = "cable-log")]
use crate::stall;
use crate::tasks::screen_orientation;
use crate::{
    ADC_REFERENCE, AFC_RESULT, ALIVE_A, ALIVE_B, BUTTON_STATE, CABLE_ASKED, CABLE_SVID_STORE,
    DETAIL_VIEW, FAULT, FCP_RESULT, FRAME_MS, IRQ_REG_FAILURES, LINE_VOLTAGES, METER_MEAN,
    METER_READ_PERIOD, METER_TICK_MS, ORIENTATION, PULSES, QC_STATUS, RIPPLE, SCP_RESULT,
    SETTINGS_SAVE, TEMPERATURE, WindowPeak, backlight_compare, dm_sniff, energy_store, flash,
    framebuffer, ina226, latest_observation, pd, protocol, qc_drive, reset_flags,
    single_wire_drive, stack_use, storage_diag, ui,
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

/// How the PD side of the port stands for Quick Charge.
#[inline(never)]
fn latest_qc_mode() -> ui::QcMode {
    qc_mode(&latest_observation())
}

#[inline(never)]
fn latest_offer() -> ui::Offer {
    pd::offer(&latest_observation())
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
    mut backlight: hc32f460_hal::pwm::TimerA4Pwm,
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
    let mut input_updates = BUTTON_STATE.anon_receiver();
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
    let mut graph_pixel = 0;
    // Last raw readings, `None` until the first read; a changed reading
    // redraws the meter page.
    let mut last_raw_v: Option<u16> = None;
    let mut last_raw_i: Option<u16> = None;
    let mut line_updates = LINE_VOLTAGES.anon_receiver();
    let mut lines = None;
    let mut temperature_updates = TEMPERATURE.anon_receiver();
    let mut temperature = None;
    let mut passive_lines = firmware_core::dcp::Passive::default();
    let mut driven = None;
    let mut ripple_updates = RIPPLE.anon_receiver();
    let mut ripple_reading: Option<firmware_core::ripple::Reading> = None;
    let mut reference_updates = ADC_REFERENCE.anon_receiver();
    let mut ripple_reference = None;
    #[cfg(not(feature = "charging-logs"))]
    let mut digits = ui::Digits::default();
    let mut qc_updates = (!cfg!(feature = "pd-only")).then(|| QC_STATUS.anon_receiver());
    let mut qc_status = qc_drive::Status::Off;
    let mut scp_updates = (!cfg!(feature = "pd-only")).then(|| SCP_RESULT.anon_receiver());
    let mut scp_status = None;
    let mut fcp_updates = (!cfg!(feature = "pd-only")).then(|| FCP_RESULT.anon_receiver());
    let mut fcp_status = None;
    let mut afc_updates = (!cfg!(feature = "pd-only")).then(|| AFC_RESULT.anon_receiver());
    let mut afc_status = None;
    // Peaks follow the meter page's reads; a reset hold on the overview
    // clears them.
    let mut peaks = ui::Peaks::default();
    let mut peaks_reset = input.peaks_reset;
    // The overview's power graph samples every read, whatever the page; a
    // reset hold on the graph clears it.
    let mut power_history = History::default();
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut session = firmware_core::lab::Session::default();
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut session_reset = 0;
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut last_key = Instant::now();
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut pending_key = None;
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    let mut key_ms = None;
    #[cfg(not(feature = "charging-logs"))]
    let mut csv = crate::csv_lite::Writer::default();
    #[cfg(not(feature = "charging-logs"))]
    let mut graph_readout = power_history::GraphReadout::default();
    #[cfg(not(feature = "charging-logs"))]
    let mut frozen = power_history::Frozen::default();
    #[cfg(not(feature = "charging-logs"))]
    let mut dips = firmware_core::dips::Detector::default();
    #[cfg(not(feature = "charging-logs"))]
    let mut dips_reset = input.dips_reset;
    let mut graph_reset = input.graph_reset;
    let mut average = Average::default();
    let mut brightness = input.settings.brightness;
    // Reads are paced by an absolute deadline, never by subtracting from an
    // `Instant` (embassy-time panics on underflow, e.g. `Instant::now() - 200ms`
    // right after boot). The first read is due one period late on purpose: the
    // first frame must be drawn *before* any bus traffic, so a bus problem can
    // never leave the display uninitialized.
    let mut next_read = Instant::now() + METER_READ_PERIOD;
    let mut orientation_updates = ORIENTATION.anon_receiver();
    let mut current_rotation = Orientation::Normal;
    let mut sensed_rotation = Orientation::Normal;
    let mut last_secs = u32::MAX;
    let mut last_pulse = None;
    let detail_sender = DETAIL_VIEW.sender();
    let mut frame_time = WindowPeak::new(&FRAME_MS);
    #[cfg(feature = "charging-logs")]
    let mut journal = logger::Writer::new();
    #[cfg(feature = "charging-logs")]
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

    #[cfg(feature = "charging-logs")]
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
        if let Some(update) = input_updates.try_changed() {
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            {
                let key = super::KEY_AT.swap(0, Ordering::Relaxed);
                if key != 0 {
                    pending_key = Some(key);
                    last_key = Instant::now();
                }
            }
            #[cfg(not(feature = "charging-logs"))]
            if input.csv_toggle != update.csv_toggle {
                csv.toggle(now.as_millis());
            }
            #[cfg(feature = "charging-logs")]
            {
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
                        .clear(enabled, latest_observation().pc13_high == Some(true))
                        .await;
                }
            }
            // The graph changes trace on release. Press alone has no visual
            // effect and an extra redraw here delays the next button poll.
            // Compare all other fields so holds, repeats and chords still draw.
            if matches!(update.page.view(), View::Graph(_)) {
                input.pressed = update.pressed;
            }
            dirty |= input != update;
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            if update.pressed != 0 || update.page != input.page {
                last_key = Instant::now();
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
        }
        #[cfg(feature = "charging-logs")]
        if logger::FLUSH_FOR_RESTART.try_take().is_some() {
            journal.flush(now.as_millis(), true).await;
            logger::RESTART_READY.signal(());
            dirty = true;
        }
        let page = input.page;
        let view = page.view();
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
        #[cfg(not(feature = "charging-logs"))]
        if input.dips_reset != dips_reset {
            dips_reset = input.dips_reset;
            dips = firmware_core::dips::Detector::default();
        }
        if input.graph_reset != graph_reset {
            graph_reset = input.graph_reset;
            power_history = History::default();
            #[cfg(not(feature = "charging-logs"))]
            {
                graph_readout = power_history::GraphReadout::default();
            }
        }
        #[cfg(not(feature = "charging-logs"))]
        let reviewing = matches!(view, View::Graph(Some(button_logic::GraphFocus::Csv(_))));
        #[cfg(not(feature = "charging-logs"))]
        let inspecting = matches!(
            view,
            View::Graph(Some(
                button_logic::GraphFocus::CursorA
                    | button_logic::GraphFocus::CursorB
                    | button_logic::GraphFocus::History
            ))
        );
        #[cfg(not(feature = "charging-logs"))]
        frozen.update(
            &power_history,
            input.graph_source(),
            input.graph_trace,
            inspecting.then_some(input.cursors),
            now.as_millis(),
        );
        #[cfg(not(feature = "charging-logs"))]
        if inspecting {
            super::HISTORY_LIMIT.store(frozen.oldest(), Ordering::Relaxed);
            super::AUTO_FAST.store(frozen.auto.fast_points() as u16, Ordering::Relaxed);
            super::AUTO_SECONDS.store(frozen.auto.seconds(), Ordering::Relaxed);
        }
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        if input.pressed != 0 {
            last_key = Instant::now();
        }
        let effective = input.settings;
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        let effective = {
            let mut level = effective;
            level.brightness = input
                .lab
                .config
                .brightness(level.brightness, last_key.elapsed().as_secs());
            level
        };
        if effective.brightness != brightness {
            brightness = effective.brightness;
            // The compare is inside the period by construction; on an error
            // the previous level simply stays.
            backlight.set_compare(backlight_compare(effective)).ok();
        }

        // `tilt_task` owns the sensed orientation (it flipped and reconfigured
        // the sensor); this task follows it unless the settings lock one.
        if let Some(tilted) = orientation_updates.try_changed() {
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
            changed |= (reads_current || pd_details || calibrating || view == View::Ripple)
                && (raw_v != last_raw_v || raw_i != last_raw_i);
            changed |= pd_details;
            last_raw_v = raw_v;
            last_raw_i = raw_i;
            let sample = reading(raw_v, raw_i, input.settings.calibration);
            // The calibration steps take the raw readings' average.
            match (raw_v, raw_i) {
                (Some(raw_v), Some(raw_i)) if !bus_failed() => average.add(raw_v, raw_i),
                _ => average.clear(),
            }
            METER_MEAN.sender().send(average.mean());
            let read_ms = Instant::now().as_millis();
            #[cfg(not(feature = "charging-logs"))]
            {
                if let Some(r) = sample {
                    dirty |= csv.sample(read_ms, r.mv, r.ma.unsigned_abs()).await;
                }
                dips.sample(read_ms, sample.map(|r| r.mv));
                dirty |= page == Page::Open(button_logic::Open::Dips);
            }
            #[cfg(feature = "charging-logs")]
            {
                let old = journal.message();
                journal.sample(read_ms, sample.map(|r| (r.mv, r.ma))).await;
                dirty |= old != journal.message();
            }
            let history_sample = sample.map(|reading| power_history::Sample {
                mv: u16::try_from(reading.mv).unwrap_or(u16::MAX),
                ma: u16::try_from(reading.ma.unsigned_abs()).unwrap_or(u16::MAX),
                mw: reading.mw(),
            });
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            {
                if session_reset != input.lab.reset {
                    session = Default::default();
                    session_reset = input.lab.reset;
                }
                let was = session.done;
                session.sample(read_ms, history_sample, input.lab.config, dips.active());
                if was != session.done {
                    dirty = true;
                    last_key = Instant::now();
                }
            }
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            let elapsed = energy.totals.elapsed_ms;
            energy.sample(
                read_ms,
                sample.map(|reading| (reading.mv, reading.ma)),
                input.settings.timer_mode,
            );
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            if session.done && input.lab.config.pause {
                energy.totals.elapsed_ms = elapsed;
            }
            let automatic = input.graph_window == power_history::GraphWindow::Auto;
            power_history.sample(read_ms, history_sample);
            #[cfg(not(feature = "charging-logs"))]
            {
                #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                {
                    let target = session.target(input.lab.event, &power_history);
                    super::EVENT_TARGET.lock(|shared| shared.set(target));
                }
                let new_value =
                    graph_readout.update(read_ms, power_history.live(), input.graph_trace);
                dirty |= new_value
                    && !reviewing
                    && matches!(view, View::Graph(_))
                    && !(inspecting && input.cursors.history.is_some());
            }
            // Refresh fast graphs and their live readings on each meter poll.
            #[cfg(feature = "charging-logs")]
            let live_graph = true;
            #[cfg(not(feature = "charging-logs"))]
            let live_graph = !inspecting && !reviewing;
            #[cfg(not(feature = "charging-logs"))]
            if live_graph {
                super::AUTO_SECONDS.store(power_history.auto_span().seconds(), Ordering::Relaxed);
            }
            dirty |= live_graph
                && (input.graph_window.fast() || automatic)
                && matches!(view, View::Graph(_) | View::Stats);
            // The graph's readings count toward the overview's peaks.
            if (reads_current || matches!(view, View::Graph(_) | View::Stats))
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
            dirty |= view == View::Energy;
        }

        if !cfg!(feature = "pd-only") {
            while let Ok(transaction) = dm_sniff::TRANSACTIONS.try_receive() {
                passive_lines.decoded(&transaction);
            }
        }
        let mut line_scanned = false;
        if let Some(update) = line_updates.try_changed() {
            lines = update;
            line_scanned = true;
            changed |= view.shows_lines();
        }
        if let Some(update) = temperature_updates.try_changed() {
            temperature = update;
        }
        // Freeze the reference together with the capture, so supply updates
        // cannot change held statistics. Drain in-flight updates without using
        // them; bus V/A above remain live, even while the trace is held.
        if let Some(update) = reference_updates.try_changed()
            && !input.ripple_hold
        {
            ripple_reference = update;
            changed |= view == View::Ripple;
        }
        if let Some(update) = ripple_updates.try_changed()
            && !input.ripple_hold
        {
            ripple_reading = update;
            changed |= view == View::Ripple;
        }
        if !cfg!(feature = "pd-only") {
            if let Some(update) = scp_updates.as_mut().and_then(|rx| rx.try_changed()) {
                scp_status = Some(update);
                dirty = true;
            }
            if let Some(update) = fcp_updates.as_mut().and_then(|rx| rx.try_changed()) {
                fcp_status = Some(update);
                dirty |= matches!(view, View::Fcp { .. });
            }
            if let Some(update) = afc_updates.as_mut().and_then(|rx| rx.try_changed()) {
                afc_status = Some(update);
                dirty |= matches!(view, View::Afc { .. });
            }
            if let Some(update) = qc_updates.as_mut().and_then(|rx| rx.try_changed()) {
                qc_status = update;
                qc_findings = match update {
                    qc_drive::Status::Detected(report) => Some(QcFindings::Detected(report)),
                    qc_drive::Status::Failed(failure) => Some(QcFindings::Failed(failure)),
                    _ => qc_findings,
                };
                changed |= view.quick_charge();
            }
            if qc_status != qc_drive::Status::Off {
                passive_lines.reset();
                if driven.take().is_some() {
                    dirty |= view == View::Overview;
                }
            } else if line_scanned {
                let vbus_mv =
                    reading(last_raw_v, last_raw_i, input.settings.calibration).map(|r| r.mv);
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
                    dirty |= view == View::Overview;
                }
            }
        }
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        let input = {
            let mut shown = input;
            if let Some((id, reference)) = ripple_reading.as_ref().and_then(|r| r.shot)
                && input.scope.single
                && id == input.scope.generation
            {
                shown.ripple_hold = true;
                ripple_reference = reference;
            }
            shown
        };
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
        if Some(pulses) != last_pulse {
            last_pulse = Some(pulses);
            // Only the meter page draws the heartbeat dot and the flow
            // shimmer; opening it is an input change, which redraws them.
            dirty |= view == View::Overview;
        }

        #[cfg(feature = "charging-logs")]
        let inspecting = false;
        #[cfg(feature = "charging-logs")]
        let reviewing = false;
        if !inspecting && !reviewing && matches!(view, View::Graph(_)) {
            let pixel = ui::graph_pixel(input.graph_window, Instant::now().as_millis());
            dirty |= pixel != graph_pixel;
            graph_pixel = pixel;
        }
        #[cfg(not(feature = "charging-logs"))]
        if view == View::Ripple {
            digits.update(
                Instant::now().as_millis(),
                ripple_reading.as_ref(),
                ripple_reference,
                reading(last_raw_v, last_raw_i, input.settings.calibration),
                input.ripple_hold,
            );
        } else {
            digits.reset();
        }
        if dirty || changed {
            dirty = false;
            // SAFETY: this task is the sole framebuffer owner.
            let frame = unsafe { &mut *(fb as *mut Frame) };
            let mut tabs = [Tab::default(); MAX_TABS];
            let header = header(page, input.passthrough, &mut tabs);
            render::clear(frame);
            #[cfg(feature = "charging-logs")]
            let snapshot = snapshots.begin(page, input.passthrough, secs);
            #[cfg(not(feature = "charging-logs"))]
            let snapshot = None;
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
                    peaks,
                    power_history: &power_history,
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    session: &session,
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    key_ms,
                    #[cfg(not(feature = "charging-logs"))]
                    graph_live: graph_readout.sample,
                    #[cfg(not(feature = "charging-logs"))]
                    dips: &dips,
                    #[cfg(not(feature = "charging-logs"))]
                    frozen: inspecting.then_some(&frozen),
                    energy_totals: energy.totals,
                    energy_memory,
                    energy_save_status,
                    lines,
                    driven,
                    temperature,
                    #[cfg(not(feature = "charging-logs"))]
                    digits: &digits,
                    ripple_reading: ripple_reading.as_ref(),
                    ripple_reference,
                    ripple_clock_hz,
                    qc_status,
                    qc_findings,
                    carried_scp: &carried_scp,
                    carried_fcp,
                    carried_afc,
                    scp_status,
                    fcp_status,
                    afc_status,
                    current_rotation,
                    pulse_now,
                    pulses,
                    #[cfg(feature = "charging-logs")]
                    journal: &journal,
                },
            ) {
                detail_sender.send_if_modified(|current| {
                    let changed = *current != Some(detail_view);
                    *current = Some(detail_view);
                    changed
                });
            }
            #[cfg(feature = "charging-logs")]
            snapshots.finish(frame, secs);
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            if session.done
                && (view == View::Overview
                    || (matches!(view, View::Graph(None))
                        && now.as_millis().saturating_sub(session.since) < 4000))
            {
                ui::lab::alert(canvas, input.lab.config.pause);
            }
            #[cfg(not(feature = "charging-logs"))]
            csv.overlay(canvas, view == View::Overview, Instant::now().as_millis());
            let frame_start = Instant::now();
            unsafe {
                panel::flush(fb, current_rotation).await;
            }
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            {
                session.frame(Instant::now().as_millis());
                if let Some(key) = pending_key.take() {
                    key_ms = Some((Instant::now().as_millis() as u32).wrapping_sub(key));
                }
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
    peaks: ui::Peaks,
    power_history: &'a History,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    session: &'a firmware_core::lab::Session,
    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
    key_ms: Option<u32>,
    #[cfg(not(feature = "charging-logs"))]
    graph_live: Option<power_history::Sample>,
    #[cfg(not(feature = "charging-logs"))]
    dips: &'a firmware_core::dips::Detector,
    #[cfg(not(feature = "charging-logs"))]
    frozen: Option<&'a power_history::Frozen>,
    energy_totals: Totals,
    energy_memory: EnergyMemory,
    energy_save_status: energy_store::Status,
    lines: Option<crate::line_adc::LineVoltages>,
    driven: Option<Driven>,
    temperature: Option<i16>,
    #[cfg(not(feature = "charging-logs"))]
    digits: &'a ui::Digits,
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
    current_rotation: Orientation,
    pulse_now: Rgb565,
    pulses: u32,
    #[cfg(feature = "charging-logs")]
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
            let observation = latest_observation();
            let reading = reading(last_raw_v, last_raw_i, input.settings.calibration);
            ui::draw_meter(
                canvas,
                header,
                &ui::Meter {
                    reading,
                    peaks: state.peaks,
                    protocol: protocol::identify(&protocol::Sources {
                        observation: &observation,
                        lines,
                        driven: state.driven,
                        qc: qc_status,
                        findings: qc_findings,
                        scp: input.settings.scp_findings.or(carried_scp.findings),
                        vbus_mv: reading.map(|reading| reading.mv),
                    }),
                    cc: pd::attached_cc(&observation),
                    flipped: state.current_rotation == Orientation::Inverted,
                    alive: state.pulse_now,
                    pulses: state.pulses,
                    reset_hold: input.reset_hold,
                },
            );
            #[cfg(feature = "charging-logs")]
            if let Some(badge) = state.journal.badge(input.settings.log_enabled) {
                ui::logger::draw_recording_badge(canvas, badge);
            }
            None
        }
        View::Stats => {
            #[cfg(not(feature = "charging-logs"))]
            if state.page == Page::Open(button_logic::Open::Dips) {
                #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                if input.lab.panel != firmware_core::lab::Panel::Dips {
                    ui::lab::draw(
                        canvas,
                        header,
                        state.session,
                        input.lab,
                        super::EVENT_TARGET
                            .lock(|shared| shared.get())
                            .point
                            .is_some(),
                    );
                    return None;
                }
                ui::draw_dips(canvas, header, state.dips);
                return None;
            }
            ui::draw_stats(canvas, header, state.power_history, input.graph_window);
            None
        }
        #[cfg(not(feature = "charging-logs"))]
        View::Graph(Some(button_logic::GraphFocus::Csv(trace))) => {
            crate::csv_lite::draw_saved(canvas, header, trace);
            None
        }
        View::Graph(focus) => {
            #[cfg(feature = "charging-logs")]
            let plot = ui::draw_graph;
            #[cfg(not(feature = "charging-logs"))]
            let plot = ui::draw_scope;
            plot(
                canvas,
                header,
                state.power_history,
                ui::GraphView {
                    trace: input.graph_trace,
                    #[cfg(not(feature = "charging-logs"))]
                    window: input.graph_source(),
                    #[cfg(feature = "charging-logs")]
                    window: input.graph_window,
                    focus,
                    reset_hold: input.reset_hold,
                },
                Instant::now().as_millis(),
                #[cfg(not(feature = "charging-logs"))]
                ui::GraphTools {
                    live: state.graph_live,
                    zoom: input.voltage_zoom,
                    cursors: state.frozen.map(|data| (data, input.cursors)),
                },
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
            #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
            let draw = ui::draw_configured;
            #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
            let draw = ui::draw_ripple;
            draw(
                canvas,
                header,
                &ui::Ripple {
                    #[cfg(not(feature = "charging-logs"))]
                    digits: Some(state.digits),
                    #[cfg(not(feature = "charging-logs"))]
                    fft: input.fft,
                    spectrum: state.page.tab() == Some(Tab::Spectrum),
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
                #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                input.scope,
            );
            None
        }
        View::Scp { .. }
        | View::Fcp { .. }
        | View::Afc { .. }
        | View::Qc2(_)
        | View::Probe
        | View::Qc3 { .. }
            if cfg!(feature = "pd-only") =>
        {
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
                    mode: latest_qc_mode(),
                    findings: input.settings.scp_findings.or(carried_scp.findings),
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
                    mode: latest_qc_mode(),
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
                    mode: latest_qc_mode(),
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
            let mode = latest_qc_mode();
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
            let mode = latest_qc_mode();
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
            ui::draw_fixed(canvas, header, &latest_offer(), choosing);
            None
        }
        View::Pps(focus) => {
            ui::draw_pps(
                canvas,
                header,
                &latest_offer(),
                focus,
                reading(last_raw_v, last_raw_i, input.settings.calibration),
            );
            None
        }
        View::Avs { adjusting } => {
            ui::draw_avs(
                canvas,
                header,
                &latest_offer(),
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
        #[cfg(feature = "charging-logs")]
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
                SETTINGS_SAVE.try_get().unwrap_or_default(),
                input.reset_hold,
            );
            None
        }
        View::Settings(focus) => {
            ui::draw_settings_for::<{ crate::CHARGING_LOGS }>(
                canvas,
                header,
                input.settings,
                focus,
                SETTINGS_SAVE.try_get().unwrap_or_default(),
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
            let view = match detail {
                Detail::Pd => ui::draw_detail(
                    canvas,
                    header,
                    detail,
                    &mut core::iter::once(pd::lines(&observation))
                        .chain(pd::startup_lines(&observation))
                        .map(pd::widen)
                        .chain(pd::caps_lines(&observation))
                        .chain(
                            (0..pd::port_sections(&observation))
                                .map(|section| pd::port_lines(&observation, section)),
                        ),
                    top,
                    scrolling,
                ),
                Detail::Charger if cfg!(feature = "pd-only") => ui::draw_detail_mode(
                    canvas,
                    header,
                    detail,
                    &mut (0..pd::partner_sections(&observation))
                        .map(|section| pd::partner_lines(&observation, section)),
                    top,
                    scrolling,
                    observation.cable_test,
                ),
                Detail::Charger => {
                    // The PD offer, Quick Charge, then the rest of
                    // what the charger said.
                    let partner = pd::partner_sections(&observation);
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
                    let warning = afc.filter(|f| f.restore_failed()).map(|_| afc_section);
                    let sections = warning
                        .into_iter()
                        .chain((0..partner + qc_sections + 3).filter(|&i| Some(i) != warning));
                    ui::draw_detail(
                        canvas,
                        header,
                        detail,
                        &mut sections.map(|section| {
                            if section < offer {
                                pd::partner_lines(&observation, section)
                            } else if section < scp_section {
                                pd::widen(ui::qc_charger_lines(qc, mode, section - offer))
                            } else if section == scp_section {
                                pd::widen(ui::scp_charger_lines(
                                    scp,
                                    scp_ratings,
                                    scp_status
                                        .filter(|(attempt, _)| *attempt == input.scp_attempt)
                                        .map(|(_, status)| status),
                                ))
                            } else if section == fcp_section {
                                pd::widen(ui::fcp_charger_lines(
                                    fcp,
                                    input.fcp_adapter,
                                    fcp_status
                                        .filter(|(attempt, _)| *attempt == input.fcp_attempt)
                                        .map(|(_, status)| status),
                                ))
                            } else if section == afc_section {
                                pd::widen(ui::afc_charger_lines(
                                    afc,
                                    afc_status
                                        .filter(|(attempt, _)| *attempt == input.afc_attempt)
                                        .map(|(_, status)| status),
                                ))
                            } else {
                                pd::partner_lines(&observation, section - qc_sections - 3)
                            }
                        }),
                        top,
                        scrolling,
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
                        rd_released_ms: observation.released_ms,
                        serial: flash::serial(),
                        temperature: state.temperature,
                    };
                    let sections =
                        render::system_lines(counters, bus_failed(), env!("CARGO_PKG_VERSION"))
                            .into_iter()
                            .chain([storage_diag::lines()]);
                    #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                    let sections = sections.chain([runtime_lines(
                        state.session.fps,
                        state.key_ms,
                        Instant::now().as_secs(),
                    )]);
                    #[cfg(feature = "charging-logs")]
                    let sections =
                        sections.chain(core::iter::once_with(|| state.journal.system_lines()));
                    #[cfg(feature = "flash-probe")]
                    let sections = sections.chain([flash_probe::lines()]);
                    let mut sections = sections;
                    ui::draw_detail(canvas, header, detail, &mut sections, top, scrolling)
                }
            };
            Some((detail, view))
        }
    }
}

/// The commit this build came from, with `+` when built with uncommitted
/// changes. `--exclude=*` keeps tags out, so `git describe` gives the hash.
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
const BUILD: &str = git_version::git_version!(
    args = ["--always", "--abbrev=12", "--exclude=*", "--dirty=+"],
    fallback = "UNKNOWN"
);

#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
pub fn runtime_lines(fps: u16, key_ms: Option<u32>, now: u64) -> ui::Lines {
    use crate::render::{decimal, put};
    unsafe extern "C" {
        static __sdata: u8;
        static __edata: u8;
        static __sidata: u8;
        static __supper: u8;
        static __eupper: u8;
        static _stack_end: u8;
    }
    use core::ptr::addr_of;
    let data = addr_of!(__sdata) as u32;
    let flash = (addr_of!(__sidata) as u32 - 0x10000)
        + (addr_of!(__edata) as u32 - data)
        + (addr_of!(__eupper) as u32 - addr_of!(__supper) as u32);
    // The RGB565 framebuffer occupies a separate bank.
    let ram = addr_of!(_stack_end) as u32 - data + 240 * 135 * 2;
    let mut r = [[b' '; 24]; 8];
    put(&mut r[0], b"INSTRUMENTS");
    put(&mut r[1], b"CPU     MHz");
    decimal(
        &mut r[1],
        4,
        3,
        crate::CPU_HZ.load(core::sync::atomic::Ordering::Relaxed) / 1_000_000,
    );
    put(&mut r[2], b"UP              s");
    decimal(&mut r[2], 4, 10, now as u32);
    put(&mut r[3], b"FPS");
    decimal(&mut r[3], 4, 3, fps.into());
    put(&mut r[4], b"STATIC RAM        B");
    decimal(&mut r[4], 11, 6, ram);
    put(&mut r[5], b"APP FLASH         B");
    decimal(&mut r[5], 11, 6, flash);
    put(&mut r[6], b"KEY-FRAME ---- ms");
    if let Some(dt) = key_ms {
        decimal(&mut r[6], 10, 4, dt.min(9999));
    }
    put(&mut r[7], b"BUILD");
    for (cell, &byte) in r[7][6..].iter_mut().zip(BUILD.as_bytes()) {
        *cell = byte;
    }
    r
}
