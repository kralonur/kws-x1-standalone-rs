//! Explicit state machine for the Charger-page multi-protocol scan.
//!
//! A scan probes legacy protocols in fixed order (`QC → SCP → FCP → AFC`) and
//! runs in one of two modes:
//! - [`ScanMode::Local`]: non-PD charger, keeps all stages in RAM. Navigation
//!   saves Charger and a checkpoint, never permission to repeat a full scan.
//! - [`ScanMode::Persisted`]: PD-capable charger, runs in a PD-silent boot and
//!   persists its stage in `Settings::resume` so a source reset resumes it,
//!   then restarts into `ScanPd` or `CableTest` once AFC confirms safe 5 V.
//!
//! A separate [`Recovery`] starts identification from scratch and can never
//! advance to either voltage test or arm a restart.
//!
//! All stage transitions, stale-attempt guards, Back cancellation (including
//! waiting for AFC's 5 V restoration check), and passthrough/PD aborts live
//! here so invalid scan states are unrepresentable.

use crate::buttons::{Open, Page, QcPage, QcTarget};
use crate::settings::{
    AfcFindings, FcpFindings, NextBoot, QcFindings, ScpFindings, Screen, Settings,
};

/// How often in a row the scan's QC stage or a standalone probe may start in a PD-silent
/// boot. A source that gets no answer to its PD offers cuts VBUS about every 5 s, which
/// restarts the meter, and takes legacy requests only after its last try: four cuts seen.
/// The stages after QC need fewer, as those cuts are over by then.
pub const SILENT_STARTS: u8 = 6;

/// Whether the scan stays in this boot or persists across a PD-silent reboot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanMode {
    /// Non-PD charger: runs in RAM without persisting `ScanQuickCharge`.
    Local,
    /// PD-capable charger: persists each stage across a PD-silent boot, then
    /// restarts into `ScanPd` or `CableTest`.
    Persisted { then_cable_test: bool },
}

/// Active protocol stage of a Charger-page scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanStage {
    /// Probing Quick Charge 2.0 / 3.0 on D+/D−.
    Qc,
    /// Probing Huawei SCP on D+/D−.
    Scp { attempt: u8 },
    /// Probing Huawei FCP on D+/D−.
    Fcp { attempt: u8 },
    /// Probing Samsung AFC (with 9 V / 12 V verification).
    Afc { attempt: u8 },
    /// Back was pressed during AFC: waiting for safe 5 V restoration before
    /// finishing or authorizing any PD restart.
    CancellingAfc {
        attempt: u8,
        restart_on_safe_vbus: bool,
    },
}

/// Result of pressing Back while a scan may be running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    /// No scan was active.
    NotScanning,
    /// AFC shutdown is still running; stay on the AFC page and ignore input.
    WaitingForAfcShutdown,
    /// Scan cancelled immediately; return to the Charger page.
    Cancelled { restart: bool },
}

/// Result of delivering an AFC result to the scan state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfcOutcome {
    /// Not in an AFC scan stage, stale attempt, or pre-Back detection report
    /// that cannot authorize AFC cancellation completion.
    Ignored,
    /// The AFC stage ended (or cancelled safely).
    Finished { keep_adapter: bool, restart: bool },
}

/// A fresh read-only pass after power loss, never a continuation of the
/// voltage tests. Only these two requests can reach the recovery driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Scp(u8),
    Fcp(u8),
}

/// Why this boot did or did not attempt read-only identification. Volatile:
/// completed protocols report their findings separately on Charger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecoveryStatus {
    #[default]
    Ineligible,
    ResetFlags,
    NotCleared,
    BootKey,
    WaitingForPort,
    KeyBeforeQuiet,
    Attempted,
    KeyCancelled,
    PortChanged,
}

/// Explicit state of a Charger-page scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChargerScan {
    #[default]
    Idle,
    /// The local hold was accepted, but no probe or boot marker is armed yet.
    AwaitRelease,
    Recover(Recovery),
    Running {
        mode: ScanMode,
        stage: ScanStage,
    },
}

/// The boot for the scan's PD part, after its last legacy stage.
fn pd_stage(then_cable_test: bool) -> NextBoot {
    if then_cable_test {
        NextBoot::CableTest
    } else {
        NextBoot::ScanPd
    }
}

/// Save the PD part as the scan's next boot, without its legacy stages. If D− `missed`
/// its release, that is the result of each: they all start with the same handshake.
fn skip_legacy(settings: &mut Settings, then_cable_test: bool, missed: bool) {
    settings.clear_findings();
    if missed {
        let failure = crate::single_wire::Failure::NoRelease;
        settings.qc_findings = Some(QcFindings::Failed(qc_protocol::qc2::Failure::NoEntry));
        settings.scp_findings = Some(ScpFindings::failed(failure));
        settings.fcp_findings = Some(FcpFindings::failed(failure));
        settings.afc_findings = Some(AfcFindings::Absent);
    }
    settings.set_next_boot(pd_stage(then_cable_test), Some(Screen::Charger));
}

impl ChargerScan {
    /// Restore a persisted scan from boot settings (or a local Charger probe
    /// when constructed directly on its page), else start idle.
    pub fn from_boot(page: Page, settings: &mut Settings) -> Self {
        settings.silent_starts += u8::from(settings.next_boot.silent());
        let last = settings.silent_starts == SILENT_STARTS;
        if last && settings.next_boot == NextBoot::QuickCharge {
            settings.set_next_boot(NextBoot::Normal, settings.resume);
        }
        if let NextBoot::ScanQuickCharge { then_cable_test } = settings.next_boot {
            // A power loss repeats the stage it hit. Each branch saves in advance where
            // to go on after the last repetition, so that every scan ends.
            let stage = match settings.resume {
                Some(Screen::Scp) => {
                    settings.resume = Some(Screen::Fcp);
                    ScanStage::Scp { attempt: 0 }
                }
                Some(Screen::Fcp) => {
                    settings.resume = Some(Screen::Afc);
                    ScanStage::Fcp { attempt: 0 }
                }
                Some(Screen::Afc) => {
                    settings.set_next_boot(pd_stage(then_cable_test), Some(Screen::Charger));
                    ScanStage::Afc { attempt: 0 }
                }
                _ => {
                    if last {
                        skip_legacy(settings, then_cable_test, true);
                    }
                    ScanStage::Qc
                }
            };
            return Self::Running {
                mode: ScanMode::Persisted { then_cable_test },
                stage,
            };
        }
        if page == Page::Open(Open::Probe(QcPage::Charger)) {
            return Self::Running {
                mode: ScanMode::Local,
                stage: ScanStage::Qc,
            };
        }
        Self::Idle
    }

    /// True while any scan stage (including AFC cancellation) is active.
    pub fn is_running(self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// True in a scan's stages after Quick Charge, which do not count their starts.
    pub(crate) fn is_past_qc(self) -> bool {
        matches!(self, Self::Running { stage, .. } if stage != ScanStage::Qc)
    }

    /// True while a persisted (PD-silent) scan is active.
    pub fn is_persisted(self) -> bool {
        matches!(
            self,
            Self::Running {
                mode: ScanMode::Persisted { .. },
                ..
            }
        )
    }

    /// True while one of the single-wire stages (SCP, FCP, AFC, or AFC
    /// cancellation) is active.
    pub fn is_wire_stage(self) -> bool {
        matches!(self, Self::Recover(_)) || self.is_past_qc()
    }

    /// True while waiting for AFC shutdown to confirm safe 5 V VBUS.
    pub fn is_cancelling_afc(self) -> bool {
        matches!(
            self,
            Self::Running {
                stage: ScanStage::CancellingAfc { .. },
                ..
            }
        )
    }

    /// The screen locked in place while the scan runs.
    pub fn page(self) -> Option<Page> {
        if let Self::Recover(probe) = self {
            return Some(Page::Open(match probe {
                Recovery::Scp(_) => Open::Scp,
                Recovery::Fcp(_) => Open::Fcp,
            }));
        }
        let Self::Running { mode, stage } = self else {
            return None;
        };
        Some(match stage {
            ScanStage::Qc => match mode {
                ScanMode::Local => Page::Open(Open::Probe(QcPage::Charger)),
                ScanMode::Persisted { .. } => Page::Open(Open::Probe(QcPage::Qc2)),
            },
            ScanStage::Scp { .. } => Page::Open(Open::Scp),
            ScanStage::Fcp { .. } => Page::Open(Open::Fcp),
            ScanStage::Afc { .. } | ScanStage::CancellingAfc { .. } => Page::Open(Open::Afc),
        })
    }

    /// The line-trigger target driven by the active scan stage.
    pub fn qc_request(self) -> Option<QcTarget> {
        if let Self::Recover(probe) = self {
            return Some(QcTarget::Recover(probe));
        }
        let Self::Running { stage, .. } = self else {
            return None;
        };
        Some(match stage {
            ScanStage::Qc => QcTarget::Detect,
            ScanStage::Scp { attempt } => QcTarget::Scp(attempt),
            ScanStage::Fcp { attempt } => QcTarget::Fcp(attempt),
            ScanStage::Afc { attempt } => QcTarget::AfcScan(attempt),
            ScanStage::CancellingAfc { attempt, .. } => QcTarget::AfcCancel(attempt),
        })
    }

    /// Begin a local (non-PD) Charger scan in RAM.
    pub fn start_local(&mut self) {
        *self = Self::Running {
            mode: ScanMode::Local,
            stage: ScanStage::Qc,
        };
    }

    /// Schedule a persisted Charger scan for the next PD-silent boot.
    pub fn schedule_persisted(settings: &mut Settings, then_cable_test: bool) {
        // Don't carry this attachment's earlier probes into a new scan.
        settings.clear_findings();
        settings.set_next_boot(
            NextBoot::ScanQuickCharge { then_cable_test },
            Some(Screen::Qc2),
        );
    }

    /// Whether [`Self::skip_to_pd`] applies.
    pub fn can_skip(self) -> bool {
        self.is_persisted() && !self.is_past_qc()
    }

    /// End a persisted scan's legacy part in its Quick Charge stage ([`skip_legacy`]).
    /// Returns whether there was one, and the PD part has to be started.
    pub fn skip_to_pd(&mut self, settings: &mut Settings, missed: bool) -> bool {
        let Self::Running {
            mode: ScanMode::Persisted { then_cable_test },
            stage: ScanStage::Qc,
        } = *self
        else {
            return false;
        };
        skip_legacy(settings, then_cable_test, missed);
        *self = Self::Idle;
        true
    }

    /// Returns true only when the QC stage advances to SCP.
    pub fn finish_qc(
        &mut self,
        settings: &mut Settings,
        findings: QcFindings,
        next_scp_attempt: u8,
    ) -> bool {
        let Self::Running {
            mode,
            stage: ScanStage::Qc,
        } = *self
        else {
            return false;
        };
        settings.clear_findings();
        settings.qc_findings = Some(findings);
        if let ScanMode::Persisted { then_cable_test } = mode {
            // Not only the screen: the last start has saved the PD part already.
            let boot = NextBoot::ScanQuickCharge { then_cable_test };
            settings.set_next_boot(boot, Some(Screen::Scp));
        }
        *self = Self::Running {
            mode,
            stage: ScanStage::Scp {
                attempt: next_scp_attempt,
            },
        };
        true
    }

    /// Consume a matching SCP result. Recovery can stop here on failure.
    pub fn finish_scp(
        &mut self,
        settings: &mut Settings,
        attempt: u8,
        findings: ScpFindings,
        next_fcp_attempt: u8,
    ) -> bool {
        if matches!(*self, Self::Recover(Recovery::Scp(current)) if current == attempt) {
            settings.scp_findings = Some(findings);
            // Only a definite answer warrants another handshake.
            *self = match findings {
                ScpFindings::Confirmed | ScpFindings::Absent => {
                    Self::Recover(Recovery::Fcp(next_fcp_attempt))
                }
                ScpFindings::Failed(_) | ScpFindings::Unverified => Self::Idle,
            };
            return true;
        }
        let Self::Running {
            mode,
            stage: ScanStage::Scp { attempt: current },
        } = *self
        else {
            return false;
        };
        if attempt != current {
            return false;
        }
        settings.scp_findings = Some(findings);
        if findings != ScpFindings::Confirmed {
            settings.scp_ratings = None;
        }
        settings.fcp_findings = None;
        if matches!(mode, ScanMode::Persisted { .. }) {
            settings.resume = Some(Screen::Fcp);
        }
        *self = Self::Running {
            mode,
            stage: ScanStage::Fcp {
                attempt: next_fcp_attempt,
            },
        };
        true
    }

    /// Consume a matching FCP result. Only a full scan advances to AFC.
    pub fn finish_fcp(
        &mut self,
        settings: &mut Settings,
        attempt: u8,
        findings: FcpFindings,
        next_afc_attempt: u8,
    ) -> bool {
        if matches!(*self, Self::Recover(Recovery::Fcp(current)) if current == attempt) {
            settings.fcp_findings = Some(findings);
            *self = Self::Idle;
            return true;
        }
        let Self::Running {
            mode,
            stage: ScanStage::Fcp { attempt: current },
        } = *self
        else {
            return false;
        };
        if attempt != current {
            return false;
        }
        settings.fcp_findings = Some(findings);
        settings.afc_findings = None;
        if matches!(mode, ScanMode::Persisted { .. }) {
            settings.resume = Some(Screen::Afc);
        }
        *self = Self::Running {
            mode,
            stage: ScanStage::Afc {
                attempt: next_afc_attempt,
            },
        };
        true
    }

    /// Complete the AFC stage (or its post-Back safe-VBUS shutdown) for
    /// `attempt`.
    pub fn finish_afc(
        &mut self,
        settings: &mut Settings,
        attempt: u8,
        findings: AfcFindings,
        silent: bool,
    ) -> AfcOutcome {
        match *self {
            Self::Running {
                stage:
                    ScanStage::CancellingAfc {
                        attempt: current,
                        restart_on_safe_vbus,
                    },
                ..
            } if attempt == current => {
                // A detection failure may have been published just before Back.
                // Only the scan's completed shutdown can authorize a restart.
                let AfcFindings::Scanned(report) = findings else {
                    return AfcOutcome::Ignored;
                };
                settings.set_next_boot(NextBoot::Normal, None);
                settings.afc_findings = (report != Default::default()).then_some(findings);
                *self = Self::Idle;
                AfcOutcome::Finished {
                    keep_adapter: false,
                    restart: restart_on_safe_vbus && !report.restore_failed,
                }
            }
            Self::Running {
                mode,
                stage: ScanStage::Afc { attempt: current },
            } if attempt == current => {
                if findings.restore_failed() {
                    // Never start the PD phase when AFC could not confirm 5 V.
                    settings.set_next_boot(NextBoot::Normal, None);
                    settings.afc_findings = Some(findings);
                    *self = Self::Idle;
                    return AfcOutcome::Finished {
                        keep_adapter: false,
                        restart: false,
                    };
                }
                settings.afc_findings = Some(findings);
                let keep_adapter =
                    matches!(findings, AfcFindings::Detected | AfcFindings::Scanned(_));
                *self = Self::Idle;
                match mode {
                    ScanMode::Persisted { then_cable_test } if silent => {
                        settings.set_next_boot(pd_stage(then_cable_test), Some(Screen::Charger));
                        AfcOutcome::Finished {
                            keep_adapter,
                            restart: true,
                        }
                    }
                    ScanMode::Local | ScanMode::Persisted { .. } => {
                        settings.set_next_boot(NextBoot::Normal, None);
                        AfcOutcome::Finished {
                            keep_adapter,
                            restart: false,
                        }
                    }
                }
            }
            _ => AfcOutcome::Ignored,
        }
    }

    /// Handle Back during an active scan. AFC transitions into
    /// [`ScanStage::CancellingAfc`] until VBUS returns safely to 5 V.
    pub fn cancel(&mut self, settings: &mut Settings, silent: bool) -> CancelOutcome {
        match *self {
            Self::Idle => CancelOutcome::NotScanning,
            Self::AwaitRelease | Self::Recover(_) => {
                *self = Self::Idle;
                CancelOutcome::Cancelled { restart: false }
            }
            Self::Running {
                stage: ScanStage::CancellingAfc { .. },
                ..
            } => CancelOutcome::WaitingForAfcShutdown,
            Self::Running {
                mode,
                stage: ScanStage::Afc { attempt },
            } => {
                // A power loss during shutdown must not resume the cancelled scan.
                settings.set_next_boot(NextBoot::Normal, None);
                *self = Self::Running {
                    mode,
                    stage: ScanStage::CancellingAfc {
                        attempt,
                        restart_on_safe_vbus: matches!(mode, ScanMode::Persisted { .. }) && silent,
                    },
                };
                CancelOutcome::WaitingForAfcShutdown
            }
            Self::Running { mode, .. } => {
                *self = Self::Idle;
                match mode {
                    ScanMode::Persisted { .. } => {
                        settings.set_next_boot(NextBoot::Normal, None);
                        CancelOutcome::Cancelled { restart: silent }
                    }
                    ScanMode::Local => CancelOutcome::Cancelled { restart: false },
                }
            }
        }
    }

    /// Abort any active or persisted scan when entering passthrough mode.
    pub fn abort_for_passthrough(&mut self, settings: &mut Settings) {
        if self.is_persisted() || matches!(settings.next_boot, NextBoot::ScanQuickCharge { .. }) {
            settings.clear_findings();
        }
        *self = Self::Idle;
    }

    /// Abort an in-RAM local scan when a live PD session takes ownership.
    pub fn abort_local(&mut self) {
        if matches!(
            self,
            Self::AwaitRelease
                | Self::Recover(_)
                | Self::Running {
                    mode: ScanMode::Local,
                    ..
                }
        ) {
            *self = Self::Idle;
        }
    }
}
