use super::*;
use firmware_core::energy::Totals;
use firmware_core::lines::LineVoltages;
use firmware_core::settings::EnergyMemory;

/// Everything the overview page shows. `reading` is `None` before the first
/// sample and while the bus is latched.
pub struct Meter {
    pub reading: Option<Reading>,
    pub peaks: Peaks,
    pub protocol: Protocol,
    /// Attached CC pin (1 or 2), when known.
    pub cc: Option<u8>,
    /// The frame is shown turned 180 degrees, so the plug is on the right.
    pub flipped: bool,
    /// Heartbeat dot colour (alternates every pulse, red on a bus fault).
    pub alive: Rgb565,
    /// Heartbeat pulses since boot, which step the flow chevrons' shimmer.
    pub pulses: u32,
    /// The reset hold's progress over the peaks, out of [`RESET_STEPS`].
    pub reset_hold: u8,
}

/// Height of a card holding one `READING` value under its label, as the
/// settings page's calibration card uses.
pub(super) const OVERVIEW_HEIGHT: u32 =
    (LABEL_BELOW_EDGE + 2 + READING_INK + OVERVIEW_PAD + 1) as u32;

/// Overview: voltage, current and power, one per line in the `POWER` face
/// and without cards, then the protocol on the bottom line, where other
/// pages have their hint. The lines' ink runs from under the header rule to
/// 4 rows above the protocol line, with equal gaps between them.
const LINE_TOP: i32 = HEADER_RULE_Y + 3;
const LINE_BOTTOM: i32 = CONTENT_BOTTOM - 4;
const LINE_PITCH: i32 = (LINE_BOTTOM + 1 - LINE_TOP - POWER_INK) / 2;
const LINE_FIRST: i32 = LINE_TOP + POWER_INK;
const _: () = assert!(LINE_PITCH > POWER_INK && LINE_FIRST + 2 * LINE_PITCH <= LINE_BOTTOM + 1);
/// Values end here, so their decimal points line up, with units after.
/// Five-character values ("5.130") and six-character ones ("20.000") with
/// their unit sit either side of the centre; six fit inside the margin.
const LINE_VALUE_RIGHT: i32 = 172;
/// The protocol line: protocol, status, flow chevrons and heartbeat dot.
const PROTOCOL_BASELINE: i32 = HINT_BASELINE;
/// Below this current magnitude no flow arrow is drawn, in mA: a chosen
/// margin over the shunt's zero offset (40 INA226 counts), not a measured one.
const FLOW_MIN_MA: u32 = 20;
/// The chevrons (`BOLD`, 10 rows of ink) sit one row lower than the status,
/// centred on it.
const STRIP_CHEVRON_BASELINE: i32 = PROTOCOL_BASELINE + 1;
/// Heartbeat dot diameter, and its centre at the line's right end.
const DOT: u32 = 6;
const STRIP_DOT: Point = Point::new(RIGHT - DOT as i32 / 2, PROTOCOL_BASELINE - PLAIN_INK / 2);
/// Right edge of the flow chevrons, clear of the heartbeat dot, and how
/// many there are.
const FLOW_RIGHT: i32 = STRIP_DOT.x - DOT as i32;
const FLOW_CHEVRONS: u32 = 3;

/// The overview page.
#[inline(never)]
pub fn draw_meter<D: Target>(target: &mut D, header: &Header<'_>, meter: &Meter) {
    if let Some(snapshot) = target.snapshot() {
        values::record_meter(snapshot, meter);
    }
    draw_header(target, header);
    let (volts, amps, power) = match meter.reading {
        // The meter works in either direction (charger on the plug or on the
        // receptacle), so the current is shown as a magnitude.
        // Whole mV and mA, so the third decimal is a measured digit.
        Some(reading) => (
            Label::new().thousandths(reading.mv),
            Label::new().thousandths(reading.ma.unsigned_abs()),
            Label::new().thousandths(reading.mw()),
        ),
        None => (
            Label::new().push(b"--.---"),
            Label::new().push(b"-.---"),
            Label::new().push(b"--.---"),
        ),
    };
    big_lines(
        target,
        [(volts, "V", VOLTS), (amps, "A", AMPS), (power, "W", WATTS)],
    );

    // The peaks are still kept, and saved with snapshots, but not shown.
    let (badge, color) = protocol_badge(meter.protocol);
    let status = status(meter.protocol, meter.cc);
    let large = firmware_core::buttons::large_text();
    let font = fit_text(large, badge.len() + status.len, 164);
    let badge_end = text(
        target,
        font,
        badge,
        Point::new(LEFT, PROTOCOL_BASELINE),
        HorizontalAlignment::Left,
        color,
    );
    text(
        target,
        font,
        status.as_str(),
        Point::new(badge_end + PAD, PROTOCOL_BASELINE),
        HorizontalAlignment::Left,
        WHITE,
    );
    if let Some(reading) = meter.reading {
        flow(target, reading.ma, meter.flipped, meter.pulses);
    }
    fill_circle(target, STRIP_DOT, DOT, meter.alive);
}

/// The three big lines of Overview and Energy, each a value in the `POWER`
/// face ending at `LINE_VALUE_RIGHT`, so decimal points line up, then its
/// unit. A value too long for that moves right to stay inside the margin;
/// one too long even then drops to the `READING` face.
fn big_lines<D: Target>(target: &mut D, lines: [(Label, &str, Rgb565); 3]) {
    for (index, (value, unit, color)) in lines.iter().enumerate() {
        let baseline = LINE_FIRST + LINE_PITCH * index as i32;
        let unit_room = UNIT_GAP + width(&BOLD, unit);
        let wide = width(&POWER, value.as_str());
        let (font, right) = if LEFT + wide + unit_room <= RIGHT {
            (&POWER, LINE_VALUE_RIGHT.max(LEFT + wide))
        } else {
            (&READING, RIGHT - unit_room)
        };
        text(
            target,
            font,
            value.as_str(),
            Point::new(right, baseline),
            HorizontalAlignment::Right,
            *color,
        );
        text(
            target,
            &BOLD,
            unit,
            Point::new(right + UNIT_GAP, baseline),
            HorizontalAlignment::Left,
            *color,
        );
    }
}

/// Behind the big lines, where the reset hold sweeps on Energy.
const LINES_AREA: Rectangle = Rectangle::new(
    Point::new(4, HEADER_RULE_Y + 2),
    Size::new(232, (LINE_BOTTOM + 3 - HEADER_RULE_Y - 2) as u32),
);

/// Totals remain visible on their own monitor tab without displacing live
/// readings or peaks on the overview; `reset_hold` is the reset hold's
/// progress over them.
#[inline(never)]
pub fn draw_energy<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    totals: Totals,
    memory: EnergyMemory,
    save_status: firmware_core::energy_store::Status,
    reset_hold: u8,
) {
    if let Some(snapshot) = target.snapshot() {
        values::record_energy(snapshot, totals, memory, save_status, reset_hold);
    }
    draw_header(target, header);
    sweep(target, LINES_AREA, reset_hold);
    big_lines(
        target,
        [
            (
                Label::new().fixed_u64(totals.milliamp_hours(), 3),
                "Ah",
                AMPS,
            ),
            (
                Label::new().fixed_u64(totals.milliwatt_hours(), 3),
                "Wh",
                WATTS,
            ),
            (Label::new().duration(totals.elapsed_ms), "", WHITE),
        ],
    );
    // How the totals are kept, as the hint's note. Without "< > tabs" it
    // fits a 32-character label and the larger hint face.
    let note: &[u8] = match (memory, save_status) {
        (EnergyMemory::Off, _) => b"RAM only",
        (_, firmware_core::energy_store::Status::Occupied) => b"flash taken",
        (_, firmware_core::energy_store::Status::SaveFailed) => b"save failed",
        (_, firmware_core::energy_store::Status::Ready) => b"save ",
    };
    let mut hint_text = Label::new().push(b"hold OK reset  ").push(note);
    if memory != EnergyMemory::Off && save_status == firmware_core::energy_store::Status::Ready {
        hint_text = hint_text.push(memory.label().as_bytes());
    }
    hint(target, header, hint_text.as_str());
}

/// Which way the current flows, as chevrons in the protocol strip. Upright, the
/// plug is on the left and the receptacle on the right; `flipped` (the frame
/// turned 180 degrees) swaps them. Positive current runs from the receptacle
/// to the plug (charger on the receptacle), negative the other way.
fn flow<D: Target>(target: &mut D, ma: i32, flipped: bool, pulses: u32) {
    if ma.unsigned_abs() < FLOW_MIN_MA {
        return;
    }
    let toward_plug = ma > 0;
    let (chevron, leftward) = if toward_plug != flipped {
        ("<", true)
    } else {
        (">", false)
    };
    // One chevron lit at a time, stepping with each pulse in the direction
    // of the flow.
    let step = (pulses % FLOW_CHEVRONS) as i32;
    let lit = if leftward {
        FLOW_CHEVRONS as i32 - 1 - step
    } else {
        step
    };
    let pitch = width(&BOLD, "> ");
    let first = FLOW_RIGHT - (FLOW_CHEVRONS as i32 - 1) * pitch - width(&BOLD, chevron);
    for index in 0..FLOW_CHEVRONS as i32 {
        text(
            target,
            &BOLD,
            chevron,
            Point::new(first + index * pitch, STRIP_CHEVRON_BASELINE),
            HorizontalAlignment::Left,
            if index == lit { CYAN } else { MUTED },
        );
    }
}

/// "CC1  20V 3.00A": attached CC pin and contract.
fn status(protocol: Protocol, cc: Option<u8>) -> Label {
    let label = match cc {
        Some(cc) => Label::new().push(b"CC").push(&[b'0' + cc % 10, b' ', b' ']),
        None => Label::new(),
    };
    match protocol {
        Protocol::Unknown => label.push(b"no source"),
        Protocol::TypeC { ma: 0 } => label.push(b"5V default"),
        Protocol::TypeC { ma } => label.push(b"5V ").hundredths(u32::from(ma)).push(b"A"),
        Protocol::PdOffer => label.push(b"offer, 5V"),
        Protocol::Pd { mv, ma, .. }
        | Protocol::Pps { mv, ma }
        | Protocol::Avs { mv, ma }
        | Protocol::Scp { mv, ma } => label
            .volts(mv)
            .push(b" ")
            .hundredths(u32::from(ma))
            .push(b"A"),
        Protocol::Qc2 { mv }
        | Protocol::Qc3 { mv: Some(mv) }
        | Protocol::Fcp { mv: Some(mv) }
        | Protocol::DrivenScp { mv: Some(mv) }
        | Protocol::Afc { mv } => label.volts(mv),
        Protocol::Qc3 { mv: None } => label.push(b"continuous"),
        Protocol::ScpDetected => label.push(b"detected, 5V"),
        Protocol::SingleWire | Protocol::Fcp { mv: None } | Protocol::DrivenScp { mv: None } => {
            label.push(b"D- data")
        }
        Protocol::Dcp(dcp) => match dcp.milliamps() {
            Some(ma) => label.push(b"5V ").hundredths(ma).push(b"A"),
            None => label.push(b"5V"),
        },
        Protocol::Bc12 => label.push(b"5V shorted"),
    }
}

/// Line cards, two by two: the data pair on top, the CC pair below.
/// Two rows of them fill the page.
const LINE_CARD_HEIGHT: u32 = outlined_height(2);
const LINE_VALUE: i32 = outlined_value(LINE_CARD_HEIGHT, READING_INK);
const DP_CARD: Rectangle = Rectangle::new(
    Point::new(4, outlined_top(0, LINE_CARD_HEIGHT)),
    Size::new(114, LINE_CARD_HEIGHT),
);
const DM_CARD: Rectangle = Rectangle::new(
    Point::new(122, outlined_top(0, LINE_CARD_HEIGHT)),
    Size::new(114, LINE_CARD_HEIGHT),
);
const CC1_CARD: Rectangle = Rectangle::new(
    Point::new(4, outlined_top(1, LINE_CARD_HEIGHT)),
    Size::new(114, LINE_CARD_HEIGHT),
);
const CC2_CARD: Rectangle = Rectangle::new(
    Point::new(122, outlined_top(1, LINE_CARD_HEIGHT)),
    Size::new(114, LINE_CARD_HEIGHT),
);

/// A reading in volts from mV, or a blank one before the first.
pub(super) fn volts_or_blank(mv: Option<u32>) -> Label {
    match mv {
        Some(mv) => Label::new().hundredths(mv),
        None => Label::new().push(b"-.--"),
    }
}

/// One line's voltage from a scan, blank without one.
pub(super) fn line_volts(lines: Option<LineVoltages>, mv: fn(&LineVoltages) -> u16) -> Label {
    volts_or_blank(lines.map(|l| u32::from(mv(&l))))
}

/// Outlined cards each showing a reading in volts: area, accent, label and
/// value.
fn volt_cards<D: Target>(target: &mut D, cards: &[(Rectangle, Rgb565, &str, Label)]) {
    for (area, color, label, value) in cards {
        outlined_card(target, *area, label, *color, 0);
        value_with_unit(
            target,
            &READING,
            value,
            "V",
            area.top_left + Point::new(PAD, LINE_VALUE),
            *color,
        );
    }
}

/// The line voltage page. `lines` is `None` before the first scan and after
/// a failed one.
pub fn draw_lines<D: Target>(target: &mut D, header: &Header<'_>, lines: Option<LineVoltages>) {
    if let Some(snapshot) = target.snapshot() {
        values::record_lines(snapshot, lines);
    }
    draw_header(target, header);
    let value = |mv| line_volts(lines, mv);
    volt_cards(
        target,
        &[
            (DP_CARD, YELLOW, "D+", value(|l| l.dp_mv)),
            (DM_CARD, CYAN, "D-", value(|l| l.dm_mv)),
            (CC1_CARD, GREEN, "CC1", value(|l| l.cc1_mv)),
            (CC2_CARD, MAGENTA, "CC2", value(|l| l.cc2_mv)),
        ],
    );
    hint(target, header, "< > tabs  approximate");
}
