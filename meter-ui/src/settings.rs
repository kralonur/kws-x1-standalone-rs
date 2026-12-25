use super::overview::OVERVIEW_HEIGHT;
use super::pd_triggers::value_box;
use super::*;
use firmware_core::buttons::{SettingsFocus, ShortcutPage};
use firmware_core::calibration::{Calibration, Quantity, Step, Wizard};
use firmware_core::settings::{BRIGHTNESS_PERCENT, Item, Rotation, Settings};

// Both six-row layouts end at y=115 and leave the footer clear.
const MENU_HEIGHT: u32 = 16;
const LAST_BASELINE: i32 = 115;
const _: () = assert!(LAST_BASELINE + 4 < HINT_BASELINE - 10);

/// The frame round a settings value while Left/Right change it.
fn value_frame<D: Target>(target: &mut D, left: i32, baseline: i32) {
    rounded_outline(
        target,
        Rectangle::new(Point::new(left, baseline - 13), Size::new(78, MENU_HEIGHT)),
        CORNER,
        YELLOW,
    );
}

/// Snapshots can only come from the full firmware.
pub fn draw_settings<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    settings: Settings,
    focus: SettingsFocus,
    save_status: firmware_core::settings::SaveStatus,
    reset_hold: u8,
) {
    draw_settings_for::<true>(target, header, settings, focus, save_status, reset_hold);
}

/// Draw the same rows the button task navigates in this build.
#[inline(never)]
pub fn draw_settings_for<const LOGS: bool>(
    target: &mut impl Target,
    header: &Header<'_>,
    settings: Settings,
    focus: SettingsFocus,
    save_status: firmware_core::settings::SaveStatus,
    // The reset hold's progress over the calibration row, out of
    // [`RESET_STEPS`].
    reset_hold: u8,
) {
    if !LOGS && let SettingsFocus::Shortcuts(page) = focus {
        shortcuts(target, page);
        return;
    }
    if let Some(snapshot) = target.snapshot() {
        values::record_settings(snapshot, settings, focus, save_status, reset_hold);
    }
    draw_header(target, header);
    // Rows, their cursor and their values share one face.
    let row_font = &BOLD;
    let rows = Item::rows(LOGS);
    let pitch = (LAST_BASELINE - SETTINGS_BASELINE) / (rows.len() as i32 - 1);
    for (index, &item) in rows.iter().enumerate() {
        let baseline = SETTINGS_BASELINE + index as i32 * pitch;
        let selected = item == focus.row();
        if selected && item == Item::Calibration {
            sweep(
                target,
                Rectangle::new(Point::new(4, baseline - 13), Size::new(232, MENU_HEIGHT)),
                reset_hold,
            );
        }
        if selected {
            // Dim while its value is being changed, which then takes the
            // highlight.
            rounded_outline(
                target,
                Rectangle::new(Point::new(4, baseline - 13), Size::new(232, MENU_HEIGHT)),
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
            Item::Shortcuts => "SHORTCUTS",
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
            Item::Shortcuts => {
                text(
                    target,
                    row_font,
                    ">",
                    Point::new(RIGHT - 7, baseline),
                    HorizontalAlignment::Right,
                    CYAN,
                );
            }
            Item::ChargingLogs => {}
        }
    }
    // A failed save takes priority over the button hint.
    let warning = match save_status {
        firmware_core::settings::SaveStatus::Saved => None,
        firmware_core::settings::SaveStatus::NoSpace => Some("SETTINGS AREA FULL"),
        firmware_core::settings::SaveStatus::WriteFailed => Some("SETTINGS WRITE FAILED"),
    };
    if let Some(warning) = warning {
        text(
            target,
            fit_text(warning.len(), (RIGHT - LEFT) as usize),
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
            SettingsFocus::Brightness => "< > dimmer/brighter  OK done",
            SettingsFocus::Rotation => "< > rotation  OK done",
            SettingsFocus::EnergyMemory => "OK done  shorter = more wear",
            SettingsFocus::TimerMode => "< > elapsed/active  OK done",
            SettingsFocus::Row(Item::Calibration) => "OK calibrate  hold OK reset",
            SettingsFocus::Row(Item::ChargingLogs | Item::Shortcuts) => "OK open  BACK exit",
            _ => "< > row  OK edit  BACK exit",
        },
    );
}

// All hints are ASCII, using the same arrows as the rest of the UI.
// Live and power-on chords are intentionally on separate pages.
fn shortcuts<D: Target>(target: &mut D, page: ShortcutPage) {
    use ShortcutPage::*;
    let (title, rows) = match page {
        Graph => (
            "GRAPH LIVE   HOLD 0.5s",
            [
                ("< + >", "Start / stop CSV"),
                ("OK + <", "Saved CSV"),
                ("OK + >", "History"),
                #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
                ("OK x2", "DETAIL 10/30/60"),
                #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
                ("Tap OK", "Trace / time"),
            ],
        ),
        Cursors => (
            "GRAPH   CURSORS",
            [
                ("Tap OK", "Open selector"),
                ("Hold OK", "Set cursor A"),
                ("< >", "Move cursor"),
                ("OK", "Set B / finish"),
            ],
        ),
        History => (
            "HIST   OK + > ON GRAPH",
            [
                ("< >", "Pan"),
                ("Hold arrow", "Pan faster"),
                ("OK", "Zoom"),
                ("Hold OK", "Cursors A/B"),
            ],
        ),
        Csv => (
            "CSV   OK + < ON GRAPH",
            [
                ("< >", "Power / V / A"),
                ("BACK", "Live graph"),
                ("REC", "Saves every 3s"),
                ("Power off", "Keeps CSV"),
            ],
        ),
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        Stats => (
            "STATS   OK FOR DIPS",
            [
                ("< >", "Cycle pages"),
                ("Hold OK", "Clear session"),
                ("Events OK", "Pick / jump"),
                ("Setup OK", "Edit options"),
            ],
        ),
        #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
        Stats => (
            "STATS   VOLTAGE DIPS",
            [
                ("OK", "Open DIPS"),
                ("Hold OK", "Reset in DIPS"),
                ("BACK", "Return to stats"),
                ("< >", "Change tab"),
            ],
        ),
        Resets => (
            "RESET   HOLD OK 1.2s",
            [
                ("Overview", "Clear peaks"),
                ("Energy", "Clear totals"),
                ("Live graph", "Clear history"),
                ("Calibration", "Factory values"),
            ],
        ),
        #[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
        Ripple => (
            "RIPPLE   OK TO STEP",
            [
                ("1 / 2 / 3", "Time / Y / run"),
                ("4 / 5", "Edge / mV"),
                ("6 SINGLE", "< run  > arm"),
                ("Hold OK", "Reset in menu"),
            ],
        ),
        #[cfg(not(all(feature = "instruments", not(feature = "charging-logs"))))]
        Ripple => (
            "RIPPLE   CONTROLS",
            [
                ("OK x1 / x2", "Time / scale"),
                ("3rd OK", "Run / hold"),
                ("< >", "Change value"),
                ("Hold OK", "Reset in menu"),
            ],
        ),
        Fft => (
            "FFT   WHILE RUNNING",
            [
                ("OK", "Average"),
                ("2nd OK", "Peak hold"),
                ("< >", "Change value"),
                ("Hold OK", "Clear AVG / PK"),
            ],
        ),
        Info if cfg!(feature = "pd-only") => (
            "HOLD 0.5s  SINK NO LOAD",
            [
                ("Charger OK", "Refresh PD"),
                ("OK + <", "5A test"),
                ("Cable OK", "Read e-marker"),
                ("PD page OK", "Port check"),
            ],
        ),
        Info => (
            "INFO   HOLD OK 0.5s",
            [
                ("ON / SINK", "No load"),
                ("Charger", "Scan voltages"),
                ("Cable", "Read e-marker"),
                ("PD session", "Port check"),
            ],
        ),
        Usb => (
            "AT USB PLUG-IN ONLY",
            [
                ("5V PC", "OFF / no load"),
                ("< + >", "Export CSV"),
                ("OK + >", "Erase prompt"),
                ("BACK + OK", "Bootloader"),
            ],
        ),
    };
    let counter = Label::number(page as u32 + 1, 0)
        .push(b"/")
        .fixed(ShortcutPage::ALL.len() as u32, 0);
    text(
        target,
        &BOLD,
        "SHORTCUTS",
        Point::new(LEFT, TITLE_BASELINE),
        HorizontalAlignment::Left,
        YELLOW,
    );
    text(
        target,
        &BOLD,
        counter.as_str(),
        Point::new(RIGHT, TITLE_BASELINE),
        HorizontalAlignment::Right,
        CYAN,
    );
    rule(target, HEADER_RULE_Y);
    let accent = if matches!(page, Resets | Usb | Info) {
        ORANGE
    } else {
        GREEN
    };
    text(
        target,
        &BOLD,
        title,
        Point::new(LEFT, 38),
        HorizontalAlignment::Left,
        accent,
    );
    for (i, (key, action)) in rows.into_iter().enumerate() {
        let y = 57 + i as i32 * 18;
        text(
            target,
            &BOLD,
            key,
            Point::new(LEFT, y),
            HorizontalAlignment::Left,
            CYAN,
        );
        text(
            target,
            &BOLD,
            action,
            Point::new(RIGHT, y),
            HorizontalAlignment::Right,
            WHITE,
        );
    }
    hint(target, &Header::Settings, "<> page  OK next  BACK exit");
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
        Some(value) => Label::number(value, 3),
        None if wizard.step == Step::Zero => match live {
            Some(reading) => Label::number(live_value(reading), 3),
            None => Label::starting(b"-.---"),
        },
        None => Label::starting(b"-.---"),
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
            Some(reading) => Label::starting(b"This meter now ")
                .fixed(live_value(reading), 3)
                .push(unit.as_bytes()),
            None => Label::starting(b"This meter now -.---").push(unit.as_bytes()),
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
