use super::*;
use firmware_core::buttons::LogFocus;

#[cfg(not(feature = "charging-logs"))]
pub fn csv_notice<D: Target>(target: &mut D, title: &str, detail: &str) {
    notice(target, title, detail, CYAN);
}

/// `stalled`: recording is on but no readings arrive, so nothing is saved.
#[cfg(not(feature = "charging-logs"))]
pub fn csv_recording<D: Target>(target: &mut D, overview: bool, stalled: bool) {
    let color = if stalled { YELLOW } else { Rgb565::RED };
    if overview {
        text(
            target,
            &BOLD,
            if stalled { "NO DATA" } else { "REC" },
            Point::new(RIGHT - 3 * GROUP_DOT_PITCH, TITLE_BASELINE),
            HorizontalAlignment::Right,
            color,
        );
    } else {
        // The narrow header margin keeps live Graph / FFT digits unobstructed.
        fill(
            target,
            Rectangle::new(Point::new(0, 5), Size::new(5, 9)),
            color,
        );
    }
}

pub fn draw_recording_badge<D: Target>(target: &mut D, badge: &str) {
    // Clear of the Overview tab strip on the left and group dots on the right.
    const BADGE_RIGHT: i32 = RIGHT - 3 * GROUP_DOT_PITCH;
    if let Some(snapshot) = target.snapshot() {
        super::values::record_badge(snapshot, badge);
    }
    text(
        target,
        &BOLD,
        badge,
        Point::new(BADGE_RIGHT, TITLE_BASELINE),
        HorizontalAlignment::Right,
        ORANGE,
    );
}

#[inline(never)]
pub fn draw_menu<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    focus: LogFocus,
    recording: bool,
    message: &str,
    save: firmware_core::settings::SaveStatus,
    hold: u8,
) {
    draw_header(target, header);
    if focus == LogFocus::Confirm {
        let baseline = SETTINGS_BASELINE + SETTINGS_PITCH;
        sweep(
            target,
            Rectangle::new(
                Point::new(4, baseline - 13),
                Size::new(232, SETTINGS_ROW_HEIGHT),
            ),
            hold,
        );
        text(
            target,
            &ROW,
            "ERASE ALL CHARGING LOGS?",
            Point::new(LEFT, baseline),
            HorizontalAlignment::Left,
            ORANGE,
        );
        text(
            target,
            &PLAIN,
            "Export first. Use OFF/PASS at 5 V.",
            Point::new(LEFT, baseline + SETTINGS_PITCH),
            HorizontalAlignment::Left,
            WHITE,
        );
        hint(target, header, "Hold OK 2s to erase  BACK cancel");
        return;
    }
    text(
        target,
        &BOLD,
        "CHARGING LOGS",
        Point::new(LEFT, SETTINGS_BASELINE),
        HorizontalAlignment::Left,
        WHITE,
    );
    for (i, (row, label)) in [
        (
            LogFocus::Recording,
            if recording {
                "STOP RECORDING"
            } else {
                "START RECORDING"
            },
        ),
        (LogFocus::Clear, "CLEAR LOGS"),
    ]
    .into_iter()
    .enumerate()
    {
        let baseline = SETTINGS_BASELINE + (i as i32 + 1) * SETTINGS_PITCH;
        if row == focus {
            rounded_outline(
                target,
                Rectangle::new(
                    Point::new(4, baseline - 13),
                    Size::new(232, SETTINGS_ROW_HEIGHT),
                ),
                CORNER,
                YELLOW,
            );
        }
        text(
            target,
            &ROW,
            label,
            Point::new(LEFT + 14, baseline),
            HorizontalAlignment::Left,
            if row == focus { WHITE } else { MUTED },
        );
    }
    text(
        target,
        &PLAIN,
        message,
        Point::new(LEFT, SETTINGS_BASELINE + 3 * SETTINGS_PITCH),
        HorizontalAlignment::Left,
        CYAN,
    );
    text(
        target,
        &PLAIN,
        if save == firmware_core::settings::SaveStatus::Saved {
            "Hold LEFT + RIGHT to start/stop"
        } else {
            "SETTINGS NOT SAVED"
        },
        Point::new(LEFT, STATUS_BASELINE),
        HorizontalAlignment::Left,
        MUTED,
    );
    hint(target, header, "< > row  OK pick  BACK exit");
}

pub fn draw_boot_notice<D: Target>(target: &mut D, export: Result<(), &str>) {
    match export {
        Ok(()) => notice(
            target,
            "USB LOG EXPORT",
            "Read-only - copy logs to PC",
            CYAN,
        ),
        Err(reason) => notice(target, "USB EXPORT BLOCKED!", reason, Rgb565::RED),
    }
}

/// A short message across the hint line, such as a snapshot's result.
#[inline(never)]
pub fn draw_toast<D: Target>(target: &mut D, message: &str) {
    fill(
        target,
        Rectangle::new(
            Point::new(0, HINT_BASELINE - TOAST_HEIGHT + 2),
            Size::new(u32::from(firmware_core::panel::WIDTH), TOAST_HEIGHT as u32),
        ),
        BLACK,
    );
    text(
        target,
        &BOLD,
        message,
        Point::new(LEFT, HINT_BASELINE),
        HorizontalAlignment::Left,
        ORANGE,
    );
}
/// The toast's band in pixels, enough for the bold font. Chosen.
const TOAST_HEIGHT: i32 = 14;
