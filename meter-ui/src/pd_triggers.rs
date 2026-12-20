use super::detail::scrollbar;
use super::*;
use firmware_core::buttons::PpsFocus;

/// Fixed profile rows: top, pitch and the most shown at once.
const PROFILE_TOP: i32 = 25;
const PROFILE_PITCH: i32 = 19;
const PROFILE_ROWS: usize = 5;

/// Detail columns of a selector row, from the left edge.
const ROW_DETAILS_X: [i32; 2] = [78, 130];
/// A selector row's status pill.
const ROW_PILL_X: i32 = 178;
const ROW_PILL: Size = Size::new(52, 12);

/// Selector row `row`: `title` in `color`, two details, framed while
/// `selected`, and a status pill on the right.
pub(super) fn selector_row<D: Target>(
    target: &mut D,
    row: usize,
    title: &str,
    color: Rgb565,
    details: [&str; 2],
    selected: bool,
    pill: Option<(&str, Rgb565)>,
) {
    let top = PROFILE_TOP + row as i32 * PROFILE_PITCH;
    if selected {
        let area = Rectangle::new(Point::new(4, top), Size::new(232, PROFILE_PITCH as u32 - 2));
        rounded_outline(target, area, CORNER, color);
    }
    let baseline = top + 13;
    text(
        target,
        &BOLD,
        title,
        Point::new(LEFT + 4, baseline),
        HorizontalAlignment::Left,
        color,
    );
    for (detail, x) in details.into_iter().zip(ROW_DETAILS_X) {
        text(
            target,
            if firmware_core::buttons::large_text() && detail.len() <= 5 {
                &BOLD
            } else {
                &PLAIN
            },
            detail,
            Point::new(x, baseline),
            HorizontalAlignment::Left,
            if selected { WHITE } else { MUTED },
        );
    }
    if let Some((label, color)) = pill {
        let pill = Rectangle::new(Point::new(ROW_PILL_X, top + 3), ROW_PILL);
        rounded_outline(target, pill, Size::new(6, 6), color);
        text(
            target,
            &PLAIN,
            label,
            Point::new(pill.center().x, baseline),
            HorizontalAlignment::Center,
            color,
        );
    }
}

/// The fixed PD profile selector. While `editing`, the previewed profile is
/// framed; the contract in force is marked ACTIVE. Before the sink session
/// has the charger's offer, the page only shows what is known.
pub fn draw_fixed<D: Target>(target: &mut D, header: &Header<'_>, offer: &Offer, editing: bool) {
    if let Some(snapshot) = target.snapshot() {
        values::record_offer(snapshot, values::FIXED, offer, &[editing as u8]);
    }
    draw_header(target, header);
    if offer.quick_charge {
        qc_mode(target, header, offer.pd_notice);
        return;
    }
    let profiles = offer.fixed();
    if profiles.is_empty() {
        notice(target, "NO PD CHARGER", "plug in a PD source", PD_ACCENT);
        return;
    }
    let preview = offer
        .preview
        .filter(|preview| editing && preview.kind == Kind::Fixed)
        .and_then(|preview| profiles.iter().position(|p| p.mv == preview.mv));
    // Keep the previewed row in view when there are more rows than fit.
    let first = preview.map_or(0, |index| {
        index
            .saturating_sub(PROFILE_ROWS - 1)
            .min(profiles.len().saturating_sub(PROFILE_ROWS))
    });
    for (row, (index, profile)) in profiles
        .iter()
        .enumerate()
        .skip(first)
        .take(PROFILE_ROWS)
        .enumerate()
    {
        let amps = Label::new().hundredths(u32::from(profile.ma)).push(b"A");
        let watts = u32::from(profile.mv) * u32::from(profile.ma) / 1_000_000;
        let watts = Label::new().fixed(watts, 0).push(b"W");
        let active = offer
            .contract
            .is_some_and(|contract| contract.kind == Kind::Fixed && contract.mv == profile.mv);
        selector_row(
            target,
            row,
            Label::new().volts(profile.mv).as_str(),
            level_color(profile.mv),
            [amps.as_str(), watts.as_str()],
            preview == Some(index),
            active.then_some(("ACTIVE", GREEN)),
        );
    }
    scrollbar(
        target,
        profiles.len() as u32,
        PROFILE_ROWS as u32,
        first as u32,
        if editing { GREEN } else { MUTED },
    );
    hint(
        target,
        header,
        offer.pd_notice.unwrap_or(if !offer.session {
            VIEW_ONLY
        } else if editing {
            "OK request  BACK cancel"
        } else if profiles.len() > PROFILE_ROWS {
            "< > tabs  OK select/scroll"
        } else {
            "< > tabs  OK pick a profile"
        }),
    );
}

/// Hint on the selector pages before the sink session has an offer.
const VIEW_ONLY: &str = "< > tabs  waiting for offer";

/// PPS, AVS and QC 3.0 pages: the ranges card on top, as tall as its one
/// or two `PLAIN` lines (sitting like values, 2 px apart), the value boxes
/// filling the rest, and the output card along the bottom, shaped like the
/// overview's protocol strip.
const RANGE_LINES: usize = 2;
const RANGE_PITCH: i32 = PLAIN_INK + 2;
const RANGE_BASELINE: i32 = OUTLINED_TOP + STRIP_VALUE;
const OUTPUT_CARD: Rectangle = Rectangle::new(
    Point::new(4, CONTENT_BOTTOM + 1 - STRIP_HEIGHT as i32),
    Size::new(232, STRIP_HEIGHT),
);
const OUTPUT_BASELINE: i32 = OUTPUT_CARD.top_left.y + STRIP_VALUE;
/// Text inside those cards starts at their padding.
const CARD_TEXT_LEFT: i32 = 4 + PAD;
const CARD_TEXT_RIGHT: i32 = 4 + 232 - PAD;

/// The ranges card, outlined in the page's `color`, around up to two lines;
/// returns the voltage and current boxes' areas, filling the space down to
/// the output card.
#[inline(never)]
fn draw_range_card<D: Target>(
    target: &mut D,
    label: &str,
    color: Rgb565,
    shown: &[Option<Label>; RANGE_LINES],
) -> (Rectangle, Rectangle) {
    let count = shown.iter().flatten().count().max(1) as i32;
    let large = firmware_core::buttons::large_text();
    let extra = if large { 2 } else { 0 };
    let pitch = if large { 13 } else { RANGE_PITCH };
    let height = STRIP_VALUE + extra + (count - 1) * pitch + OVERVIEW_PAD + 1;
    let card = Rectangle::new(Point::new(4, OUTLINED_TOP), Size::new(232, height as u32));
    outlined_card(target, card, label, color, 0);
    for (index, line) in shown.iter().flatten().enumerate() {
        text(
            target,
            fit_text(large, line.len, 222),
            line.as_str(),
            Point::new(
                CARD_TEXT_LEFT,
                RANGE_BASELINE + extra + pitch * index as i32,
            ),
            HorizontalAlignment::Left,
            color,
        );
    }
    let top = OUTLINED_TOP + height + OUTLINED_SPACING;
    let size = Size::new(
        114,
        (OUTPUT_CARD.top_left.y - OUTLINED_SPACING - top) as u32,
    );
    (
        Rectangle::new(Point::new(4, top), size),
        Rectangle::new(Point::new(122, top), size),
    )
}

pub(super) fn range_card<D: Target>(
    target: &mut D,
    label: &str,
    color: Rgb565,
    lines: impl IntoIterator<Item = Label>,
) -> (Rectangle, Rectangle) {
    let mut shown: [Option<Label>; RANGE_LINES] = [None, None];
    for (slot, line) in shown.iter_mut().zip(lines) {
        *slot = Some(line);
    }
    draw_range_card(target, label, color, &shown)
}

/// The output card: `line` on the left, `state` on the right, the card
/// outlined in the state's colour.
pub(super) fn output_card<D: Target>(
    target: &mut D,
    label: &str,
    line: &str,
    (state, color): (&str, Rgb565),
) {
    outlined_card(target, OUTPUT_CARD, label, color, 0);
    let large = firmware_core::buttons::large_text();
    let font = fit_text(large, line.len() + state.len(), 216);
    let y = OUTPUT_BASELINE + i32::from(large);
    text(
        target,
        font,
        line,
        Point::new(CARD_TEXT_LEFT, y),
        HorizontalAlignment::Left,
        WHITE,
    );
    text(
        target,
        font,
        state,
        Point::new(CARD_TEXT_RIGHT, y),
        HorizontalAlignment::Right,
        color,
    );
}

/// The PPS selector: the advertised ranges, the voltage and current boxes
/// (the one Left/Right change is framed), and the live reading.
pub fn draw_pps<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    offer: &Offer,
    focus: Option<PpsFocus>,
    live: Option<Reading>,
) {
    if let Some(snapshot) = target.snapshot() {
        values::record_selector(
            snapshot,
            values::PPS,
            offer,
            focus.map_or(0, |f| f as u8 + 1),
            live,
        );
    }
    draw_header(target, header);
    if offer.quick_charge {
        qc_mode(target, header, offer.pd_notice);
        return;
    }
    let ranges = offer.pps();
    if ranges.is_empty() {
        notice(
            target,
            "NO PPS",
            "this charger offers no PPS range",
            PPS_ACCENT,
        );
        return;
    }
    let (volts_box, amps_box) = range_card(
        target,
        "PPS RANGE",
        PPS_ACCENT,
        ranges.iter().map(|range| {
            Label::new()
                .hundredths(u32::from(range.min_mv))
                .push(b"-")
                .hundredths(u32::from(range.max_mv))
                .push(b"V  ")
                .hundredths(u32::from(range.max_ma))
                .push(b"A")
        }),
    );

    let set = offer.preview.filter(|preview| preview.kind == Kind::Pps);
    let (volts, amps) = set_values(set);
    value_box(
        target,
        volts_box,
        "SET VOLTAGE",
        volts,
        "V",
        VOLTS,
        focus == Some(PpsFocus::Voltage),
    );
    value_box(
        target,
        amps_box,
        "CURRENT LIMIT",
        amps,
        "A",
        AMPS,
        focus == Some(PpsFocus::Current),
    );
    supply_status(target, offer, set, live);
    hint(
        target,
        header,
        offer.pd_notice.unwrap_or(match focus {
            _ if !offer.session => VIEW_ONLY,
            Some(PpsFocus::Voltage) => "< > volts  OK next: current",
            Some(PpsFocus::Current) => "< > amps  OK request",
            None => "< > tabs  OK adjust PPS",
        }),
    );
}

/// The SPR/EPR AVS selector: the advertised ranges, the voltage box (framed while
/// Left/Right change it), the current that voltage asks for, and the live
/// reading. The meter asks for the most the range allows at the set voltage.
pub fn draw_avs<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    offer: &Offer,
    adjusting: bool,
    live: Option<Reading>,
) {
    if let Some(snapshot) = target.snapshot() {
        values::record_selector(snapshot, values::AVS, offer, adjusting as u8, live);
    }
    draw_header(target, header);
    if offer.quick_charge {
        qc_mode(target, header, offer.pd_notice);
        return;
    }
    let ranges = offer.avs();
    if ranges.is_empty() {
        notice(
            target,
            "NO AVS",
            "this charger offers no AVS range",
            AVS_ACCENT,
        );
        return;
    }
    let line = |range: &AvsRange| {
        let line = Label::new()
            .hundredths(u32::from(range.min_mv))
            .push(b"-")
            .hundredths(u32::from(range.max_mv))
            .push(b"V  ")
            .hundredths(u32::from(range.ma_15v))
            .push(b"A");
        // EPR AVS states its power instead of a current.
        if let Some(pdp) = range.pdp_w {
            Label::new()
                .hundredths(u32::from(range.min_mv))
                .push(b"-")
                .hundredths(u32::from(range.max_mv))
                .push(b"V  ")
                .fixed(u32::from(pdp), 0)
                .push(b"W  EPR")
        } else if range.ma_20v == 0 {
            line
        } else {
            line.push(b" / ")
                .hundredths(u32::from(range.ma_20v))
                .push(b"A")
        }
    };
    let (volts_box, amps_box) =
        range_card(target, "AVS RANGE", AVS_ACCENT, ranges.iter().map(line));
    let set = offer.preview.filter(|preview| preview.kind == Kind::Avs);
    let (volts, amps) = set_values(set);
    value_box(
        target,
        volts_box,
        "SET VOLTAGE",
        volts,
        "V",
        VOLTS,
        adjusting,
    );
    value_box(target, amps_box, "CURRENT", amps, "A", AMPS, false);
    supply_status(target, offer, set, live);
    hint(
        target,
        header,
        offer.pd_notice.unwrap_or(if !offer.session {
            VIEW_ONLY
        } else if adjusting {
            "< > volts  OK request"
        } else {
            "< > tabs  OK adjust AVS"
        }),
    );
}

/// The set voltage and current, or placeholders before a preview.
fn set_values(set: Option<Supply>) -> (Label, Label) {
    match set {
        Some(set) => (
            Label::new().hundredths(u32::from(set.mv)),
            Label::new().hundredths(u32::from(set.ma)),
        ),
        None => (Label::new().push(b"--.--"), Label::new().push(b"-.--")),
    }
}

/// One PPS/AVS/QC 3.0 value box: an outlined card, dim until Left/Right
/// change it, then outlined in its colour with arrows.
pub(super) fn value_box<D: Target>(
    target: &mut D,
    area: Rectangle,
    label: &str,
    value: Label,
    unit: &str,
    color: Rgb565,
    focused: bool,
) {
    labelled_outline(
        target,
        area,
        label,
        color,
        if focused { color } else { RULE },
    );
    value_with_unit(
        target,
        &READING,
        &value,
        unit,
        area.top_left + Point::new(PAD, outlined_value(area.size.height, READING_INK)),
        if focused { WHITE } else { color },
    );
    if focused {
        arrows(target, area, color);
    }
}

/// The output card under the PPS/AVS boxes: the live output and whether
/// the set level is the contract in force.
fn supply_status<D: Target>(
    target: &mut D,
    offer: &Offer,
    set: Option<Supply>,
    live: Option<Reading>,
) {
    let applied = set.is_some() && offer.contract == set;
    let state = match (set, applied) {
        (_, true) => ("ACTIVE", GREEN),
        (Some(_), false) => ("NOT APPLIED", ORANGE),
        (None, false) => ("", MUTED),
    };
    let line = match live {
        Some(live) => Label::new()
            .hundredths(live.mv)
            .push(b"V  ")
            .hundredths(live.ma.unsigned_abs())
            .push(b"A"),
        None => Label::new().push(b"--.--V  -.--A"),
    };
    output_card(target, "OUTPUT", line.as_str(), state);
}

/// Up and down arrows at a box's right edge: Right raises it, Left lowers it.
pub(super) fn arrows<D: Target>(target: &mut D, area: Rectangle, color: Rgb565) {
    let x = area.top_left.x + area.size.width as i32 - 10;
    let y = area.top_left.y + area.size.height as i32 / 2 + 6;
    for row in 0..=5 {
        let width = (2 * row + 1) as u32;
        fill(
            target,
            Rectangle::new(Point::new(x - row, y - 15 + row), Size::new(width, 1)),
            color,
        );
        fill(
            target,
            Rectangle::new(Point::new(x - row, y + 4 - row), Size::new(width, 1)),
            color,
        );
    }
}
