use super::overview::OVERVIEW_HEIGHT;
use super::pd_triggers::value_box;
use super::*;
use firmware_core::buttons::SettingsFocus;
use firmware_core::calibration::{Calibration, Quantity, Step, Wizard};
use firmware_core::settings::{BRIGHTNESS_PERCENT, Item, Rotation, Settings};

/// The frame round a settings value while Left/Right change it.
fn value_frame<D: Target>(target: &mut D, left: i32, baseline: i32) {
    rounded_outline(
        target,
        Rectangle::new(
            Point::new(left, baseline - 13),
            Size::new(78, SETTINGS_ROW_HEIGHT),
        ),
        CORNER,
        YELLOW,
    );
}

/// The settings page: the cursor row is highlighted, and the value being
/// changed is framed.
#[inline(never)]
pub fn draw_settings<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    settings: Settings,
    focus: SettingsFocus,
    save_status: firmware_core::settings::SaveStatus,
    // The reset hold's progress over the calibration row, out of
    // [`RESET_STEPS`].
    reset_hold: u8,
) {
    if let Some(snapshot) = target.snapshot() {
        values::record_settings(snapshot, settings, focus, save_status, reset_hold);
    }
    draw_header(target, header);
    let large = firmware_core::buttons::large_text();
    // Rows, their cursor and their values share one face.
    let row_font = if large { &BOLD } else { &ROW };
    for (index, item) in Item::ALL.into_iter().enumerate() {
        let baseline = SETTINGS_BASELINE + index as i32 * SETTINGS_PITCH;
        let selected = item == focus.row();
        if selected && item == Item::Calibration {
            sweep(
                target,
                Rectangle::new(
                    Point::new(4, baseline - 13),
                    Size::new(232, SETTINGS_ROW_HEIGHT),
                ),
                reset_hold,
            );
        }
        if selected {
            // Dim while its value is being changed, which then takes the
            // highlight.
            rounded_outline(
                target,
                Rectangle::new(
                    Point::new(4, baseline - 13),
                    Size::new(232, SETTINGS_ROW_HEIGHT),
                ),
                CORNER,
                if focus == SettingsFocus::Row(item) {
                    YELLOW
                } else {
                    RULE
                },
            );
            text(
                target,
                row_font,
                ">",
                Point::new(LEFT, baseline),
                HorizontalAlignment::Left,
                YELLOW,
            );
        }
        let name = match item {
            Item::Brightness => "BRIGHTNESS",
            Item::Rotation => "ROTATION",
            Item::EnergyMemory => "ENERGY MEMORY",
            Item::TimerMode => "TIMER",
            Item::Calibration => "CALIBRATION",
            Item::ChargingLogs => "CHARGING LOGS",
            Item::TextSize => "TEXT SIZE",
        };
        text(
            target,
            row_font,
            name,
            Point::new(LEFT + 14, baseline),
            HorizontalAlignment::Left,
            if selected { WHITE } else { MUTED },
        );
        match item {
            Item::Brightness => brightness_bars(
                target,
                baseline,
                settings.brightness,
                focus == SettingsFocus::Brightness,
            ),
            Item::Rotation => {
                let editing = focus == SettingsFocus::Rotation;
                if editing {
                    value_frame(target, 154, baseline);
                }
                let value = match settings.rotation {
                    Rotation::Auto => "AUTO",
                    Rotation::Normal => "NORMAL",
                    Rotation::Flipped => "FLIPPED",
                };
                text(
                    target,
                    row_font,
                    value,
                    Point::new(193, baseline),
                    HorizontalAlignment::Center,
                    if selected { YELLOW } else { MUTED },
                );
            }
            Item::EnergyMemory => {
                if focus == SettingsFocus::EnergyMemory {
                    value_frame(target, 154, baseline);
                }
                text(
                    target,
                    row_font,
                    settings.energy_memory.label(),
                    Point::new(193, baseline),
                    HorizontalAlignment::Center,
                    if selected { YELLOW } else { MUTED },
                );
            }
            Item::TimerMode => {
                if focus == SettingsFocus::TimerMode {
                    value_frame(target, 154, baseline);
                }
                text(
                    target,
                    row_font,
                    settings.timer_mode.label(),
                    Point::new(193, baseline),
                    HorizontalAlignment::Center,
                    if selected { YELLOW } else { MUTED },
                );
            }
            Item::Calibration => {
                text(
                    target,
                    row_font,
                    if settings.calibration == Calibration::default() {
                        "FACTORY"
                    } else {
                        "CUSTOM"
                    },
                    Point::new(193, baseline),
                    HorizontalAlignment::Center,
                    if selected { YELLOW } else { MUTED },
                );
            }
            Item::ChargingLogs => {}
            Item::TextSize => {
                text(
                    target,
                    row_font,
                    if large { "LARGE" } else { "NORMAL" },
                    Point::new(193, baseline),
                    HorizontalAlignment::Center,
                    if selected { YELLOW } else { MUTED },
                );
            }
        }
    }
    // A failed save stays visible instead of silently promising persistence:
    // in place of the hint, as the seventh row takes the line above it.
    let warning = match save_status {
        firmware_core::settings::SaveStatus::Saved => None,
        firmware_core::settings::SaveStatus::NoSpace => Some("SETTINGS AREA FULL"),
        firmware_core::settings::SaveStatus::WriteFailed => Some("SETTINGS WRITE FAILED"),
    };
    if let Some(warning) = warning {
        text(
            target,
            fit_text(large, warning.len(), (RIGHT - LEFT) as usize),
            warning,
            Point::new(LEFT, HINT_BASELINE),
            HorizontalAlignment::Left,
            ORANGE,
        );
        return;
    }
    hint(
        target,
        header,
        match focus {
            // What OK switches to.
            SettingsFocus::Row(Item::TextSize) => {
                if large {
                    "OK normal text"
                } else {
                    "OK large text"
                }
            }
            SettingsFocus::Brightness => "< > dimmer/brighter  OK done",
            SettingsFocus::Rotation => "< > rotation  OK done",
            SettingsFocus::EnergyMemory => "OK done  shorter = more wear",
            SettingsFocus::TimerMode => "< > elapsed/active  OK done",
            SettingsFocus::Row(Item::Calibration) => "OK calibrate  hold OK reset",
            SettingsFocus::Row(Item::ChargingLogs) => "OK open  BACK exit",
            _ => "< > row  OK edit  BACK exit",
        },
    );
}

/// Calibration page: the step's title and what to do, then the steps.
const CALIBRATION_TITLE: i32 = 40;
const CALIBRATION_DETAIL: i32 = 56;
/// The entry box, under the instruction, and the live reading under it.
const CALIBRATION_BOX: Rectangle =
    Rectangle::new(Point::new(4, 64), Size::new(150, OVERVIEW_HEIGHT));
const CALIBRATION_LIVE: i32 = 104;

/// The calibration steps: the zero step shows the live current; the
/// current and voltage steps an entry box starting at this meter's
/// average, with the live reading under it. A refusal shows in orange.
#[inline(never)]
pub fn draw_calibration<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    wizard: &Wizard,
    live: Option<Reading>,
) {
    if let Some(snapshot) = target.snapshot() {
        control_values::record_calibration(snapshot, wizard, live);
    }
    draw_header(target, header);
    let (title, detail, (unit, color), hint_text) = match wizard.step {
        Step::Zero => (
            "1/3  ZERO CURRENT",
            "Unplug the load, keep the power on",
            ("A", AMPS),
            "hold OK zero  OK skip",
        ),
        Step::Entry {
            quantity: Quantity::Current,
            ..
        } => (
            "2/3  CURRENT",
            "Steady load: enter your meter's amps",
            ("A", AMPS),
            "< > set  OK next  BACK exit",
        ),
        Step::Entry {
            quantity: Quantity::Voltage,
            ..
        } => (
            "3/3  VOLTAGE",
            "Enter your meter's volts",
            ("V", VOLTS),
            "< > set  OK save  BACK exit",
        ),
    };
    text(
        target,
        &BOLD,
        title,
        Point::new(LEFT, CALIBRATION_TITLE),
        HorizontalAlignment::Left,
        YELLOW,
    );
    text(
        target,
        &PLAIN,
        detail,
        Point::new(LEFT, CALIBRATION_DETAIL),
        HorizontalAlignment::Left,
        WHITE,
    );
    let live_value = |reading: Reading| match wizard.step {
        Step::Entry {
            quantity: Quantity::Voltage,
            ..
        } => reading.mv,
        _ => reading.ma.unsigned_abs(),
    };
    let entered = match wizard.step.entered() {
        Some(value) => Label::new().fixed(value, 3),
        None if wizard.step == Step::Zero => match live {
            Some(reading) => Label::new().fixed(live_value(reading), 3),
            None => Label::new().push(b"-.---"),
        },
        None => Label::new().push(b"-.---"),
    };
    let editing = wizard.step != Step::Zero;
    value_box(
        target,
        CALIBRATION_BOX,
        if editing { "YOUR METER" } else { "THIS METER" },
        entered,
        unit,
        color,
        editing,
    );
    if editing {
        let now = match live {
            Some(reading) => Label::new()
                .push(b"This meter now ")
                .fixed(live_value(reading), 3)
                .push(unit.as_bytes()),
            None => Label::new()
                .push(b"This meter now -.---")
                .push(unit.as_bytes()),
        };
        text(
            target,
            &PLAIN,
            now.as_str(),
            Point::new(LEFT, CALIBRATION_LIVE),
            HorizontalAlignment::Left,
            MUTED,
        );
    }
    if let Some(refusal) = wizard.refusal {
        text(
            target,
            &PLAIN,
            refusal.message(),
            Point::new(LEFT, STATUS_BASELINE),
            HorizontalAlignment::Left,
            ORANGE,
        );
    }
    hint(target, header, hint_text);
}

/// One bar per brightness level, rising left to right, lit up to `level`;
/// framed while being changed.
fn brightness_bars<D: Target>(target: &mut D, baseline: i32, level: u8, editing: bool) {
    let left = 160;
    if editing {
        value_frame(target, left - 6, baseline);
    }
    for index in 0..BRIGHTNESS_PERCENT.len() {
        let height = 2 + 3 * index as u32;
        let color = if index <= usize::from(level) {
            YELLOW
        } else {
            RULE
        };
        fill(
            target,
            Rectangle::new(
                Point::new(left + 13 * index as i32, baseline + 2 - height as i32),
                Size::new(9, height),
            ),
            color,
        );
    }
}
