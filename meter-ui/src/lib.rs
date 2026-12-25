//! Graphical pages: overview, line voltages, PD profile, PPS and AVS selectors,
//! Quick Charge trigger, settings and the scrolling detail lists, drawn with
//! `embedded-graphics` primitives and `u8g2-fonts` text on any RGB565 target.
//! The renderer gathers the values; nothing here touches hardware.

#![no_std]

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{Line, Rectangle};
use firmware_core::buttons::{Detail, Level, RESET_STEPS, Tab};
use firmware_core::dcp::Dcp;
use u8g2_fonts::FontRenderer;
use u8g2_fonts::fonts;
use u8g2_fonts::types::{FontColor, HorizontalAlignment, VerticalPosition};

mod charger;
pub mod control_values;
mod detail;
mod graph;
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
pub mod lab;
pub mod logger;
mod overview;
mod pd_triggers;
mod ripple;
#[cfg(all(feature = "instruments", not(feature = "charging-logs")))]
pub use ripple::draw_configured;
mod settings;
pub mod values;
mod wire_triggers;

pub use charger::{
    afc_charger_lines, fcp_charger_lines, qc_charger_lines, qc_charger_sections, scp_charger_lines,
};
pub use detail::{
    LIST_PITCH, LIST_ROWS, LIST_TOP, Lines, ListView, SCROLLBAR_X, WIDE_COLUMNS, draw_detail,
    draw_detail_mode,
};
#[cfg(not(feature = "charging-logs"))]
pub use graph::draw_dips;
#[cfg(not(feature = "charging-logs"))]
pub use graph::{GraphTools, draw_csv_curve, draw_scope};
pub use graph::{GraphView, draw_graph, draw_stats, graph_pixel};
pub use overview::{Meter, draw_energy, draw_lines, draw_meter};
pub use pd_triggers::{draw_avs, draw_fixed, draw_pps};
#[cfg(not(feature = "charging-logs"))]
pub use ripple::Digits;
pub use ripple::{Ripple, draw_ripple};
pub use settings::{draw_calibration, draw_settings, draw_settings_for};
pub use wire_triggers::{
    AFC_LEVELS_MV, Afc, Fcp, Qc2, Qc3, Scp, draw_afc, draw_fcp, draw_probe, draw_qc2, draw_qc3,
    draw_scp,
};

/// Voltage and current: Inconsolata Bold 19 px, numerals only.
const READING: FontRenderer =
    FontRenderer::new::<fonts::u8g2_font_inb19_mn>().with_ignore_unknown_chars(true);
/// Power: Inconsolata Bold 27 px, numerals only.
const POWER: FontRenderer =
    FontRenderer::new::<fonts::u8g2_font_inb27_mn>().with_ignore_unknown_chars(true);
/// Titles, units and profile voltages: t0 16 px bold.
const BOLD: FontRenderer =
    FontRenderer::new::<fonts::u8g2_font_t0_16b_mr>().with_ignore_unknown_chars(true);
/// Settings rows: t0 14 px bold.
const ROW: FontRenderer =
    FontRenderer::new::<fonts::u8g2_font_t0_14b_mr>().with_ignore_unknown_chars(true);
/// Labels, hints and long rows: t0 12 px bold, the family of `BOLD` and
/// `ROW` with its two-storey "a". It keeps ProFont 12's 6 px advance and
/// 8-row capitals, so the same text fits where ProFont's did.
const PLAIN: FontRenderer =
    FontRenderer::new::<fonts::u8g2_font_t0_12b_mr>().with_ignore_unknown_chars(true);

const BLACK: Rgb565 = Rgb565::BLACK;
const WHITE: Rgb565 = Rgb565::new(30, 61, 30);
const YELLOW: Rgb565 = Rgb565::new(31, 58, 4);
const CYAN: Rgb565 = Rgb565::new(6, 54, 31);
const GREEN: Rgb565 = Rgb565::new(10, 62, 10);
const MAGENTA: Rgb565 = Rgb565::new(31, 24, 30);
const ORANGE: Rgb565 = Rgb565::new(31, 40, 4);
const MUTED: Rgb565 = Rgb565::new(21, 43, 22);
const RULE: Rgb565 = Rgb565::new(5, 14, 7);
/// Voltage, current and power in the same colour on every page; charge
/// takes current's and energy power's.
const VOLTS: Rgb565 = YELLOW;
const AMPS: Rgb565 = CYAN;
const WATTS: Rgb565 = GREEN;
/// Dark fills under the graph's trace, matching the colours above.
const VOLTS_TINT: Rgb565 = Rgb565::new(5, 10, 0);
const AMPS_TINT: Rgb565 = Rgb565::new(1, 9, 6);
const WATTS_TINT: Rgb565 = Rgb565::new(1, 10, 1);
/// Each charging protocol's colour: its tab, its page's cards and its
/// overview badge. Every tab in a group has a colour of its own; a family
/// (PD, Quick Charge, FCP and SCP) shares a hue in different tones; AFC
/// has a hue of its own.
const PD_ACCENT: Rgb565 = GREEN;
const PPS_ACCENT: Rgb565 = Rgb565::new(20, 63, 20);
const AVS_ACCENT: Rgb565 = Rgb565::new(2, 46, 10);
const QC2_ACCENT: Rgb565 = ORANGE;
const QC3_ACCENT: Rgb565 = Rgb565::new(31, 50, 18);
const SCP_ACCENT: Rgb565 = MAGENTA;
const FCP_ACCENT: Rgb565 = Rgb565::new(31, 44, 31);
const AFC_ACCENT: Rgb565 = Rgb565::new(8, 40, 31);
/// Spectrum bars and their peak
/// labels.
const SPECTRUM: Rgb565 = Rgb565::new(22, 16, 29);
const SPECTRUM_LABEL: Rgb565 = MAGENTA;
/// The reset hold's sweep, a neutral fill lighter than every tint, so each
/// accent stays readable over it.
const SWEEP: Rgb565 = Rgb565::new(10, 20, 10);

/// Screen width and the left/right margins, in pixels.
const WIDTH: u32 = 240;
const LEFT: i32 = 8;
const RIGHT: i32 = 232;
/// Header: title baseline and the rule under it.
const TITLE_BASELINE: i32 = 15;
const HEADER_RULE_Y: i32 = 21;
/// Header tab strip, in pixels: each tab's top and height, the shown tab's
/// label padding, a folded tab's width, the space between tabs, the
/// tab-level underline's height and the group-level marker's width.
const TAB_TOP: i32 = 3;
const TAB_HEIGHT: u32 = 16;
const TAB_PADDING: i32 = 6;
const FOLDED_TAB: u32 = 6;
const TAB_GAP: i32 = 3;
const TAB_UNDERLINE: u32 = 2;
const TAB_MARKER: u32 = 3;
const TAB_CORNER: Size = Size::new(3, 3);
/// Group dots on the header's right: diameter and centre spacing, in pixels.
const GROUP_DOT: u32 = 6;
const GROUP_DOT_PITCH: i32 = 10;
/// The group dots' centre line, level with the tab labels' capitals.
const GROUP_DOT_Y: i32 = TITLE_BASELINE - 5;
/// Button hint baseline, along the bottom edge.
pub const HINT_BASELINE: i32 = 131;
/// Card corner radius.
const CORNER: Size = Size::new(5, 5);
/// Gap between a number and its unit, in pixels.
const UNIT_GAP: i32 = 3;

/// One meter reading. `ma` is signed: negative when the charger is on the
/// plug side and current flows from plug to receptacle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub mv: u32,
    pub ma: i32,
}

impl Reading {
    pub fn mw(&self) -> u32 {
        self.mv * self.ma.unsigned_abs() / 1000
    }
}

/// Highest voltage, current magnitude and power seen since the last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Peaks {
    pub mv: u32,
    pub ma: u32,
    pub mw: u32,
}

impl Peaks {
    pub fn update(&mut self, reading: Reading) {
        self.mv = self.mv.max(reading.mv);
        self.ma = self.ma.max(reading.ma.unsigned_abs());
        self.mw = self.mw.max(reading.mw());
    }
}

/// The charging protocol in force, as far as the meter can tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Protocol {
    /// Nothing identified yet.
    #[default]
    Unknown,
    /// Type-C current advertisement without PD; `ma` is 0 for default USB power.
    TypeC {
        ma: u16,
    },
    /// The source offered PD capabilities, but no contract is known.
    PdOffer,
    /// VBUS raised above 5 V while passthrough heard no negotiation: a PD
    /// contract made before the sniffer listened; `mv` is VBUS.
    PdUnheard {
        mv: u16,
    },
    /// Fixed PD contract; `revision` is the major PD revision (2 or 3).
    Pd {
        revision: Option<u8>,
        mv: u16,
        ma: u16,
    },
    /// Programmable power supply contract.
    Pps {
        mv: u16,
        ma: u16,
    },
    /// SPR adjustable voltage supply contract.
    Avs {
        mv: u16,
        ma: u16,
    },
    /// Quick Charge 2.0 at this requested output, in mV.
    Qc2 {
        mv: u16,
    },
    /// Quick Charge 3.0 continuous mode; `mv` is the output the steps set,
    /// when this meter sends them.
    Qc3 {
        mv: Option<u16>,
    },
    /// SCP capability identified by register reads, not an output contract.
    ScpDetected,
    Scp {
        mv: u16,
        ma: u16,
    },
    /// FCP or SCP data another device sends on D−, not told apart yet.
    SingleWire,
    /// FCP at `mv`: this meter's applied request, or, for transactions
    /// another device sends, the output its latest acknowledged voltage
    /// write requested while VBUS is near it.
    Fcp {
        mv: Option<u16>,
    },
    /// SCP transactions another device sends, as for [`Self::Fcp`].
    DrivenScp {
        mv: Option<u16>,
    },
    /// This meter's applied AFC request, at `mv`.
    Afc {
        mv: u16,
    },
    /// A charging port telling its current by fixed D+/D− voltages.
    Dcp(Dcp),
    /// A BC1.2 dedicated charging port (D+ shorted to D−), as the Quick
    /// Charge test found it.
    Bc12,
}

/// What kind of supply a level is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Fixed,
    Pps,
    Avs,
}

/// A supply level, in mV and mA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supply {
    pub mv: u16,
    pub ma: u16,
    pub kind: Kind,
}

/// One PPS range the charger offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PpsRange {
    pub min_mv: u16,
    pub max_mv: u16,
    pub max_ma: u16,
}

/// One SPR AVS range the charger offers: its current up to 15 V, and above
/// 15 V when the range reaches 20 V.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AvsRange {
    pub min_mv: u16,
    pub max_mv: u16,
    pub ma_15v: u16,
    pub ma_20v: u16,
    /// EPR AVS power limit; SPR AVS instead uses the two current fields.
    pub pdp_w: Option<u16>,
}

/// Most power objects one Source_Capabilities message can carry (USB PD
/// section 6.4.1.1: up to seven data objects).
pub const MAX_OBJECTS: usize = 7;

/// What the charger offers and what this meter previewed and agreed, as the
/// selector pages show it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offer {
    /// The sink session runs, so profiles can be requested.
    pub session: bool,
    pub pd_notice: Option<&'static str>,
    /// This boot keeps PD silent for Quick Charge, so no offer is heard.
    pub quick_charge: bool,
    fixed: [Supply; MAX_OBJECTS],
    fixed_count: usize,
    pps: [PpsRange; MAX_OBJECTS],
    pps_count: usize,
    avs: [AvsRange; MAX_OBJECTS],
    avs_count: usize,
    /// The profile Left/Right previewed; nothing is sent before OK.
    pub preview: Option<Supply>,
    /// The contract in force.
    pub contract: Option<Supply>,
}

impl Offer {
    pub fn push_fixed(&mut self, mv: u16, ma: u16) {
        if let Some(slot) = self.fixed.get_mut(self.fixed_count) {
            *slot = Supply {
                mv,
                ma,
                kind: Kind::Fixed,
            };
            self.fixed_count += 1;
        }
    }

    pub fn push_pps(&mut self, range: PpsRange) {
        if let Some(slot) = self.pps.get_mut(self.pps_count) {
            *slot = range;
            self.pps_count += 1;
        }
    }

    pub fn push_avs(&mut self, range: AvsRange) {
        if let Some(slot) = self.avs.get_mut(self.avs_count) {
            *slot = range;
            self.avs_count += 1;
        }
    }

    /// Advertised maximum current of the fixed profile at `mv`.
    pub fn fixed_current(&self, mv: u16) -> Option<u16> {
        self.fixed()
            .iter()
            .find(|profile| profile.mv == mv)
            .map(|profile| profile.ma)
    }

    fn fixed(&self) -> &[Supply] {
        &self.fixed[..self.fixed_count]
    }

    fn pps(&self) -> &[PpsRange] {
        &self.pps[..self.pps_count]
    }

    fn avs(&self) -> &[AvsRange] {
        &self.avs[..self.avs_count]
    }
}

/// Page header.
pub enum Header<'a> {
    /// A page in the groups: its group's tabs as a strip, each in its own
    /// colour and only the shown one labelled, so a group fits many tabs;
    /// and a dot per group on the right.
    Tabs {
        tabs: &'a [Tab],
        /// Index of the shown tab in `tabs`.
        current: usize,
        /// The shown group's index and the group count.
        group: (usize, usize),
        /// What Left/Right move: the dots light for groups, the shown tab is
        /// underlined for tabs.
        level: Level,
        /// The PD session page is the passthrough sniffer.
        passthrough: bool,
    },
    /// The settings, outside the groups.
    Settings,
}

/// A tab's label and colour, each different from the rest of its group's,
/// so the folded bars can be told apart.
fn tab_style(tab: Tab, passthrough: bool) -> (&'static str, Rgb565) {
    match tab {
        Tab::Overview => ("OVERVIEW", CYAN),
        Tab::Graph => ("GRAPH", ORANGE),
        Tab::Stats => ("STATS", CYAN),
        Tab::Ripple => ("RIPPLE", MAGENTA),
        Tab::Spectrum => ("FFT", CYAN),
        Tab::Lines => ("LINES", YELLOW),
        Tab::Energy => ("ENERGY", GREEN),
        Tab::Fixed => ("PD PROFILES", PD_ACCENT),
        Tab::Pps => ("PPS", PPS_ACCENT),
        Tab::Avs => ("AVS", AVS_ACCENT),
        Tab::Qc2 => ("QC 2.0", QC2_ACCENT),
        Tab::Qc3 => ("QC 3.0", QC3_ACCENT),
        Tab::Scp => ("SCP", SCP_ACCENT),
        Tab::Fcp => ("FCP", FCP_ACCENT),
        Tab::Afc => ("AFC", AFC_ACCENT),
        Tab::Detail { page, .. } => match page {
            Detail::Pd if passthrough => ("PD SNIFF", GREEN),
            Detail::Pd => ("PD SESSION", GREEN),
            Detail::Charger => ("CHARGER", ORANGE),
            Detail::Cable => ("CABLE", CYAN),
            Detail::System => ("SYSTEM", YELLOW),
        },
    }
}

/// Small text buffer for formatted numbers and labels; writes past the end are dropped.
struct Label {
    bytes: [u8; 32],
    len: usize,
}

impl Label {
    // Share construction of labels that begin with text or a numeric field.
    #[inline(never)]
    fn starting(text: &[u8]) -> Self {
        Self::new().push(text)
    }

    #[inline(never)]
    fn number(value: u32, places: u32) -> Self {
        Self::new().fixed(value, places)
    }

    fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }

    fn push(mut self, text: &[u8]) -> Self {
        for &byte in text {
            if let Some(cell) = self.bytes.get_mut(self.len) {
                *cell = byte;
                self.len += 1;
            }
        }
        self
    }

    /// `value / 10^places` with `places` decimals, e.g. `fixed(2012, 2)` is "20.12".
    fn fixed(self, value: u32, places: u32) -> Self {
        self.fixed_u64(u64::from(value), places)
    }

    fn fixed_u64(self, mut value: u64, places: u32) -> Self {
        // Twenty decimal digits for u64, plus a decimal point and leading zero.
        let mut digits = [0u8; 22];
        let mut start = digits.len();
        let mut place = 0;
        loop {
            if place == places && places != 0 {
                start -= 1;
                digits[start] = b'.';
            }
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            place += 1;
            if value == 0 && place > places {
                break;
            }
        }
        self.push(&digits[start..])
    }

    /// Milli-units with two decimals, e.g. 2012 mV is "2.01".
    fn hundredths(self, milli: u32) -> Self {
        self.fixed(milli / 10, 2)
    }

    /// Hours, minutes and seconds from ms, e.g. "1:02:03"; hours grow past 99.
    fn duration(self, ms: u64) -> Self {
        let seconds = ms / 1000;
        let two = |value: u64| [b'0' + (value / 10) as u8, b'0' + (value % 10) as u8];
        self.fixed_u64(seconds / 3600, 0)
            .push(b":")
            .push(&two(seconds / 60 % 60))
            .push(b":")
            .push(&two(seconds % 60))
    }

    /// Milli-units with three decimals, giving up decimals to stay within six
    /// characters: "5.130", "45.000", "100.00", "1128.7".
    fn thousandths(self, milli: u32) -> Self {
        match milli {
            0..100_000 => self.fixed(milli, 3),
            100_000..1_000_000 => self.fixed(milli / 10, 2),
            _ => self.fixed(milli / 100, 1),
        }
    }

    /// Watts from mW: two decimals, one from 100 W so it keeps five characters.
    fn watts(self, mw: u32) -> Self {
        if mw >= 100_000 {
            self.fixed(mw / 100, 1)
        } else {
            self.hundredths(mw)
        }
    }

    /// Whole volts when exact ("9V"), otherwise two decimals ("9.20V").
    fn volts(self, mv: u16) -> Self {
        let mv = u32::from(mv);
        if mv.is_multiple_of(1000) {
            self.fixed(mv / 1000, 0).push(b"V")
        } else {
            self.hundredths(mv).push(b"V")
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

/// A frame to draw on, which may also record the page for a snapshot.
pub trait Target: DrawTarget<Color = Rgb565> {
    /// Read the existing RGB565 pixel under a glyph edge (panel order).
    fn background(&self, index: usize) -> Rgb565;
    fn snapshot(&mut self) -> Option<&mut firmware_core::snapshot::Snapshot>;
}

/// Add a string [`text`] draws to `snapshot`. Kept out of line, so the
/// firmware can link it into the upper region with the snapshot code.
#[inline(never)]
fn record(
    snapshot: &mut firmware_core::snapshot::Snapshot,
    font: &FontRenderer,
    content: &str,
    position: Point,
    horizontal: HorizontalAlignment,
    color: Rgb565,
) {
    let font_box = font.get_font_bounding_box(VerticalPosition::Baseline).size;
    snapshot.text(
        position.x,
        position.y,
        color.into_storage(),
        (font_box.width, font_box.height),
        horizontal as u8,
        content,
    );
}

/// One text run, one bit per pixel. The two guard columns keep the
/// neighbouring glyph bits separate from nearby graphics and selection fills.
/// All five UI faces fit between 27 rows above and 4 below the baseline.
struct Glyphs([u32; WIDTH as usize + 2]);

impl OriginDimensions for Glyphs {
    fn size(&self) -> Size {
        Size::new(WIDTH, 32)
    }
}

impl DrawTarget for Glyphs {
    type Color = Rgb565;
    type Error = core::convert::Infallible;
    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        iter: I,
    ) -> Result<(), Self::Error> {
        for Pixel(p, _) in iter {
            if (p.x as u32) < WIDTH && (p.y as u32) < 32 {
                self.0[p.x as usize + 1] |= 1 << p.y;
            }
        }
        Ok(())
    }
}

/// Mix in eighths on the actual background, including inverted text and
/// partial reset sweeps. Leave solid strokes and straight edges alone.
fn paint<D: Target>(target: &mut D, glyphs: &Glyphs, top: i32, ink: Rgb565, large: bool) {
    for x in 0..WIDTH as usize {
        let w = glyphs.0[x];
        let c = glyphs.0[x + 1];
        let e = glyphs.0[x + 2];
        if c | w | e == 0 {
            continue;
        }
        let n = c << 1;
        let s = c >> 1;
        let corners = (w ^ e) & (n ^ s);
        // Diagonals flanking each corner, compared with the centre.
        let flip = w ^ n;
        let a = c ^ (((w << 1) & flip) | ((e << 1) & !flip));
        let b = c ^ (((e >> 1) & flip) | ((w >> 1) & !flip));
        let edges = corners & (a | b);
        let mut pixels = c | edges;
        while pixels != 0 {
            let bit = pixels.isolate_lowest_one();
            let y = top + pixels.trailing_zeros() as i32;
            pixels &= pixels - 1;
            if y as u32 >= firmware_core::panel::HEIGHT as u32 {
                continue;
            }
            let mut color = ink;
            if edges & bit != 0 {
                let v = 2 + u16::from(large && a & b & bit != 0);
                let alpha = if c & bit == 0 { v } else { 8 - v };
                let bg = target.background(y as usize * WIDTH as usize + x);
                let mix = |f: u8, d: u8| {
                    ((u16::from(f) * alpha + u16::from(d) * (8 - alpha) + 4) >> 3) as u8
                };
                color = Rgb565::new(
                    mix(ink.r(), bg.r()),
                    mix(ink.g(), bg.g()),
                    mix(ink.b(), bg.b()),
                );
            }
            let _ = target.draw_iter([Pixel(Point::new(x as i32, y), color)]);
        }
    }
}

/// Draw `content` on its baseline and return the x just past it, recording
/// it in the target's snapshot, if any.
fn text<D: Target>(
    target: &mut D,
    font: &FontRenderer,
    content: &str,
    position: Point,
    horizontal: HorizontalAlignment,
    color: Rgb565,
) -> i32 {
    if let Some(snapshot) = target.snapshot() {
        record(snapshot, font, content, position, horizontal, color);
    }
    draw_text_run(target, font, content, position, horizontal, color).1
}

/// Paint a baseline-aligned run without recording a snapshot. Returns the
/// left and exclusive right edges, also used to position saved text on PC.
pub fn draw_text_run<D: Target>(
    target: &mut D,
    font: &FontRenderer,
    content: &str,
    position: Point,
    horizontal: HorizontalAlignment,
    color: Rgb565,
) -> (i32, i32) {
    let mut glyphs = Glyphs([0; WIDTH as usize + 2]);
    let area = font
        .render_aligned(
            content,
            Point::new(position.x, POWER_INK),
            VerticalPosition::Baseline,
            horizontal,
            FontColor::Transparent(color),
            &mut glyphs,
        )
        .ok()
        .flatten();
    let large = font
        .get_font_bounding_box(VerticalPosition::Baseline)
        .size
        .height
        > 16;
    paint(target, &glyphs, position.y - POWER_INK, color, large);
    area.map_or((position.x, position.x), |area| {
        let left = area.top_left.x;
        (left, left + area.size.width as i32)
    })
}

/// Solid rectangles in a full panel buffer. Clip once and work in the
/// destination's native colour order. Graph fills are mostly 1px columns.
pub fn fill_panel<C: Copy>(frame: &mut [C], area: &Rectangle, color: C) {
    use firmware_core::panel::{HEIGHT as H, WIDTH as W};
    let axis = |start: i32, len: u32, limit: u16| {
        let end = start.saturating_add_unsigned(len).min(i32::from(limit));
        (start.max(0) as usize, end.max(0) as usize)
    };
    let (left, right) = axis(area.top_left.x, area.size.width, W);
    let (top, bottom) = axis(area.top_left.y, area.size.height, H);
    if left >= right || top >= bottom {
        return;
    }
    let stride = usize::from(W);
    let rows = &mut frame[top * stride..bottom * stride];
    if right - left == 1 {
        for row in rows.chunks_exact_mut(stride) {
            row[left] = color;
        }
    } else {
        for row in rows.chunks_exact_mut(stride) {
            row[left..right].fill(color);
        }
    }
}

fn fill<D: Target>(target: &mut D, area: Rectangle, color: Rgb565) {
    target.fill_solid(&area, color).ok();
}

/// Horizontal inset from the outer edge at `row` inside a circular corner of
/// radius `r`, matching `embedded-graphics`'s `EllipseQuadrant` threshold.
fn corner_inset(r: u32, row: u32) -> u32 {
    if row >= r {
        return 0;
    }
    let d = 2 * r;
    let threshold = if d <= 4 { d * d - d / 2 } else { d * d };
    let dy = d as i32 - 1 - 2 * row as i32;
    let dy2 = (dy * dy) as u32;
    for col in 0..r {
        let dx = d as i32 - 1 - 2 * col as i32;
        if (dx * dx) as u32 + dy2 < threshold {
            return col;
        }
    }
    r
}

/// Fill `area` with equal circular corners of radius `corner` (clamped to fit).
#[inline(never)]
fn fill_rounded<D: Target>(target: &mut D, area: Rectangle, corner: Size, color: Rgb565) {
    let (w, h) = (area.size.width, area.size.height);
    if w == 0 || h == 0 {
        return;
    }
    let r = corner.width.min(w / 2).min(h / 2);
    if r == 0 {
        fill(target, area, color);
        return;
    }
    let (x0, y0) = (area.top_left.x, area.top_left.y);
    for row in 0..r {
        let inset = corner_inset(r, row);
        let span = w - 2 * inset;
        let x = x0 + inset as i32;
        fill(
            target,
            Rectangle::new(Point::new(x, y0 + row as i32), Size::new(span, 1)),
            color,
        );
        fill(
            target,
            Rectangle::new(Point::new(x, y0 + (h - 1 - row) as i32), Size::new(span, 1)),
            color,
        );
    }
    if h > 2 * r {
        fill(
            target,
            Rectangle::new(Point::new(x0, y0 + r as i32), Size::new(w, h - 2 * r)),
            color,
        );
    }
}

/// Fill a circle of even `diameter` centred on `center`.
fn fill_circle<D: Target>(target: &mut D, center: Point, diameter: u32, color: Rgb565) {
    fill_rounded(
        target,
        Rectangle::with_center(center, Size::new_equal(diameter)),
        Size::new_equal(diameter / 2),
        color,
    );
}

/// 1 px line using `Line::points()` so thick-line stroke machinery is not linked.
#[inline(never)]
fn line<D: Target>(target: &mut D, from: Point, to: Point, color: Rgb565) {
    target
        .draw_iter(
            Line::new(from, to)
                .points()
                .map(|point| Pixel(point, color)),
        )
        .ok();
}

fn rule<D: Target>(target: &mut D, y: i32) {
    fill(
        target,
        Rectangle::new(Point::new(LEFT - 2, y), Size::new(WIDTH - 12, 1)),
        RULE,
    );
}

/// The reset hold's sweep over `area`: `steps` of [`RESET_STEPS`] filled
/// from the left, over the card's fill and under its text.
fn sweep<D: Target>(target: &mut D, area: Rectangle, steps: u8) {
    let width = area.size.width * u32::from(steps) / u32::from(RESET_STEPS);
    fill_rounded(
        target,
        Rectangle::new(area.top_left, Size::new(width, area.size.height)),
        CORNER,
        SWEEP,
    );
}

/// A number followed by its unit.
fn value_with_unit<D: Target>(
    target: &mut D,
    font: &FontRenderer,
    value: &Label,
    unit: &str,
    position: Point,
    color: Rgb565,
) {
    let end = text(
        target,
        font,
        value.as_str(),
        position,
        HorizontalAlignment::Left,
        color,
    );
    text(
        target,
        &BOLD,
        unit,
        Point::new(end + UNIT_GAP, position.y),
        HorizontalAlignment::Left,
        color,
    );
}

/// The tab strip and group dots, or the settings title, and the rule.
fn draw_header<D: Target>(target: &mut D, header: &Header<'_>) {
    rule(target, HEADER_RULE_Y);
    let &Header::Tabs {
        tabs,
        current,
        group: (shown_group, groups),
        level,
        passthrough,
    } = header
    else {
        fill(
            target,
            Rectangle::new(Point::new(LEFT - 2, 5), Size::new(3, 13)),
            YELLOW,
        );
        text(
            target,
            &BOLD,
            "SETTINGS",
            Point::new(LEFT + 5, TITLE_BASELINE),
            HorizontalAlignment::Left,
            YELLOW,
        );
        return;
    };
    let mut x = LEFT - 2;
    let mut shown_color = WHITE;
    for (index, tab) in tabs.iter().enumerate() {
        let (label, color) = tab_style(*tab, passthrough);
        let shown = index == current;
        let width = if shown {
            let label_width = BOLD
                .get_rendered_dimensions(label, Point::zero(), VerticalPosition::Baseline)
                .map_or(0, |dimensions| dimensions.advance.x);
            (label_width + 2 * TAB_PADDING) as u32
        } else {
            FOLDED_TAB
        };
        let area = Rectangle::new(Point::new(x, TAB_TOP), Size::new(width, TAB_HEIGHT));
        // The shown tab marks the level: a bar beside its name while
        // Left/Right move between groups, an underline while they move
        // between tabs, a filled tab once the page itself has them.
        let line = Size::zero();
        let (marker, corner, label_color) = match level {
            _ if !shown => (area, TAB_CORNER, color),
            Level::Groups => (
                Rectangle::new(area.top_left, Size::new(TAB_MARKER, TAB_HEIGHT)),
                line,
                color,
            ),
            Level::Tabs => (
                Rectangle::new(
                    Point::new(x, HEADER_RULE_Y + 1 - TAB_UNDERLINE as i32),
                    Size::new(width, TAB_UNDERLINE),
                ),
                line,
                color,
            ),
            Level::Page => (area, TAB_CORNER, BLACK),
        };
        fill_rounded(target, marker, corner, color);
        if shown {
            shown_color = color;
            text(
                target,
                &BOLD,
                label,
                Point::new(x + TAB_PADDING, TITLE_BASELINE),
                HorizontalAlignment::Left,
                label_color,
            );
        }
        x += width as i32 + TAB_GAP;
    }
    let lit = if level == Level::Groups {
        shown_color
    } else {
        MUTED
    };
    for index in 0..groups {
        let offset = GROUP_DOT_PITCH * (groups - 1 - index) as i32;
        fill_circle(
            target,
            Point::new(RIGHT - GROUP_DOT as i32 / 2 - offset, GROUP_DOT_Y),
            GROUP_DOT,
            if index == shown_group { lit } else { RULE },
        );
    }
}

/// The bottom hint: `content`, the page's own, unless Left/Right move
/// between groups.
fn hint<D: Target>(target: &mut D, header: &Header<'_>, content: &str) {
    let line = if matches!(
        header,
        Header::Tabs {
            level: Level::Groups,
            ..
        }
    ) {
        "< > groups  OK tabs"
    } else {
        content
    };
    text(
        target,
        fit_text(line.len(), 224),
        line,
        Point::new(LEFT, HINT_BASELINE),
        HorizontalAlignment::Left,
        MUTED,
    );
}

// Single-byte labels only. Choose among the three faces already in flash.
// Reserve any gaps between adjacent fields before calling this.
fn fit_text(chars: usize, pixels: usize) -> &'static FontRenderer {
    if chars * 8 <= pixels {
        &BOLD
    } else if chars * 7 <= pixels {
        &ROW
    } else {
        &PLAIN
    }
}

/// Badge text and colour for a protocol.
fn protocol_badge(protocol: Protocol) -> (&'static str, Rgb565) {
    match protocol {
        Protocol::Unknown => ("NONE", MUTED),
        Protocol::TypeC { ma: 0 } => ("USB", WHITE),
        Protocol::TypeC { .. } => ("TYPE-C", WHITE),
        Protocol::PdOffer | Protocol::PdUnheard { .. } | Protocol::Pd { revision: None, .. } => {
            ("PD", PD_ACCENT)
        }
        Protocol::Pd {
            revision: Some(3), ..
        } => ("PD 3.x", PD_ACCENT),
        Protocol::Pd { .. } => ("PD 2.0", CYAN),
        Protocol::Pps { .. } => ("PPS", PPS_ACCENT),
        Protocol::Avs { .. } => ("AVS", AVS_ACCENT),
        Protocol::Qc2 { .. } => ("QC 2.0", QC2_ACCENT),
        Protocol::Qc3 { .. } => ("QC 3.0", QC3_ACCENT),
        Protocol::ScpDetected | Protocol::Scp { .. } | Protocol::DrivenScp { .. } => {
            ("SCP", SCP_ACCENT)
        }
        Protocol::Fcp { .. } => ("FCP", FCP_ACCENT),
        Protocol::Afc { .. } => ("AFC", AFC_ACCENT),
        Protocol::SingleWire => ("FCP/SCP", SCP_ACCENT),
        Protocol::Dcp(Dcp::Bias1V2) => ("1.2V DCP", YELLOW),
        Protocol::Dcp(_) => ("DIVIDER", YELLOW),
        Protocol::Bc12 => ("BC1.2", WHITE),
    }
}

/// Colour of a supply voltage: cooler for low, warmer for high.
fn level_color(mv: u16) -> Rgb565 {
    match mv {
        0..=5_500 => WHITE,
        5_501..=9_500 => CYAN,
        9_501..=12_500 => GREEN,
        12_501..=15_500 => YELLOW,
        _ => ORANGE,
    }
}

/// The least padding inside a card, between its edge and its content, in
/// pixels. Cards fill the page from under the header rule to 2 px above the
/// hint row's ink, so a page with fewer cards gives each more room, its
/// content centred.
const PAD: i32 = 5;
const CONTENT_BOTTOM: i32 = HINT_BASELINE - PLAIN_INK - 3;
/// Rows the fonts ink above their baseline, measured by rendering them:
/// `PLAIN` capitals and digits, `READING` and `POWER` digits.
const PLAIN_INK: i32 = 8;
const READING_INK: i32 = 19;
const POWER_INK: i32 = 27;

/// Outlined cards, on the PD trigger pages: an outline in
/// the card's colour on the bare background, with its label in `PLAIN`
/// sitting on the top edge, the edge running through the label's middle
/// and cut away round it. The first label's ink starts just under the
/// header rule, the next label's 2 clear rows under the cards above.
const OUTLINED_GAP: i32 = 2;
/// Rows of label ink above and below a card's top edge.
const LABEL_ABOVE_EDGE: i32 = PLAIN_INK / 2;
const LABEL_BELOW_EDGE: i32 = PLAIN_INK - LABEL_ABOVE_EDGE;
const OUTLINED_TOP: i32 = HEADER_RULE_Y + 2 + LABEL_ABOVE_EDGE;
/// A label's left edge, from its card's.
const OUTLINED_LABEL_LEFT: i32 = PAD + 2;
/// Rows from one outlined card's bottom to the next one's top edge.
const OUTLINED_SPACING: i32 = OUTLINED_GAP + LABEL_ABOVE_EDGE;
/// The baseline, under an outlined card's top edge, of an `ink` row value
/// centred between the label's lower half and the bottom edge.
const fn outlined_value(height: u32, ink: i32) -> i32 {
    let top = LABEL_BELOW_EDGE + 1;
    top + (height as i32 - 1 - top - ink) / 2 + ink
}

/// Overview cards pad 3 px above the bottom edge; shared with the graph
/// header and range cards.
const OVERVIEW_PAD: i32 = 3;
/// Protocol strip height and baseline, shared with the output card.
const STRIP_VALUE: i32 = LABEL_BELOW_EDGE + 2 + PLAIN_INK;
const STRIP_HEIGHT: u32 = (STRIP_VALUE + OVERVIEW_PAD + 1) as u32;

/// An outlined card: an outline in `color` with `label` on its top edge,
/// the edge cut away round the label. `steps` of the reset sweep fill the
/// inside under the outline.
fn outlined_card<D: Target>(
    target: &mut D,
    area: Rectangle,
    label: &str,
    color: Rgb565,
    steps: u8,
) {
    sweep(target, area, steps);
    labelled_outline(target, area, label, color, color);
}

/// A 1 px rounded outline round `area`, `corner` the corner radius.
#[inline(never)]
fn rounded_outline<D: Target>(target: &mut D, area: Rectangle, corner: Size, color: Rgb565) {
    let (w, h) = (area.size.width, area.size.height);
    if w == 0 || h == 0 {
        return;
    }
    let r = corner.width.min(w / 2).min(h / 2);
    let inner_r = r
        .saturating_sub(1)
        .min(w.saturating_sub(2) / 2)
        .min(h.saturating_sub(2) / 2);
    let (x0, y0) = (area.top_left.x, area.top_left.y);
    let band = r.max(1);
    for row in 0..band {
        let out = corner_inset(r, row);
        let (span, split) = if row == 0 || w <= 2 || h <= 2 {
            (w - 2 * out, false)
        } else {
            let inn = 1 + corner_inset(inner_r, row - 1);
            let s = inn.saturating_sub(out).max(1);
            (s, w > 2 * (out + s))
        };
        for y in [y0 + row as i32, y0 + (h - 1 - row) as i32] {
            if split {
                fill(
                    target,
                    Rectangle::new(Point::new(x0 + out as i32, y), Size::new(span, 1)),
                    color,
                );
                fill(
                    target,
                    Rectangle::new(
                        Point::new(x0 + (w - out - span) as i32, y),
                        Size::new(span, 1),
                    ),
                    color,
                );
            } else {
                fill(
                    target,
                    Rectangle::new(Point::new(x0 + out as i32, y), Size::new(w - 2 * out, 1)),
                    color,
                );
            }
        }
    }
    if h > 2 * band {
        let side_h = h - 2 * band;
        fill(
            target,
            Rectangle::new(Point::new(x0, y0 + band as i32), Size::new(1, side_h)),
            color,
        );
        fill(
            target,
            Rectangle::new(
                Point::new(x0 + (w - 1) as i32, y0 + band as i32),
                Size::new(1, side_h),
            ),
            color,
        );
    }
}

/// An outline in `outline` with `label` in `color` on its top edge, the
/// edge cut away round the label.
fn labelled_outline<D: Target>(
    target: &mut D,
    area: Rectangle,
    label: &str,
    color: Rgb565,
    outline: Rgb565,
) {
    rounded_outline(target, area, CORNER, outline);
    let left = area.top_left.x + OUTLINED_LABEL_LEFT;
    fill(
        target,
        Rectangle::new(
            Point::new(left - 2, area.top_left.y),
            Size::new((width(&PLAIN, label) + 4) as u32, 1),
        ),
        BLACK,
    );
    text(
        target,
        &PLAIN,
        label,
        Point::new(left, area.top_left.y + LABEL_BELOW_EDGE),
        HorizontalAlignment::Left,
        color,
    );
}

/// How far `content` advances in `font`, in pixels.
fn width(font: &FontRenderer, content: &str) -> i32 {
    font.get_rendered_dimensions(content, Point::zero(), VerticalPosition::Baseline)
        .map_or(0, |dimensions| dimensions.advance.x)
}

/// How the PD side of the port stands, for the Quick Charge hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QcMode {
    /// No PD contract: requests reach the charger.
    Plain,
    /// A PD contract holds the charger, which then ignores Quick Charge; OK
    /// restarts it into a silent boot.
    Pd,
    /// This boot keeps PD silent (`NextBoot::silent`); OK on a PD tab
    /// restarts the charger into PD.
    Silent,
}

/// A Quick Charge tab under a PD contract, which the charger then ignores:
/// only how to switch.
fn pd_mode<D: Target>(target: &mut D, header: &Header<'_>) {
    notice(target, "PD MODE", "the charger ignores QC under PD", GREEN);
    hint(target, header, "OK switch to QC, up to 20V");
}

/// A silent boot has just one chance to restart PD. Once requested, show
/// the result instead of offering an OK action that no longer has a receiver.
fn qc_mode<D: Target>(target: &mut D, header: &Header<'_>, status: Option<&str>) {
    if let Some(status) = status {
        notice(target, "PD RESTART", status, YELLOW);
    } else {
        notice(target, "LEGACY MODE", "PD is off for QC / SCP", ORANGE);
        hint(target, header, "< > tabs  OK back to PD");
    }
}

/// Centred notice for a selector page with nothing to select.
/// Startup found the upper code region missing or from another build: the
/// PD stack cannot run, so only this screen is shown.
pub fn draw_upper_missing<D: Target>(target: &mut D) {
    notice(
        target,
        "PD CODE MISSING",
        "flash the release image again",
        YELLOW,
    );
}

fn notice<D: Target>(target: &mut D, title: &str, detail: &str, color: Rgb565) {
    text(
        target,
        &BOLD,
        title,
        Point::new(WIDTH as i32 / 2, 66),
        HorizontalAlignment::Center,
        color,
    );
    text(
        target,
        &PLAIN,
        detail,
        Point::new(WIDTH as i32 / 2, 86),
        HorizontalAlignment::Center,
        MUTED,
    );
}

/// Settings rows: first baseline and pitch.
const SETTINGS_BASELINE: i32 = 35;
// Compact spacing on the charging logs page.
const SETTINGS_PITCH: i32 = 14;
/// Settings row highlight and edit frame height.
const SETTINGS_ROW_HEIGHT: u32 = SETTINGS_PITCH as u32 + 1;

/// Baseline of the status line, below the rows and above the hint.
const STATUS_BASELINE: i32 = 117;
