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

/// Overview cards: voltage and current on top, power and peaks below, the
/// protocol strip at the bottom. A value starts 2 px under the label's
/// lower half and pads 3 px above the bottom edge.
/// A value's baseline under its card's top edge, for an `ink` row font.
const fn overview_value(ink: i32) -> i32 {
    LABEL_BELOW_EDGE + 2 + ink
}
const fn overview_height(ink: i32) -> u32 {
    (overview_value(ink) + OVERVIEW_PAD + 1) as u32
}
const OVERVIEW_VALUE: i32 = overview_value(READING_INK);
pub(super) const OVERVIEW_HEIGHT: u32 = overview_height(READING_INK);
const VOLTS_CARD: Rectangle =
    Rectangle::new(Point::new(4, OUTLINED_TOP), Size::new(114, OVERVIEW_HEIGHT));
const AMPS_CARD: Rectangle = Rectangle::new(
    Point::new(122, OUTLINED_TOP),
    Size::new(114, OVERVIEW_HEIGHT),
);
const POWER_TOP: i32 = outlined_top(1, OVERVIEW_HEIGHT);
const POWER_VALUE: i32 = overview_value(POWER_INK);
const POWER_HEIGHT: u32 = overview_height(POWER_INK);
/// The peaks card's width: its longest row, six `PLAIN` characters 6 px
/// wide ("20.00V", "100.0W"), its padding and a little room; the power
/// card takes the rest of the row.
const PEAKS_WIDTH: u32 = 52;
const PEAKS_CARD: Rectangle = Rectangle::new(
    Point::new(236 - PEAKS_WIDTH as i32, POWER_TOP),
    Size::new(PEAKS_WIDTH, POWER_HEIGHT),
);
const POWER_CARD: Rectangle = Rectangle::new(
    Point::new(4, POWER_TOP),
    Size::new(PEAKS_CARD.top_left.x as u32 - 8, POWER_HEIGHT),
);
/// The peaks' pitch, and their first baseline with the three rows centred
/// in the card (they sit right, clear of the label).
const PEAKS_PITCH: i32 = 9;
const PEAKS_FIRST: i32 = (POWER_HEIGHT as i32 - PLAIN_INK - 2 * PEAKS_PITCH) / 2 + PLAIN_INK;
/// The protocol strip, an outlined card along the bottom in the protocol's
/// colour: its `PLAIN` line, the protocol then its status, sits like a
/// value, padding 3 px above the bottom edge.
const PROTOCOL_STRIP: Rectangle = Rectangle::new(
    Point::new(4, CONTENT_BOTTOM + 1 - STRIP_HEIGHT as i32),
    Size::new(232, STRIP_HEIGHT),
);
const _: () =
    assert!(POWER_TOP + POWER_HEIGHT as i32 + OUTLINED_SPACING <= PROTOCOL_STRIP.top_left.y);
/// Below this current magnitude no flow arrow is drawn, in mA: a chosen
/// margin over the shunt's zero offset (40 INA226 counts), not a measured one.
const FLOW_MIN_MA: u32 = 20;
/// The strip's status baseline, and its chevrons' (`BOLD`, 10 rows of
/// ink) one row lower, centred on it.
const STRIP_BASELINE: i32 = PROTOCOL_STRIP.top_left.y + STRIP_VALUE;
const STRIP_CHEVRON_BASELINE: i32 = STRIP_BASELINE + 1;
/// Heartbeat dot diameter, and its centre at the strip's right padding.
const DOT: u32 = 6;
const STRIP_DOT: Point = Point::new(
    PROTOCOL_STRIP.top_left.x + PROTOCOL_STRIP.size.width as i32 - PAD - DOT as i32 / 2,
    STRIP_BASELINE - PLAIN_INK / 2,
);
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
        Some(reading) => (
            Label::new().hundredths(reading.mv),
            Label::new().hundredths(reading.ma.unsigned_abs()),
            Label::new().watts(reading.mw()),
        ),
        None => (
            Label::new().push(b"--.--"),
            Label::new().push(b"-.--"),
            Label::new().push(b"--.--"),
        ),
    };
    let cards = [
        (VOLTS_CARD, VOLTS, "VOLTAGE", volts, "V"),
        (AMPS_CARD, AMPS, "CURRENT", amps, "A"),
    ];
    for (area, color, label, value, unit) in &cards {
        outlined_card(target, *area, label, *color, 0);
        value_with_unit(
            target,
            &READING,
            value,
            unit,
            area.top_left + Point::new(PAD, OVERVIEW_VALUE),
            *color,
        );
    }
    outlined_card(target, POWER_CARD, "POWER", WATTS, 0);
    value_with_unit(
        target,
        &POWER,
        &power,
        "W",
        POWER_CARD.top_left + Point::new(PAD, POWER_VALUE),
        WATTS,
    );

    outlined_card(target, PEAKS_CARD, "MAX", MAGENTA, meter.reset_hold);
    let large = firmware_core::buttons::large_text();
    let peaks = [
        (Label::new().hundredths(meter.peaks.mv).push(b"V"), VOLTS),
        (Label::new().hundredths(meter.peaks.ma).push(b"A"), AMPS),
        (Label::new().watts(meter.peaks.mw).push(b"W"), WATTS),
    ];
    for (index, (peak, color)) in peaks.iter().enumerate() {
        text(
            target,
            if large && peak.len <= 6 { &ROW } else { &PLAIN },
            peak.as_str(),
            Point::new(
                PEAKS_CARD.top_left.x + PEAKS_CARD.size.width as i32 - PAD,
                PEAKS_CARD.top_left.y + if large {
                    14 + 10 * index as i32
                } else {
                    PEAKS_FIRST + PEAKS_PITCH * index as i32
                },
            ),
            HorizontalAlignment::Right,
            *color,
        );
    }

    let (badge, color) = protocol_badge(meter.protocol);
    outlined_card(target, PROTOCOL_STRIP, "PROTOCOL", color, 0);
    let status = status(meter.protocol, meter.cc);
    let font = fit_text(large, badge.len() + status.len, 164);
    let y = STRIP_BASELINE + i32::from(large);
    let badge_end = text(
        target,
        font,
        badge,
        Point::new(PROTOCOL_STRIP.top_left.x + PAD, y),
        HorizontalAlignment::Left,
        color,
    );
    text(
        target,
        font,
        status.as_str(),
        Point::new(badge_end + PAD, y),
        HorizontalAlignment::Left,
        WHITE,
    );
    if let Some(reading) = meter.reading {
        flow(target, reading.ma, meter.flipped, meter.pulses);
    }
    fill_circle(target, STRIP_DOT, DOT, meter.alive);
    hint(target, header, "< > tabs  hold OK reset");
}

/// Energy cards: charge, energy and time, three rows filling the page.
const ENERGY_CARD_HEIGHT: u32 = outlined_height(3);
const ENERGY_VALUE: i32 = outlined_value(ENERGY_CARD_HEIGHT, READING_INK);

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
    let cards = [
        (
            "CHARGE",
            Label::new().fixed_u64(totals.milliamp_hours(), 3),
            "Ah",
            AMPS,
        ),
        (
            "ENERGY",
            Label::new().fixed_u64(totals.milliwatt_hours(), 3),
            "Wh",
            WATTS,
        ),
        ("TIME", Label::new().duration(totals.elapsed_ms), "", WHITE),
    ];
    for (index, (label, value, unit, color)) in cards.iter().enumerate() {
        let top = outlined_top(index as i32, ENERGY_CARD_HEIGHT);
        let area = Rectangle::new(Point::new(4, top), Size::new(232, ENERGY_CARD_HEIGHT));
        outlined_card(target, area, label, *color, reset_hold);
        value_with_unit(
            target,
            &READING,
            value,
            unit,
            Point::new(area.top_left.x + PAD, top + ENERGY_VALUE),
            *color,
        );
    }
    // How the totals are kept, as the hint's note: the cards fill the page.
    let note: &[u8] = match (memory, save_status) {
        (EnergyMemory::Off, _) => b"RAM only",
        (_, firmware_core::energy_store::Status::Occupied) => b"flash taken",
        (_, firmware_core::energy_store::Status::SaveFailed) => b"save failed",
        (_, firmware_core::energy_store::Status::Ready) => b"save ",
    };
    let mut hint_text = Label::new().push(b"< > tabs  hold OK reset  ").push(note);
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
