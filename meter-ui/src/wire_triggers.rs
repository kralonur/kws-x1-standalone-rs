use super::charger::{
    missing_scp_rating, scp_range, scp_steps, single_wire_error, step_range, step_size,
};
use super::overview::{line_volts, volts_or_blank};
use super::pd_triggers::{output_card, range_card, selector_row, value_box};
use super::*;
use firmware_core::buttons::{PpsFocus, Qc2Choice, QcOffer};
use firmware_core::charger_scan::SILENT_STARTS;
use firmware_core::lines::LineVoltages;
use firmware_core::qc::Status;
use firmware_core::settings::ScpFindings;
use qc_protocol::detect::{Outcome, Stage};
use qc_protocol::qc2::{Failure, Voltage};
use qc_protocol::qc3::{MIN_MV, STEP_MV};

/// Hint on a Quick Charge tab with nothing of its own running: the probe
/// comes first while this boot has none, else `start`.
fn qc_start_hint(qc: QcOffer, start: &'static str) -> &'static str {
    match qc.report() {
        None => "< > tabs  OK test charger, up to 20V",
        Some(_) => start,
    }
}

/// Hint on a Quick Charge tab while its request runs, before `running`
/// once the charger follows.
fn qc_running_hint(status: Status, running: &'static str) -> &'static str {
    match status {
        Status::Entering => "< > tabs  handshake",
        Status::Failed(Failure::NotDcp) => "< > tabs  OK change  no D+ D- short",
        Status::Failed(Failure::NoEntry) => "< > tabs  OK change  D- stayed high",
        Status::Active(_, Some(Outcome::Waiting)) => "< > tabs  waiting for VBUS",
        Status::Active(_, Some(Outcome::Ignored)) => "< > tabs  OK change  output unchanged",
        _ => running,
    }
}

/// The status pill on the Quick Charge 2.0 tab: on the voltage it reports,
/// or on the request while entering or after a failed entry.
fn qc2_pill(status: Status, request: Voltage) -> Option<(Voltage, &'static str, Rgb565)> {
    Some(match status {
        Status::Entering => (request, "WAIT", ORANGE),
        Status::Failed(Failure::NotDcp) => (request, "NO DCP", MAGENTA),
        Status::Failed(Failure::NoEntry) => (request, "NO QC", MAGENTA),
        Status::Active(voltage, Some(Outcome::Waiting)) => (voltage, "SETTING", ORANGE),
        Status::Active(voltage, Some(Outcome::Ignored)) => (voltage, "IGNORED", MAGENTA),
        Status::Active(voltage, Some(Outcome::Followed)) => (voltage, "ACTIVE", GREEN),
        Status::Active(voltage, None) => (voltage, "SENT", ORANGE),
        Status::AtTarget(voltage) => (voltage, "IN RANGE", CYAN),
        Status::Off
        | Status::NotReady { .. }
        | Status::Stepping(_)
        | Status::Detecting(_)
        | Status::Detected(_)
        | Status::Scp(..)
        | Status::Fcp(..)
        | Status::Afc(..) => {
            return None;
        }
    })
}

/// Draw the tab strip and, when a saved scan blocks OK, its status
/// instead of the trigger controls.
fn trigger_header<D: Target>(target: &mut D, header: &Header<'_>, mode: QcMode) -> bool {
    draw_header(target, header);
    if mode == QcMode::ScanPending {
        notice(
            target,
            "SCAN PENDING",
            "see Charger for restart status",
            YELLOW,
        );
        hint(target, header, "< > tabs");
        return false;
    }
    true
}

pub struct Scp {
    pub probing: bool,
    pub mode: QcMode,
    pub findings: Option<ScpFindings>,
    /// This boot has a result. Older snapshots offered a tap instead.
    pub hold_to_rescan: bool,
    pub status: Option<firmware_core::single_wire::Status>,
    pub selection: Option<firmware_core::scp::Selection>,
    pub focus: Option<PpsFocus>,
    pub active: bool,
    pub reading: Option<Reading>,
}

pub fn draw_scp<D: Target>(target: &mut D, header: &Header<'_>, scp: &Scp) {
    let Scp {
        probing,
        mode,
        findings,
        status,
        ..
    } = *scp;
    if let Some(snapshot) = target.snapshot() {
        control_values::record_scp(snapshot, scp);
    }
    if !trigger_header(target, header, mode) {
        return;
    }
    if mode == QcMode::Pd {
        notice(
            target,
            "PD MODE",
            "PD must stop before SCP detection",
            GREEN,
        );
        hint(target, header, "< > tabs  OK switch to SCP detection");
        return;
    }
    if !probing && let Some(selection) = scp.selection {
        let output = selection.output();
        let cap = selection.adapter().capabilities;
        let (volts_box, amps_box) = range_card(target, "SCP RANGE", SCP_ACCENT, cap.map(scp_range));
        value_box(
            target,
            volts_box,
            "SET VOLTAGE",
            Label::new().hundredths(u32::from(output.millivolts())),
            "V",
            VOLTS,
            scp.focus == Some(PpsFocus::Voltage),
        );
        value_box(
            target,
            amps_box,
            "CURRENT LIMIT",
            Label::new().hundredths(u32::from(output.milliamps())),
            "A",
            AMPS,
            scp.focus == Some(PpsFocus::Current),
        );
        let live = scp.reading.map(|reading| {
            Label::new()
                .hundredths(reading.mv)
                .push(b"V  ")
                .hundredths(reading.ma.unsigned_abs())
                .push(b"A")
        });
        let (caption, color) = match status {
            Some(firmware_core::single_wire::Status::Output { applied: true, .. }) => {
                ("ACTIVE", GREEN)
            }
            Some(firmware_core::single_wire::Status::Output { applied: false, .. }) => {
                ("SETTING", ORANGE)
            }
            Some(firmware_core::single_wire::Status::Stopping) => ("STOPPING", ORANGE),
            Some(firmware_core::single_wire::Status::Failed(_)) => ("FAILED", MAGENTA),
            _ if scp.active => ("ENTERING", ORANGE),
            _ => ("", MUTED),
        };
        let failure = match status {
            Some(firmware_core::single_wire::Status::Failed(error)) => {
                Some(single_wire_error(error))
            }
            _ => None,
        };
        output_card(
            target,
            "OUTPUT",
            failure
                .as_ref()
                .or(live.as_ref())
                .map_or("--.--V  -.--A", Label::as_str),
            (caption, color),
        );
        hint(
            target,
            header,
            match scp.focus {
                Some(PpsFocus::Voltage) => "< > volts  OK next: current",
                Some(PpsFocus::Current) => "< > amps  OK request",
                None if scp.active => "< > tabs  OK adjust  HOLD OK stop",
                None => "< > tabs  OK adjust  HOLD OK rescan",
            },
        );
        return;
    }
    if !probing
        && findings == Some(ScpFindings::Confirmed)
        && let Some(firmware_core::single_wire::Status::Detected(
            firmware_core::single_wire::Adapter::Scp(adapter),
        )) = status
    {
        let lines = match adapter.capabilities {
            Some(cap) => scp_range(cap),
            None => Label::new().push(b"ratings not reported"),
        };
        let steps = adapter
            .capabilities
            .filter(|_| scp.hold_to_rescan)
            .map(scp_steps);
        let (volts_box, amps_box) = range_card(
            target,
            "SCP RANGE",
            SCP_ACCENT,
            [Some(lines), steps].into_iter().flatten(),
        );
        let (volts, amps) = match adapter.capabilities {
            Some(cap) => (
                Label::new().hundredths(u32::from(cap.max_mv)),
                Label::new().hundredths(u32::from(cap.max_ma)),
            ),
            None => (Label::new().push(b"--.--"), Label::new().push(b"-.--")),
        };
        value_box(target, volts_box, "MAX VOLTAGE", volts, "V", VOLTS, false);
        value_box(target, amps_box, "MAX CURRENT", amps, "A", AMPS, false);
        let mode_text = match adapter.modes {
            single_wire_protocols::scp::Modes::LowVoltage => "LVC",
            single_wire_protocols::scp::Modes::HighVoltage => "HVC",
            single_wire_protocols::scp::Modes::Both => "LVC + HVC",
        };
        if scp.hold_to_rescan {
            let reason = match adapter.capabilities {
                Some(cap) => missing_scp_rating(cap).unwrap_or("NO SAFE SETPOINT"),
                None => "RATINGS MISSING",
            };
            output_card(target, "READ ONLY", mode_text, (reason, YELLOW));
            hint(target, header, "< > tabs  HOLD OK rescan SCP");
        } else {
            output_card(target, "MODE", mode_text, ("DETECTED", GREEN));
            hint(target, header, "< > tabs  OK rescan SCP");
        }
        return;
    }
    if probing {
        notice(target, "TESTING SCP", "adapter identification", ORANGE);
    } else {
        let (_, failure) = wire_progress(status);
        notice(
            target,
            match findings {
                Some(ScpFindings::Confirmed) => "SCP DETECTED",
                Some(ScpFindings::Unverified | ScpFindings::Failed(_)) => "SCP NOT VERIFIED",
                Some(ScpFindings::Absent) => "NO SCP",
                None => "SCP NOT TESTED",
            },
            failure
                .map(single_wire_error)
                .as_ref()
                .map_or("no output requested", Label::as_str),
            SCP_ACCENT,
        );
    }
    hint(
        target,
        header,
        if probing {
            "BACK stop"
        } else if scp.hold_to_rescan {
            "< > tabs  HOLD OK rescan SCP"
        } else {
            "< > tabs  OK test SCP"
        },
    );
}

/// Everything the FCP tab shows.
pub struct Fcp {
    pub mode: QcMode,
    pub probing: bool,
    /// The row being chosen, while the choice is open.
    pub preview: Option<usize>,
    pub adapter: Option<single_wire_protocols::fcp::Adapter>,
    /// The voltage asked of the adapter in mV, kept while other tabs show.
    pub request: Option<u16>,
    /// The current attempt's latest status.
    pub status: Option<firmware_core::single_wire::Status>,
}

/// The FCP tab: the probe's result until it finds an adapter, then one row
/// per voltage the adapter lists and an off row, laid out as the Quick
/// Charge 2.0 tab.
pub fn draw_fcp<D: Target>(target: &mut D, header: &Header<'_>, page: &Fcp) {
    if let Some(snapshot) = target.snapshot() {
        control_values::record_fcp(snapshot, page);
    }
    // The rated power is the adapter's, shown once at its top voltage.
    let power = page
        .adapter
        .and_then(|adapter| adapter.max_power_mw)
        .map(|mw| match mw % 1_000 {
            0 => Label::new().fixed(mw / 1_000, 0),
            _ => Label::new().fixed(mw / 100, 1),
        })
        .map(|watts| watts.push(b"W rated"));
    let (pill, failure) = wire_progress(page.status);
    draw_levels(
        target,
        header,
        &Levels {
            text: &FCP_TEXT,
            mode: page.mode,
            probing: page.probing,
            probe_detail: "adapter identification",
            preview: page.preview,
            levels: page
                .adapter
                .as_ref()
                .map(single_wire_protocols::fcp::Adapter::levels),
            note: power,
            request: page.request,
            pill,
            failure,
        },
    );
}

/// Everything the AFC tab shows, as for FCP.
pub struct Afc {
    pub mode: QcMode,
    pub probing: bool,
    pub preview: Option<usize>,
    pub levels: Option<&'static [u16]>,
    pub request: Option<u16>,
    pub status: Option<firmware_core::single_wire::Status>,
}

/// AFC's request choices in mV, in the same order as the voltage selector.
pub const AFC_LEVELS_MV: &[u16] = {
    let [first, second, third] = single_wire_protocols::afc::Voltage::ALL;
    &[first.millivolts(), second.millivolts(), third.millivolts()]
};

/// The AFC tab, laid out as FCP's. These are request choices, not ratings
/// discovered by detection; only VBUS confirms an applied output.
pub fn draw_afc<D: Target>(target: &mut D, header: &Header<'_>, page: &Afc) {
    if let Some(snapshot) = target.snapshot() {
        control_values::record_afc(snapshot, page);
    }
    let (pill, failure) = wire_progress(page.status);
    draw_levels(
        target,
        header,
        &Levels {
            text: &AFC_TEXT,
            mode: page.mode,
            probing: page.probing,
            probe_detail: match (
                page.status,
                page.request
                    .and_then(single_wire_protocols::afc::Voltage::from_millivolts),
            ) {
                (Some(firmware_core::single_wire::Status::Stopping), _) => "returning to 5V",
                (_, Some(single_wire_protocols::afc::Voltage::V9)) => "checking 9V on VBUS",
                (_, Some(single_wire_protocols::afc::Voltage::V12)) => "checking 12V on VBUS",
                _ => "adapter identification",
            },
            preview: page.preview,
            levels: page.levels,
            note: None,
            request: page.request,
            pill,
            failure,
        },
    );
}

/// What tells the fixed-voltage single-wire tabs apart.
struct WireText {
    protocol: firmware_core::single_wire::Protocol,
    accent: Rgb565,
    pd: &'static str,
    switch: &'static str,
    testing: &'static str,
    absent: &'static str,
    unverified: &'static str,
    untested: &'static str,
    test: &'static str,
}

const FCP_TEXT: WireText = WireText {
    protocol: firmware_core::single_wire::Protocol::Fcp,
    accent: FCP_ACCENT,
    pd: "PD must stop before FCP detection",
    switch: "< > tabs  OK switch to FCP detection",
    testing: "TESTING FCP",
    absent: "NO FCP",
    unverified: "FCP NOT VERIFIED",
    untested: "FCP NOT TESTED",
    test: "< > tabs  OK test FCP",
};

const AFC_TEXT: WireText = WireText {
    protocol: firmware_core::single_wire::Protocol::Afc,
    accent: AFC_ACCENT,
    pd: "PD must stop before AFC detection",
    switch: "< > tabs  OK switch to AFC detection",
    testing: "TESTING AFC",
    absent: "NO AFC",
    unverified: "AFC NOT VERIFIED",
    untested: "AFC NOT TESTED",
    test: "< > tabs  OK test AFC",
};

/// A fixed-voltage tab's contents.
struct Levels<'a> {
    text: &'a WireText,
    mode: QcMode,
    probing: bool,
    probe_detail: &'static str,
    /// The row being chosen, while the choice is open.
    preview: Option<usize>,
    /// The adapter's voltages in mV, once the probe found it.
    levels: Option<&'a [u16]>,
    /// Shown on the top voltage's row.
    note: Option<Label>,
    /// The voltage asked of the adapter in mV, kept while other tabs show.
    request: Option<u16>,
    /// The requested row's pill, and the current attempt's failure.
    pill: (&'static str, Rgb565),
    failure: Option<firmware_core::single_wire::Failure>,
}

/// The requested row's pill and the failure, from a single-wire trigger's
/// latest status.
fn wire_progress(
    status: Option<firmware_core::single_wire::Status>,
) -> (
    (&'static str, Rgb565),
    Option<firmware_core::single_wire::Failure>,
) {
    use firmware_core::single_wire::Status;
    match status {
        Some(Status::Output { applied: true, .. }) => (("ACTIVE", GREEN), None),
        Some(Status::Output { applied: false, .. }) => (("SETTING", ORANGE), None),
        Some(Status::Stopping) => (("STOPPING", ORANGE), None),
        Some(Status::Failed(error)) => (("FAILED", MAGENTA), Some(error)),
        _ => (("WAIT", ORANGE), None),
    }
}

/// The probe's result until it finds an adapter, then one row per voltage
/// and an off row, laid out as the Quick Charge 2.0 tab.
fn draw_levels<D: Target>(target: &mut D, header: &Header<'_>, page: &Levels) {
    let text = page.text;
    if !trigger_header(target, header, page.mode) {
        return;
    }
    if page.mode == QcMode::Pd {
        notice(target, "PD MODE", text.pd, GREEN);
        hint(target, header, text.switch);
        return;
    }
    if page.probing {
        notice(target, text.testing, page.probe_detail, ORANGE);
        hint(target, header, "BACK stop");
        return;
    }
    let failure = page.failure.map(single_wire_error);
    let Some(levels) = page.levels else {
        notice(
            target,
            match page.failure {
                Some(error) if error.absent(text.protocol) => text.absent,
                Some(_) => text.unverified,
                None => text.untested,
            },
            failure
                .as_ref()
                .map_or("no output requested", Label::as_str),
            text.accent,
        );
        hint(target, header, text.test);
        return;
    };
    for (row, &mv) in levels.iter().enumerate() {
        let note = page.note.as_ref().filter(|_| row + 1 == levels.len());
        selector_row(
            target,
            row,
            Label::new().volts(mv).as_str(),
            level_color(mv),
            [note.map_or("", Label::as_str), ""],
            page.preview == Some(row),
            (page.request == Some(mv)).then_some(page.pill),
        );
    }
    selector_row(
        target,
        levels.len(),
        "OFF",
        WHITE,
        ["plain USB", ""],
        page.preview == Some(levels.len()),
        None,
    );
    let hint_text = match (page.preview, &failure, page.request) {
        (Some(_), ..) => "< > choose  OK request  BACK cancel",
        (None, Some(error), _) => error.as_str(),
        (None, None, None) => "< > tabs  OK choose  HOLD OK rescan",
        (None, None, Some(_)) => "< > tabs  OK change  HOLD OK stop",
    };
    hint(target, header, hint_text);
}

/// Everything the Quick Charge 2.0 tab shows.
pub struct Qc2 {
    /// The row being chosen, while the choice is open.
    pub preview: Option<Qc2Choice>,
    /// The voltage asked of the charger, kept while other tabs show.
    pub request: Option<Voltage>,
    pub mode: QcMode,
    pub status: Status,
    pub qc: QcOffer,
}

/// The Quick Charge 2.0 tab, laid out as the fixed PD profiles: one row per
/// voltage and an off row, the choice framed, the status on its row.
/// Unverified voltages are greyed out and cannot be chosen.
pub fn draw_qc2<D: Target>(target: &mut D, header: &Header<'_>, page: &Qc2) {
    let &Qc2 {
        preview,
        request,
        mode,
        status,
        qc,
    } = page;
    if let Some(snapshot) = target.snapshot() {
        control_values::record_qc2(snapshot, page);
    }
    if !trigger_header(target, header, mode) {
        return;
    }
    if mode == QcMode::Pd {
        pd_mode(target, header);
        return;
    }
    let pill = request.and_then(|request| qc2_pill(status, request));
    for (row, choice) in Qc2Choice::ALL.into_iter().enumerate() {
        let selected = preview == Some(choice);
        let Qc2Choice::Volts(voltage) = choice else {
            selector_row(target, row, "OFF", WHITE, ["plain USB", ""], selected, None);
            continue;
        };
        let taken = qc.takes(voltage);
        let detail = match (taken, voltage, qc.report()) {
            // 20 V is Class B only (NCP4371 Table 4).
            (_, Voltage::V20, None) => "Class B only",
            (true, ..) => "",
            (false, Voltage::V20, _) => "needs Class B",
            (false, ..) => "not verified",
        };
        selector_row(
            target,
            row,
            Label::new().volts(voltage.millivolts()).as_str(),
            if taken {
                level_color(voltage.millivolts())
            } else {
                MUTED
            },
            [detail, ""],
            selected,
            pill.filter(|(at, ..)| *at == voltage)
                .map(|(_, label, color)| (label, color)),
        );
    }
    let hint_text = match (preview, request) {
        (Some(_), _) => "< > choose  OK request  BACK cancel",
        (None, None) => qc_start_hint(qc, "< > tabs  OK choose a voltage"),
        (None, Some(_)) => qc_running_hint(status, "< > tabs  OK change"),
    };
    hint(target, header, hint_text);
}

/// The hold has not started a probe. A second key cancels the prompt.
pub fn draw_scan_start<D: Target>(target: &mut D, header: &Header<'_>) {
    draw_header(target, header);
    notice(target, "RELEASE OK TO START", "Disconnect any load", ORANGE);
    hint(target, header, "BACK cancel  up to 20V on the output");
}

/// The probe, on either Quick Charge tab: what it is asking the charger.
pub fn draw_probe<D: Target>(target: &mut D, header: &Header<'_>, status: Status) {
    if let Some(snapshot) = target.snapshot() {
        control_values::record_probe(snapshot, header, status);
    }
    draw_header(target, header);
    let step;
    let (title, detail, color) = match status {
        Status::Failed(Failure::NotDcp) => {
            ("NO CHARGING PORT", "D+ and D- are not shorted", MAGENTA)
        }
        Status::Failed(Failure::NoEntry) => ("NO QUICK CHARGE", "D- stayed high", MAGENTA),
        Status::NotReady { number: 0, .. } => {
            ("CHARGER NOT READY", "Please wait, may restart", ORANGE)
        }
        Status::NotReady { number, .. } => {
            step = Label::new()
                .push(b"Try ")
                .fixed(u32::from(number), 0)
                .push(b" of max ")
                .fixed(u32::from(SILENT_STARTS), 0)
                .push(b", may restart");
            ("CHARGER NOT READY", step.as_str(), ORANGE)
        }
        Status::Detecting(stage) => (
            "TESTING THE CHARGER",
            match stage {
                Stage::Fixed(voltage) => {
                    step = Label::new()
                        .push(b"asking for ")
                        .volts(voltage.millivolts());
                    step.as_str()
                }
                Stage::Back => "back to 5V",
                Stage::Continuous => "QC 3.0 continuous mode",
                Stage::StepUp(sent) => {
                    step = Label::new()
                        .push(b"QC 3.0 steps +")
                        .hundredths(u32::from(sent) * u32::from(STEP_MV))
                        .push(b"V");
                    step.as_str()
                }
            },
            ORANGE,
        ),
        _ => ("TESTING THE CHARGER", "Quick Charge handshake", ORANGE),
    };
    notice(target, title, detail, color);
    hint(
        target,
        header,
        match status {
            Status::Failed(_) => "BACK",
            Status::NotReady { skip: true, .. } => "OK skip  BACK stop  up to 20V",
            _ => "BACK stop  up to 20V on the output",
        },
    );
}

/// Everything the Quick Charge 3.0 tab shows.
pub struct Qc3 {
    /// The output the steps aim for in mV, kept while other tabs show.
    pub target_mv: Option<u16>,
    /// Left/Right move the target.
    pub adjusting: bool,
    pub mode: QcMode,
    pub status: Status,
    pub qc: QcOffer,
    pub lines: Option<LineVoltages>,
    pub reading: Option<Reading>,
}

/// The Quick Charge 3.0 tab, laid out as the PPS page: the step range, the
/// target and the output, and the driven lines as measured.
pub fn draw_qc3<D: Target>(target: &mut D, header: &Header<'_>, page: &Qc3) {
    let &Qc3 {
        target_mv,
        adjusting,
        mode,
        status,
        qc,
        lines,
        reading,
    } = page;
    if let Some(snapshot) = target.snapshot() {
        control_values::record_qc3(snapshot, page);
    }
    if !trigger_header(target, header, mode) {
        return;
    }
    if mode == QcMode::Pd {
        pd_mode(target, header);
        return;
    }
    if !qc.steps() {
        notice(
            target,
            "NO QC 3.0",
            "the charger ignored the steps",
            QC3_ACCENT,
        );
        hint(target, header, "< > tabs");
        return;
    }
    // The range the probe found, else both classes' (NCP4371 Table 4).
    let class_range = |max: Voltage, class: &[u8]| {
        Label::new()
            .fixed(u32::from(MIN_MV) / 100, 1)
            .push(b"-")
            .fixed(u32::from(max.millivolts()) / 1000, 0)
            .push(b"V by ")
            .push(step_size().as_str().as_bytes())
            .push(class)
    };
    let ranges = match qc.report().and_then(step_range) {
        Some(range) => [Some(range), None],
        None => [
            Some(class_range(Voltage::V12, b"  Class A")),
            Some(class_range(Voltage::V20, b"  Class B")),
        ],
    };
    let (volts_box, amps_box) =
        range_card(target, "STEPS", QC3_ACCENT, ranges.into_iter().flatten());

    let set = match target_mv {
        Some(mv) => Label::new().hundredths(u32::from(mv)),
        None => Label::new().push(b"--.--"),
    };
    value_box(target, volts_box, "SET VOLTAGE", set, "V", VOLTS, adjusting);
    value_box(
        target,
        amps_box,
        "VBUS",
        volts_or_blank(reading.map(|r| r.mv)),
        "V",
        VOLTS,
        false,
    );

    let readback = Label::new()
        .push(b"D+ ")
        .push(line_volts(lines, |l| l.dp_mv).as_str().as_bytes())
        .push(b"V  D- ")
        .push(line_volts(lines, |l| l.dm_mv).as_str().as_bytes())
        .push(b"V");
    let state = match status {
        Status::Entering => ("WAIT", ORANGE),
        Status::Failed(Failure::NotDcp) => ("NO DCP", MAGENTA),
        Status::Failed(Failure::NoEntry) => ("NO QC", MAGENTA),
        // Sent pulses are not acknowledgments. Only report the target as
        // active when it is the nearest 200 mV step to measured VBUS.
        Status::Stepping(mv) if Some(mv) == target_mv => match reading {
            None => ("SENT", ORANGE),
            Some(r) if r.mv.abs_diff(u32::from(mv)) < u32::from(STEP_MV) / 2 => ("ACTIVE", GREEN),
            Some(_) => ("CHECK VBUS", MAGENTA),
        },
        Status::Stepping(_) => ("STEPPING", ORANGE),
        _ => ("", MUTED),
    };
    output_card(target, "LINES", readback.as_str(), state);
    hint(
        target,
        header,
        match target_mv {
            _ if adjusting => "< > 0.2V  OK done",
            None => qc_start_hint(qc, "< > tabs  OK start at 5V"),
            Some(_) => qc_running_hint(status, "< > tabs  OK adjust"),
        },
    );
}
