use super::*;
use firmware_core::settings::{AfcFindings, FcpFindings, QcFindings, ScpFindings};
use qc_protocol::detect::Report;
use qc_protocol::qc2::{Failure, Voltage};
use qc_protocol::qc3::{MIN_MV, STEP_MV};
use single_wire_protocols::scp::{Capabilities, Step};

pub(super) fn single_wire_error(error: firmware_core::single_wire::Failure) -> Label {
    use firmware_core::single_wire::{Failure, LineFault};
    use single_wire_protocols::Error;
    let mut label = Label::new();
    if let Failure::Read { register, .. } = error {
        let hex = b"0123456789ABCDEF";
        label = label.push(b"0x").push(&[
            hex[usize::from(register >> 4)],
            hex[usize::from(register & 0xf)],
            b' ',
        ]);
    }
    let message = match error {
        Failure::Entry => "LEGACY ENTRY FAILED",
        Failure::NoShort => "D- DID NOT FOLLOW D+",
        Failure::NoRelease => "D- STAYED HIGH",
        Failure::DriveLevel => "LINE LEVEL CHECK FAILED",
        Failure::Line(fault) => match fault {
            LineFault::Unreadable => "ADC FAILED BEFORE REPLY",
            LineFault::DpLow => "D+ LOW BEFORE REPLY",
            LineFault::DpHigh => "D+ HIGH BEFORE REPLY",
            LineFault::DmHigh => "D- HIGH BEFORE REPLY",
        },
        Failure::LineAfterReply(fault) => match fault {
            LineFault::Unreadable => "ADC FAILED AFTER REPLY",
            LineFault::DpLow => "D+ LOW AFTER REPLY",
            LineFault::DpHigh => "D+ HIGH AFTER REPLY",
            LineFault::DmHigh => "D- HIGH AFTER REPLY",
        },
        Failure::Vbus => "VBUS CHECK FAILED",
        Failure::Clock => "MICROSECOND CLOCK FAILED",
        Failure::Silent => "FIRST EXCHANGE TIMEOUT",
        Failure::NoPing => "NO PING RESPONSE",
        Failure::RegisterPing => "REGISTER PING TIMEOUT",
        Failure::Control(error) => match error {
            single_wire_protocols::control::ControlError::Wire(error) => {
                return single_wire_error(Failure::Wire(error));
            }
            single_wire_protocols::control::ControlError::Request(_) => "UNSUPPORTED SETPOINT",
            single_wire_protocols::control::ControlError::Readback => "REGISTER READBACK FAILED",
            single_wire_protocols::control::ControlError::Protection => "PROTECTION / MODE LOST",
        },
        // Leave room for the address in the 24-column Charger rows.
        Failure::Read {
            error: Error::Timeout,
            ..
        } => "OPEN PING TIMEOUT",
        Failure::Read {
            error: Error::DataTimeout,
            ..
        } => "DATA TIMEOUT",
        Failure::Read {
            error: Error::Framing,
            ..
        } => "BAD SYNC OR PING",
        Failure::Read { error, .. } | Failure::Wire(error) => match error {
            Error::Transport(never) => match never {},
            Error::Timing => "EDGE TIMING FAILED",
            Error::SlowSample => "RX SAMPLE TOO SLOW",
            Error::LateSample => "RX SAMPLE LATE",
            Error::LongSync => "TX SYNC TOO LONG",
            Error::LongPulse => "TX HOLD TOO LONG",
            Error::Timeout => "TRANSACTION TIMEOUT",
            Error::ReplyPingTimeout => "REPLY PING TIMEOUT",
            Error::DataTimeout => "REGISTER DATA TIMEOUT",
            Error::FinalPingTimeout => "FINAL PING TIMEOUT",
            Error::Framing => "INVALID SYNC OR PING",
            Error::Parity => "PARITY CHECK FAILED",
            Error::Crc => "CRC CHECK FAILED",
            Error::Nack => "REGISTER REJECTED",
            Error::Ack => "INVALID ACK BYTE",
            Error::NotScp => "TYPE NOT PROGRAMMABLE",
            Error::NotFcp => "NO FCP VOLTAGES",
        },
    };
    label.push(message.as_bytes())
}

/// The SCP card's one line, laid out as a PPS or AVS range: the voltage
/// range, the maximum current and, only when the adapter reports it, the
/// rated power. Power is never derived from the voltage and current maxima,
/// which need not be available together. Steps are on Charger info.
pub(super) fn scp_range(cap: Capabilities) -> Label {
    let line = Label::new()
        .hundredths(u32::from(cap.min_mv))
        .push(b"-")
        .hundredths(u32::from(cap.max_mv))
        .push(b"V  ")
        .hundredths(u32::from(cap.max_ma))
        .push(b"A");
    // Whole watts as EPR AVS shows them; a tenth only when there is one.
    match cap.max_power_dw {
        Some(dw) if dw % 10 == 0 => line.push(b"  ").fixed(u32::from(dw / 10), 0).push(b"W"),
        Some(dw) => line.push(b"  ").fixed(u32::from(dw), 1).push(b"W"),
        None => line,
    }
}

/// Keep the positive pair in its original format. For missing steps show
/// which register answered, including either encoding of zero (Table B.19).
pub(super) fn scp_steps(cap: Capabilities) -> Label {
    fn step(label: Label, reply: Step, unit: &[u8]) -> Label {
        match (reply, reply.value()) {
            (_, Some(size)) => label.fixed(u32::from(size), 0).push(unit),
            (Step::Nack, _) => label.push(b"NACK"),
            (Step::Ack(0), _) => label.push(b"0x00"),
            (Step::Ack(0x80), _) => label.push(b"0x80"),
            _ => label.push(b"?"),
        }
    }

    let label = Label::new().push(b"STEP: ");
    if cap.vstep_mv.value().is_some() && cap.istep_ma.value().is_some() {
        let volts = step(label, cap.vstep_mv, b"MV");
        step(volts.push(b" / "), cap.istep_ma, b"MA")
    } else {
        let volts = step(label.push(b"V="), cap.vstep_mv, b"MV");
        step(volts.push(b" I="), cap.istep_ma, b"MA")
    }
}

pub(super) fn missing_scp_rating(cap: Capabilities) -> Option<&'static str> {
    if cap.vstep_mv.value().is_none() || cap.istep_ma.value().is_none() {
        Some("STEPS MISSING")
    } else if cap.max_power_dw.is_none() {
        Some("POWER MISSING")
    } else {
        None
    }
}

pub fn scp_charger_lines(
    findings: Option<ScpFindings>,
    ratings: Option<Capabilities>,
    status: Option<firmware_core::single_wire::Status>,
) -> Lines {
    let mut rows = [[b' '; 24]; 8];
    let mut row = 0;
    let mut line = |text: &[u8]| {
        if let Some(target) = rows.get_mut(row) {
            for (cell, &byte) in target.iter_mut().zip(text) {
                *cell = byte;
            }
            row += 1;
        }
    };
    line(b"SUPERCHARGE (SCP)");
    match findings {
        Some(ScpFindings::Confirmed) => {
            let ratings = if let Some(firmware_core::single_wire::Status::Detected(
                firmware_core::single_wire::Adapter::Scp(adapter),
            )) = status
            {
                line(match adapter.modes {
                    single_wire_protocols::scp::Modes::LowVoltage => b"SCP DETECTED (LVC)",
                    single_wire_protocols::scp::Modes::HighVoltage => b"SCP DETECTED (HVC)",
                    single_wire_protocols::scp::Modes::Both => b"SCP DETECTED (LVC+HVC)",
                });
                adapter.capabilities
            } else {
                line(b"SCP DETECTED");
                ratings
            };
            if let Some(cap) = ratings {
                let vout = Label::new()
                    .push(b"RATED V: ")
                    .fixed(u32::from(cap.min_mv) / 100, 1)
                    .push(b"-")
                    .fixed(u32::from(cap.max_mv) / 100, 1)
                    .push(b"V");
                line(vout.as_str().as_bytes());
                let iout = Label::new()
                    .push(b"RATED I: ")
                    .hundredths(u32::from(cap.min_ma))
                    .push(b"-")
                    .hundredths(u32::from(cap.max_ma))
                    .push(b"A");
                line(iout.as_str().as_bytes());
                line(scp_steps(cap).as_str().as_bytes());
                if let Some(reason) = missing_scp_rating(cap) {
                    let why = Label::new().push(b"READ ONLY: ").push(reason.as_bytes());
                    line(why.as_str().as_bytes());
                }
                if let Some(dw) = cap.max_power_dw {
                    let power = Label::new()
                        .push(b"MAX POWER: ")
                        .fixed(u32::from(dw), 1)
                        .push(b"W");
                    line(power.as_str().as_bytes());
                }
            } else {
                line(b"TYPE REGISTER VERIFIED");
                line(b"RATINGS NOT AVAILABLE");
                line(b"READ ONLY");
            }
        }
        Some(ScpFindings::Unverified | ScpFindings::Failed(_)) => {
            line(b"SCP NOT VERIFIED");
            if let Some(ScpFindings::Failed(error)) = findings {
                line(single_wire_error(error).as_str().as_bytes());
            } else if let Some(firmware_core::single_wire::Status::Failed(error)) = status {
                line(single_wire_error(error).as_str().as_bytes());
            }
            line(b"SUPPORT NOT DETERMINED");
        }
        Some(ScpFindings::Absent) => {
            line(b"NO SCP");
            if let Some(firmware_core::single_wire::Status::Failed(error)) = status {
                line(single_wire_error(error).as_str().as_bytes());
            }
        }
        None => {
            line(b"NOT TESTED YET");
        }
    }
    rows
}

/// The charger page's FCP section, after SCP's and laid out the same: the
/// test's findings and any saved failure, with the full list of voltages
/// when this boot ran it.
pub fn fcp_charger_lines(
    findings: Option<FcpFindings>,
    adapter: Option<single_wire_protocols::fcp::Adapter>,
    status: Option<firmware_core::single_wire::Status>,
    scan_pending: bool,
) -> Lines {
    let mut rows = [[b' '; 24]; 8];
    let mut row = 0;
    let mut line = |text: &[u8]| {
        if let Some(target) = rows.get_mut(row) {
            for (cell, &byte) in target.iter_mut().zip(text) {
                *cell = byte;
            }
            row += 1;
        }
    };
    line(b"FAST CHARGE (FCP)");
    let failure = match status {
        Some(firmware_core::single_wire::Status::Failed(error)) => Some(single_wire_error(error)),
        _ => None,
    };
    match findings {
        Some(FcpFindings::Detected {
            max_mv,
            max_power_mw,
        }) => {
            line(b"FCP DETECTED");
            let vout = match adapter {
                Some(adapter) => adapter
                    .levels()
                    .iter()
                    .enumerate()
                    .fold(Label::new().push(b"VOUT: "), |label, (index, &mv)| {
                        let label = if index > 0 { label.push(b" / ") } else { label };
                        label.fixed(u32::from(mv) / 100, 1)
                    })
                    .push(b"V"),
                None => Label::new()
                    .push(b"VOUT: UP TO ")
                    .fixed(u32::from(max_mv) / 100, 1)
                    .push(b"V"),
            };
            line(vout.as_str().as_bytes());
            if let Some(mw) = max_power_mw {
                let power = Label::new()
                    .push(b"MAX POWER: ")
                    .fixed(mw / 100, 1)
                    .push(b"W");
                line(power.as_str().as_bytes());
            }
        }
        Some(FcpFindings::Unverified | FcpFindings::Failed(_)) => {
            line(b"FCP NOT VERIFIED");
            if let Some(FcpFindings::Failed(error)) = findings {
                line(single_wire_error(error).as_str().as_bytes());
            } else if let Some(failure) = failure {
                line(failure.as_str().as_bytes());
            }
            line(b"SUPPORT NOT DETERMINED");
        }
        Some(FcpFindings::Absent) => {
            line(b"NO FCP");
            if let Some(failure) = failure {
                line(failure.as_str().as_bytes());
            }
        }
        None => line(b"NOT TESTED YET"),
    }
    if !scan_pending {
        line(b"HOLD OK: FULL RESCAN");
    }
    rows
}

/// The charger page's AFC detection and any measured voltage checks.
pub fn afc_charger_lines(
    findings: Option<AfcFindings>,
    status: Option<firmware_core::single_wire::Status>,
    scan_pending: bool,
) -> Lines {
    let mut rows = [[b' '; 24]; 8];
    let mut row = 0;
    let mut line = |text: &[u8]| {
        if let Some(target) = rows.get_mut(row) {
            for (cell, &byte) in target.iter_mut().zip(text) {
                *cell = byte;
            }
            row += 1;
        }
    };
    line(b"SAMSUNG AFC");
    let failure = match status {
        Some(firmware_core::single_wire::Status::Failed(error)) => Some(single_wire_error(error)),
        _ => None,
    };
    match findings {
        Some(AfcFindings::Detected | AfcFindings::Scanned(_)) => {
            use firmware_core::afc::VoltageCheck;
            if let Some(AfcFindings::Scanned(report)) = findings
                && report.restore_failed
            {
                line(b"5V RETURN NOT VERIFIED");
                line(b"UNPLUG AND RECONNECT");
                // Back can cancel before the initial exchange has completed.
                if report.v9 == VoltageCheck::NotTested {
                    return rows;
                }
            }
            line(b"AFC DETECTED");
            line(b"5V EXCHANGE CHECKED");
            if let Some(AfcFindings::Scanned(report)) = findings {
                for (prefix, check) in [(b"9V: ".as_slice(), report.v9), (b"12V: ", report.v12)] {
                    let result = match check {
                        VoltageCheck::NotTested => b"NOT TESTED".as_slice(),
                        VoltageCheck::NotVerified => b"NOT VERIFIED",
                        VoltageCheck::Verified => b"VERIFIED",
                    };
                    line(Label::new().push(prefix).push(result).as_str().as_bytes());
                }
                if report.restore_failed {
                    return rows;
                }
            } else {
                line(b"9V/12V NOT TESTED");
            }
        }
        Some(AfcFindings::Unverified) => {
            line(b"AFC NOT VERIFIED");
            if let Some(failure) = failure {
                line(failure.as_str().as_bytes());
            }
            line(b"SUPPORT NOT DETERMINED");
        }
        Some(AfcFindings::Absent) => {
            line(b"NO AFC");
            if let Some(failure) = failure {
                line(failure.as_str().as_bytes());
            }
        }
        None => line(b"NOT TESTED YET"),
    }
    if !scan_pending {
        line(b"HOLD OK: FULL RESCAN");
    }
    rows
}

/// The Quick Charge 3.0 step range, from 3.6 V to the class maximum, e.g.
/// "3.6-12V by 0.2V"; `None` without steps.
pub(super) fn step_range(report: Report) -> Option<Label> {
    Some(
        step_span(report)?
            .push(b" by ")
            .push(step_size().as_str().as_bytes()),
    )
}

/// From 3.6 V to the class maximum, e.g. "3.6-12V"; `None` without steps.
pub(super) fn step_span(report: Report) -> Option<Label> {
    if !report.steps {
        return None;
    }
    let max = if report.v20 {
        Voltage::V20
    } else {
        Voltage::V12
    };
    Some(
        Label::new()
            .fixed(u32::from(MIN_MV) / 100, 1)
            .push(b"-")
            .fixed(u32::from(max.millivolts()) / 1000, 0)
            .push(b"V"),
    )
}

/// "0.2V", the Quick Charge 3.0 step.
pub(super) fn step_size() -> Label {
    Label::new().fixed(u32::from(STEP_MV) / 100, 1).push(b"V")
}

/// Sections of the charger page's Quick Charge part: Quick Charge 2.0 and
/// 3.0 apart after a probe, one otherwise.
pub fn qc_charger_sections(findings: Option<QcFindings>) -> u32 {
    if matches!(findings, Some(QcFindings::Detected(_))) {
        2
    } else {
        1
    }
}

/// Section `section` of [`qc_charger_sections`]: what each Quick Charge
/// version took in the last probe, or how to get one.
pub fn qc_charger_lines(
    findings: Option<QcFindings>,
    mode: QcMode,
    section: u32,
    scan_pending: bool,
) -> Lines {
    let mut rows = [[b' '; 24]; 8];
    let mut row = 0;
    let mut line = |text: &[u8]| {
        for (cell, &byte) in rows[row].iter_mut().zip(text) {
            *cell = byte.to_ascii_uppercase();
        }
        row += 1;
    };
    match findings {
        Some(QcFindings::Detected(report)) if section == 0 => {
            line(b"QUICK CHARGE 2.0");
            line(if !report.v9 {
                b"ENTRY OK, 9V UNVERIFIED"
            } else if report.v20 {
                b"CLASS B, UP TO 20V"
            } else if report.v12 {
                b"CLASS A, UP TO 12V"
            } else {
                b"VERIFIED UP TO 9V"
            });
            let fixed: [(&[u8], bool); 4] = [
                (b"5V ", true),
                (b"9V ", report.v9),
                (b"12V", report.v12),
                (b"20V", report.v20),
            ];
            for (volts, taken) in fixed {
                let answer: &[u8] = if taken { b"  YES" } else { b"  NO" };
                line(Label::new().push(volts).push(answer).as_str().as_bytes());
            }
        }
        Some(QcFindings::Detected(report)) => {
            line(b"QUICK CHARGE 3.0");
            match step_span(report) {
                Some(span) => {
                    line(b"SUPPORTED");
                    line(
                        Label::new()
                            .push(b"RANGE ")
                            .push(span.as_str().as_bytes())
                            .as_str()
                            .as_bytes(),
                    );
                    line(
                        Label::new()
                            .push(b"STEP ")
                            .push(step_size().as_str().as_bytes())
                            .as_str()
                            .as_bytes(),
                    );
                }
                None => {
                    line(b"NOT SUPPORTED");
                    line(b"NO 0.2V STEPS");
                }
            }
        }
        Some(QcFindings::Failed(Failure::NotDcp)) => {
            line(b"QUICK CHARGE");
            line(b"NOT A CHARGING PORT");
            line(b"D+ D- NOT SHORTED");
        }
        Some(QcFindings::Failed(Failure::NoEntry)) => {
            line(b"QUICK CHARGE");
            line(b"NO QUICK CHARGE");
            line(b"D- STAYED HIGH");
        }
        None if mode == QcMode::Pd => {
            line(b"QUICK CHARGE");
            line(b"NOT SCANNED YET");
            if !scan_pending {
                line(b"HOLD OK: FULL RESCAN");
                line(b"(QC/SCP/FCP/AFC AND PD)");
            }
        }
        None => {
            line(b"QUICK CHARGE");
            line(b"NOT TESTED YET");
            if !scan_pending {
                line(b"HOLD OK: FULL SCAN");
                line(b"(QC/SCP/FCP/AFC)");
            }
        }
    }
    rows
}
