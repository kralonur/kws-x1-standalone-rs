//! Page snapshot values for the Quick Charge, SCP, FCP and AFC tabs, the
//! probe and the calibration steps, as `ui::values` records the others.
//! Linked into the main code region, which has room for it; the upper
//! region does not.

use super::values::{self, reading};
use super::*;
use firmware_core::buttons::{Qc2Choice, QcOffer};
use firmware_core::calibration::{Step, Wizard};
use firmware_core::lines::LineVoltages;
use firmware_core::qc::Status;
use firmware_core::snapshot::{Snapshot, Values};
use qc_protocol::detect::Stage;

/// A fieldless option as `1 +` its value, `None` as 0.
fn option(code: Option<u8>) -> u8 {
    code.map_or(0, |code| code + 1)
}

fn lines(values: &mut Values, lines: Option<LineVoltages>) {
    let l = lines.unwrap_or_default();
    values
        .u8(lines.is_some() as u8)
        .u16(l.dp_mv)
        .u16(l.dm_mv)
        .u16(l.cc1_mv)
        .u16(l.cc2_mv);
}

/// A Quick Charge status as a tag, a small field and a voltage. Statuses
/// these pages draw as `Off` (a finished probe's, another protocol's) are
/// saved as it.
fn qc_status(values: &mut Values, status: Status) {
    let (tag, x, mv) = match status {
        Status::Entering => (1, 0, 0),
        Status::Failed(failure) => (2, failure as u8, 0),
        Status::Active(voltage, outcome) => {
            (3, voltage as u8, option(outcome.map(|o| o as u8)) as u16)
        }
        Status::Stepping(mv) => (4, 0, mv),
        Status::Detecting(Stage::Continuous) => (5, 0, 0),
        Status::Detecting(Stage::StepUp(sent)) => (6, sent, 0),
        Status::Detecting(Stage::Back) => (7, 0, 0),
        Status::Detecting(Stage::Fixed(voltage)) => (8, voltage as u8, 0),
        Status::AtTarget(voltage) => (9, voltage as u8, 0),
        _ => (0, 0, 0),
    };
    values.u8(tag).u8(x).u16(mv);
}

/// The probe's report as bits: found, 9 V, 12 V, 20 V and steps.
fn qc_offer(values: &mut Values, qc: QcOffer) {
    values.u8(qc.report().map_or(0, |r| {
        1 | (r.v9 as u8) << 1 | (r.v12 as u8) << 2 | (r.v20 as u8) << 3 | (r.steps as u8) << 4
    }));
}

fn wire_error(error: single_wire_protocols::Error<core::convert::Infallible>) -> u8 {
    use single_wire_protocols::Error;
    match error {
        Error::Transport(never) => match never {},
        Error::Timing => 0,
        Error::Timeout => 1,
        Error::Framing => 2,
        Error::Parity => 3,
        Error::Crc => 4,
        Error::Nack => 5,
        Error::Ack => 6,
        Error::NotScp => 7,
        Error::NotFcp => 8,
    }
}

/// A single-wire failure: its kind in the high nibble, a wire error in the
/// low one. Request errors all read the same on screen.
fn wire_failure(failure: firmware_core::single_wire::Failure) -> u8 {
    use firmware_core::single_wire::Failure;
    use single_wire_protocols::control::ControlError;
    match failure {
        Failure::Entry => 0,
        Failure::DriveLevel => 1,
        Failure::Vbus => 2,
        Failure::Clock => 3,
        Failure::Silent => 4,
        Failure::Wire(error) => 0x10 | wire_error(error),
        Failure::Control(ControlError::Wire(error)) => 0x20 | wire_error(error),
        Failure::Control(ControlError::Request(_)) => 0x30,
        Failure::Control(ControlError::Readback) => 0x31,
        Failure::Control(ControlError::Protection) => 0x32,
    }
}

/// A single-wire status as a tag and failure. The pages draw the output
/// and adapter only from their own fields, so neither is kept.
fn wire_status(values: &mut Values, status: Option<firmware_core::single_wire::Status>) {
    use firmware_core::single_wire::Status;
    let (tag, failure) = match status {
        None => (0, 0),
        Some(Status::Entering) => (1, 0),
        Some(Status::Reading) => (2, 0),
        Some(Status::Detected(_)) => (3, 0),
        Some(Status::Output { applied, .. }) => (4 + applied as u8, 0),
        Some(Status::Stopping) => (6, 0),
        Some(Status::Stopped | Status::AfcScanned(_)) => (7, 0),
        Some(Status::Failed(failure)) => (8, wire_failure(failure)),
    };
    values.u8(tag).u8(failure);
}

/// An SCP adapter: its modes as an option, then its ratings, 0 for those
/// not reported (a reported step or power is never 0).
fn scp_adapter(values: &mut Values, adapter: Option<single_wire_protocols::scp::Adapter>) {
    values.u8(option(adapter.map(|a| a.modes as u8)));
    let cap = adapter.and_then(|a| a.capabilities);
    values.u8(cap.is_some() as u8);
    let (min_mv, max_mv, min_ma, max_ma, vstep, istep, power) =
        cap.map_or((0, 0, 0, 0, 0, 0, 0), |c| {
            (
                c.min_mv,
                c.max_mv,
                c.min_ma,
                c.max_ma,
                c.vstep_mv.unwrap_or(0),
                c.istep_ma.unwrap_or(0),
                c.max_power_dw.unwrap_or(0),
            )
        });
    values
        .u16(min_mv)
        .u16(max_mv)
        .u16(min_ma)
        .u16(max_ma)
        .u16(vstep)
        .u16(istep)
        .u16(power);
}

#[inline(never)]
pub fn record_qc2(snapshot: &mut Snapshot, page: &Qc2) {
    let mut values = Values::new(values::QC2);
    values
        .u8(option(page.preview.map(|choice| match choice {
            Qc2Choice::Volts(voltage) => voltage as u8,
            Qc2Choice::Off => Qc2Choice::ALL.len() as u8 - 1,
        })))
        .u8(option(page.request.map(|voltage| voltage as u8)))
        .u8(page.mode as u8);
    qc_status(&mut values, page.status);
    qc_offer(&mut values, page.qc);
    snapshot.values(&values);
}

#[inline(never)]
pub fn record_qc3(snapshot: &mut Snapshot, page: &Qc3) {
    let mut values = Values::new(values::QC3);
    values
        .u16(page.target_mv.unwrap_or(0))
        .u8(page.adjusting as u8)
        .u8(page.mode as u8);
    qc_status(&mut values, page.status);
    qc_offer(&mut values, page.qc);
    lines(&mut values, page.lines);
    reading(&mut values, page.reading);
    snapshot.values(&values);
}

/// The probe and the tab it shows on: 0 for QC 2.0, 1 for QC 3.0, 2 for
/// the charger list.
#[inline(never)]
pub fn record_probe(snapshot: &mut Snapshot, header: &Header<'_>, status: Status) {
    let tab = match header {
        Header::Tabs { tabs, current, .. } => match tabs.get(*current) {
            Some(Tab::Qc2) => 0,
            Some(Tab::Qc3) => 1,
            _ => 2,
        },
        Header::Settings => 2,
    };
    let mut values = Values::new(values::PROBE);
    values.u8(tab);
    qc_status(&mut values, status);
    snapshot.values(&values);
}

#[inline(never)]
pub fn record_scp(snapshot: &mut Snapshot, page: &Scp) {
    use firmware_core::single_wire::{Adapter, Status};
    let mut values = Values::new(values::SCP);
    values
        .u8(page.probing as u8)
        .u8(page.mode as u8)
        .u8(option(page.findings.map(|f| f as u8)));
    wire_status(&mut values, page.status);
    scp_adapter(
        &mut values,
        match page.status {
            Some(Status::Detected(Adapter::Scp(adapter))) => Some(adapter),
            _ => None,
        },
    );
    scp_adapter(&mut values, page.selection.map(|s| s.adapter()));
    let output = page.selection.map(|s| s.output());
    values
        .u16(output.map_or(0, |o| o.millivolts()))
        .u16(output.map_or(0, |o| o.milliamps()))
        .u8(option(page.focus.map(|f| f as u8)))
        .u8(page.active as u8);
    reading(&mut values, page.reading);
    snapshot.values(&values);
}

/// What the FCP and AFC tabs share: the levels page's own fields.
fn wire_page(
    values: &mut Values,
    mode: QcMode,
    probing: bool,
    preview: Option<usize>,
    request: Option<u16>,
    status: Option<firmware_core::single_wire::Status>,
) {
    values
        .u8(mode as u8)
        .u8(probing as u8)
        .u8(option(preview.map(|row| row as u8)))
        .u16(request.unwrap_or(0));
    wire_status(values, status);
}

/// The FCP tab, then the adapter's level count (0 before one is found),
/// levels and rated power, 0 when not reported.
#[inline(never)]
pub fn record_fcp(snapshot: &mut Snapshot, page: &Fcp) {
    let mut values = Values::new(values::FCP);
    wire_page(
        &mut values,
        page.mode,
        page.probing,
        page.preview,
        page.request,
        page.status,
    );
    let levels = page.adapter.as_ref().map_or(&[][..], |a| a.levels());
    values.u8(levels.len() as u8);
    for &mv in levels {
        values.u16(mv);
    }
    let power = page.adapter.and_then(|a| a.max_power_mw);
    values.u8(power.is_some() as u8).u32(power.unwrap_or(0));
    snapshot.values(&values);
}

#[inline(never)]
pub fn record_afc(snapshot: &mut Snapshot, page: &Afc) {
    let mut values = Values::new(values::AFC);
    wire_page(
        &mut values,
        page.mode,
        page.probing,
        page.preview,
        page.request,
        page.status,
    );
    values
        .u8(page.levels.is_some() as u8)
        .u8(page.levels.map_or(0, |levels| levels.len() as u8));
    snapshot.values(&values);
}

/// The step (0 zero, else `1 +` the quantity) with its start and
/// adjustment, the refusal and the live reading.
#[inline(never)]
pub fn record_calibration(snapshot: &mut Snapshot, wizard: &Wizard, live: Option<Reading>) {
    let (step, start, adjust) = match wizard.step {
        Step::Zero => (0, None, 0),
        Step::Entry {
            quantity,
            start,
            adjust,
        } => (1 + quantity as u8, start, adjust),
    };
    let mut values = Values::new(values::CALIBRATION);
    values
        .u8(step)
        .u8(start.is_some() as u8)
        .u32(start.unwrap_or(0))
        .u32(adjust as u32)
        .u8(option(wizard.refusal.map(|r| r as u8)));
    reading(&mut values, live);
    snapshot.values(&values);
}
