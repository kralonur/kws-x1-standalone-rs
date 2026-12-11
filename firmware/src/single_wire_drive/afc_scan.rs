//! AFC's Charger-page voltage checks, using the same entry, output checks
//! and reset as the manual trigger.

use firmware_core::afc::{ScanReport, VoltageCheck};
use single_wire_protocols::afc::Voltage;

use super::{DEFAULT_VBUS_MV, DataDrive, LineAdc, LineVoltages, Run, State, Status};

/// Wait in ms after releasing the lines before accepting default VBUS. Two
/// INA226 averaging periods (64 × (1.1 ms bus + 1.1 ms shunt)) rounded up,
/// so a reading from before the reset cannot authorize the next request.
const DEFAULT_SETTLE_MS: u64 = 300;

pub(super) struct Scan {
    step: Step,
    report: ScanReport,
}

enum Step {
    Test(Setpoint),
    Restore { test_12v: bool },
    Done,
}

#[derive(Clone, Copy)]
enum Setpoint {
    V9,
    V12,
}

impl Setpoint {
    fn voltage(self) -> Voltage {
        match self {
            Self::V9 => Voltage::V9,
            Self::V12 => Voltage::V12,
        }
    }
}

impl Scan {
    pub(super) fn new() -> Self {
        Self {
            step: Step::Test(Setpoint::V9),
            report: ScanReport::default(),
        }
    }

    pub(super) fn cancel(&mut self) {
        if !matches!(self.step, Step::Done) {
            self.step = Step::Restore { test_12v: false };
        }
    }

    pub(super) fn update(
        &mut self,
        run: &mut Run,
        drive: &mut DataDrive,
        adc: &mut LineAdc,
        now_ms: u64,
        lines: Option<LineVoltages>,
        vbus_mv: Option<u16>,
    ) -> Status {
        match self.step {
            Step::Test(setpoint) => {
                // The output session opens only after the complete 5 V
                // detection and a default measurement. No separate probe
                // is needed before the first setpoint.
                let entered_output = matches!(run.state, State::Output { .. });
                let status = run.update(
                    drive,
                    adc,
                    now_ms,
                    lines,
                    vbus_mv,
                    Some((setpoint.voltage().millivolts(), 0)),
                );
                let check = match setpoint {
                    Setpoint::V9 => &mut self.report.v9,
                    Setpoint::V12 => &mut self.report.v12,
                };
                // Back during a request must not report it as never tested.
                if entered_output {
                    *check = VoltageCheck::NotVerified;
                }
                match status {
                    Status::Output { applied: true, .. } => *check = VoltageCheck::Verified,
                    Status::Failed(_) if entered_output || matches!(setpoint, Setpoint::V12) => {}
                    _ => return status,
                }
                self.step = Step::Restore {
                    test_12v: matches!(setpoint, Setpoint::V9),
                };
                Status::Stopping
            }
            Step::Restore { test_12v } => {
                let status = run.stop(now_ms, drive, adc, vbus_mv);
                // The ordinary stop may accept 5 V before the monitor has
                // finished a fresh average. Don't use that to advance.
                let settling = matches!(run.state, State::Stopping(since, _)
                    if now_ms.saturating_sub(since) < DEFAULT_SETTLE_MS);
                if status != Status::Stopped || settling {
                    return Status::Stopping;
                }
                self.report.restore_failed =
                    !vbus_mv.is_some_and(|mv| DEFAULT_VBUS_MV.contains(&mv));
                if test_12v && !self.report.restore_failed {
                    // Enter afresh from default even if the 9 V request did
                    // not verify; it tells us nothing about the 12 V result.
                    run.state = State::Releasing(now_ms);
                    self.step = Step::Test(Setpoint::V12);
                    return Status::Entering;
                }
                self.step = Step::Done;
                Status::AfcScanned(self.report)
            }
            Step::Done => Status::AfcScanned(self.report),
        }
    }
}
