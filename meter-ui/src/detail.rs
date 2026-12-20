use super::*;
use firmware_core::buttons::Detail;

/// One section of a detail list: up to eight rows of 24 characters; row 0
/// is the section heading, and blank rows are left out.
pub type Lines = [[u8; 24]; 8];

/// The most characters a detail row can show: rows start 6 px right of
/// `LEFT`, and the list font advances 6 px per character (measured), so 36
/// end at x = 230, clear of the scrollbar at `RIGHT + 1`.
pub const WIDE_COLUMNS: usize = 36;

/// How a detail list was laid out, for the input and PD tasks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListView {
    /// Last row the list can start at.
    pub end: u16,
    /// Section of the row at the top of the screen.
    pub section: u16,
}

/// Detail list rows on screen, their pitch and the first baseline (below
/// the header rule).
#[derive(Clone, Copy)]
struct Layout {
    visible: u16,
    pitch: i32,
    baseline: i32,
}

const LARGE: Layout = Layout {
    visible: 6,
    pitch: 16,
    baseline: 36,
};
const NORMAL: Layout = Layout {
    visible: 8,
    pitch: 12,
    baseline: 34,
};
/// Scrollbar track along the right edge.
const SCROLL_TRACK: Rectangle = Rectangle::new(Point::new(RIGHT + 1, 25), Size::new(3, 94));

/// The LARGE list's geometry, for the PC viewer's whole-list picture: the
/// first row's band starts at `LIST_TOP`, rows are `LIST_PITCH` apart,
/// `LIST_ROWS` to a screen, and the scrollbar starts at `SCROLLBAR_X`.
pub const LIST_TOP: i32 = LARGE.baseline - 11;
pub const LIST_PITCH: i32 = LARGE.pitch;
pub const LIST_ROWS: u16 = LARGE.visible;
pub const SCROLLBAR_X: i32 = SCROLL_TRACK.top_left.x;
/// Shortest scrollbar thumb in pixels, so a long list still shows its position.
const SCROLL_THUMB_MIN: u32 = 8;

/// A scrollbar on `SCROLL_TRACK` for `visible` of `total` rows from row
/// `first`; nothing when every row fits.
pub(super) fn scrollbar<D: Target>(
    target: &mut D,
    total: u32,
    visible: u32,
    first: u32,
    color: Rgb565,
) {
    let end = total.saturating_sub(visible);
    if end == 0 {
        return;
    }
    fill(target, SCROLL_TRACK, RULE);
    let track = SCROLL_TRACK.size.height;
    let thumb = (track * visible / total).max(SCROLL_THUMB_MIN);
    let offset = (track - thumb) * first.min(end) / end;
    fill(
        target,
        Rectangle::new(
            SCROLL_TRACK.top_left + Point::new(0, offset as i32),
            Size::new(SCROLL_TRACK.size.width, thumb),
        ),
        color,
    );
}

/// A detail page in `page`'s colour: the non-blank rows of `sections` from
/// row `top`, with a scrollbar lit while `scrolling`. Rows are [`Lines`]
/// wide, or up to [`WIDE_COLUMNS`]. Share the renderer between pages with
/// the same row width rather than compiling it for each section iterator.
/// Each section is also added to the target's snapshot, if any.
/// Running state for [`draw_detail`], shared across row widths so the row
/// renderer and footer are compiled once.
struct DetailState {
    layout: Layout,
    /// The face of the section being drawn.
    face: &'static FontRenderer,
    accent: Rgb565,
    top: u16,
    rows: u16,
    view: ListView,
}

impl DetailState {
    #[inline(never)]
    fn push_row<D: Target>(&mut self, target: &mut D, section: u16, index: usize, line: &[u8]) {
        let mut printable = [b' '; WIDE_COLUMNS];
        let width = line.len().min(WIDE_COLUMNS);
        for (cell, &byte) in printable[..width].iter_mut().zip(line) {
            if byte.is_ascii_graphic() {
                *cell = byte;
            }
        }
        let content = core::str::from_utf8(&printable[..width])
            .unwrap_or("")
            .trim_ascii_end();
        if content.is_empty() {
            return;
        }
        if self.rows <= self.top {
            self.view.section = section;
        }
        if let Some(slot) = self
            .rows
            .checked_sub(self.top)
            .filter(|slot| *slot < self.layout.visible)
        {
            let (x, color) = if index == 0 {
                (LEFT, self.accent)
            } else {
                (LEFT + 6, WHITE)
            };
            text(
                target,
                self.face,
                content,
                Point::new(
                    x,
                    self.layout.baseline + self.layout.pitch * i32::from(slot),
                ),
                HorizontalAlignment::Left,
                color,
            );
        }
        self.rows = self.rows.saturating_add(1);
    }

    #[inline(never)]
    fn finish<D: Target>(
        mut self,
        target: &mut D,
        header: &Header<'_>,
        page: Detail,
        scrolling: bool,
    ) -> ListView {
        self.view.end = self.rows.saturating_sub(self.layout.visible);
        // Only the sink's PD session page scans; passthrough only listens.
        let sink = matches!(
            header,
            Header::Tabs {
                passthrough: false,
                ..
            }
        );
        scrollbar(
            target,
            u32::from(self.rows),
            u32::from(self.layout.visible),
            u32::from(self.top),
            if scrolling { self.accent } else { MUTED },
        );
        hint(
            target,
            header,
            match (scrolling, self.view.end > 0) {
                (true, _) => "< > scroll  OK done",
                (false, true) => match page {
                    Detail::Charger => "OK scroll  hold OK scan",
                    Detail::Pd if sink => "OK scroll  hold OK scan",
                    Detail::Cable => "OK scroll  hold OK read",
                    _ => "< > tabs  OK scroll",
                },
                (false, false) => match page {
                    Detail::Charger => "< > tabs  hold OK scan",
                    Detail::Pd if sink => "< > tabs  hold OK scan",
                    Detail::Cable => "< > tabs  hold OK read",
                    _ => "< > tabs  BACK groups",
                },
            },
        );
        self.view
    }
}

#[inline(never)]
pub fn draw_detail<D: Target, const WIDTH: usize>(
    target: &mut D,
    header: &Header<'_>,
    page: Detail,
    sections: &mut dyn Iterator<Item = [[u8; WIDTH]; 8]>,
    top: u16,
    scrolling: bool,
) -> ListView {
    const { assert!(WIDTH <= WIDE_COLUMNS, "detail rows wider than the screen") };
    let (_, accent) = tab_style(Tab::detail(page), false);
    draw_header(target, header);
    let mut state = DetailState {
        layout: if firmware_core::buttons::large_text() {
            LARGE
        } else {
            NORMAL
        },
        face: &PLAIN,
        accent,
        top,
        rows: 0,
        view: ListView::default(),
    };
    for (section, lines) in sections.enumerate() {
        if let Some(snapshot) = target.snapshot() {
            snapshot.section(&lines);
        }
        // One face for the whole section, so its rows match. The text area
        // has 218 px: the largest face that fits the section's longest row,
        // including units and trailing digits.
        let longest = lines
            .iter()
            .map(|line| {
                line.iter()
                    .take(WIDE_COLUMNS)
                    .rposition(u8::is_ascii_graphic)
                    .map_or(0, |last| last + 1)
            })
            .max()
            .unwrap_or(0);
        state.face = match (state.layout.visible == LARGE.visible, longest) {
            (true, 0..=27) => &BOLD,
            (true, 28..=31) => &ROW,
            _ => &PLAIN,
        };
        for (index, line) in lines.iter().enumerate() {
            state.push_row(target, section as u16, index, line);
        }
    }
    state.finish(target, header, page, scrolling)
}
