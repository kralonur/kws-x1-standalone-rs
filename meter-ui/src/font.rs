//! One-line text in the U8g2 fonts of `u8g2-fonts`, whose own renderer the
//! tests compare with. This one draws runs instead of single pixels and has no
//! line breaks, backgrounds or characters above U+00FF. That saves 2 KB and
//! almost half of a page's drawing time. Characters a font lacks are skipped.

use embedded_graphics::prelude::Point;

/// Font data in the U8g2 format: a header, then one record per glyph.
/// <https://github.com/olikraus/u8g2/wiki/u8g2fontformat>
pub(crate) struct Font(&'static [u8]);

/// Which part of a text its position is. The numbers go into snapshots.
#[derive(Clone, Copy)]
pub(crate) enum HorizontalAlignment {
    Left,
    Center,
    Right,
}

// Header bytes: the bits of a run's length in background and foreground, of a
// glyph's fields, and where in the records the letters start.
const RUN_BITS: [usize; 2] = [2, 3];
const FIELD_BITS: [usize; 5] = [4, 5, 6, 7, 8];
const BOX_WIDTH: usize = 9;
const BOX_HEIGHT: usize = 10;
const UPPER_CASE: usize = 17;
const LOWER_CASE: usize = 19;
const HEADER: usize = 23;

struct Glyph {
    width: i32,
    height: i32,
    /// The bitmap's left edge from the pen, and its bottom above the baseline.
    left: i32,
    bottom: i32,
    advance: i32,
    bitmap: Bits,
}

/// Fields of up to eight bits, lowest bit first.
struct Bits {
    data: core::slice::Iter<'static, u8>,
    /// Bits loaded but not read yet, and their number.
    loaded: u32,
    count: u32,
}

impl Bits {
    #[inline(always)]
    fn read(&mut self, bits: u8) -> i32 {
        let bits = u32::from(bits);
        if self.count < bits {
            // A font ends with an empty record, so its glyphs never run out.
            let next = self.data.next().copied().unwrap_or(0);
            self.loaded |= u32::from(next) << self.count;
            self.count += 8;
        }
        let value = self.loaded & !(u32::MAX << bits);
        self.loaded >>= bits;
        self.count -= bits;
        value as i32
    }
}

impl Font {
    pub(crate) const fn new<F: u8g2_fonts::Font<FontDataType = &'static [u8]>>() -> Self {
        Self(F::DATA)
    }

    /// Width and height of the box that holds every glyph.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.0[BOX_WIDTH].into(), self.0[BOX_HEIGHT].into())
    }

    fn glyph(&self, character: char) -> Option<Glyph> {
        let code = u8::try_from(character).ok()?;
        let letters = match code {
            b'a'.. => Some(LOWER_CASE),
            b'A'.. => Some(UPPER_CASE),
            _ => None,
        };
        let mut at = HEADER
            + letters.map_or(0, |start| {
                usize::from(u16::from_be_bytes([self.0[start], self.0[start + 1]]))
            });
        // A record: character, its length in bytes (0 ends the list), glyph.
        while self.0[at + 1] == 0 || self.0[at] != code {
            match self.0[at + 1] {
                0 => return None,
                length => at += usize::from(length),
            }
        }
        let mut bitmap = Bits {
            data: self.0[at + 2..].iter(),
            loaded: 0,
            count: 0,
        };
        let [width, height, left, bottom, advance] = FIELD_BITS.map(|field| {
            let bits = self.0[field];
            // The last three are signed: half their range below zero.
            let zero = if field < FIELD_BITS[2] {
                0
            } else {
                1 << (bits - 1)
            };
            bitmap.read(bits) - zero
        });
        Some(Glyph {
            width,
            height,
            left,
            bottom,
            advance,
            bitmap,
        })
    }

    /// How far `text` moves the pen.
    pub(crate) fn width(&self, text: &str) -> i32 {
        let glyphs = text.chars().filter_map(|character| self.glyph(character));
        glyphs.map(|glyph| glyph.advance).sum()
    }

    /// Where the pen starts, from the text's position.
    fn offset(&self, text: &str, alignment: HorizontalAlignment) -> i32 {
        match alignment {
            HorizontalAlignment::Left => 0,
            HorizontalAlignment::Right => 1 - self.width(text),
            HorizontalAlignment::Center => {
                let (mut pen, mut left, mut width) = (0, 0, 0);
                for glyph in text.chars().filter_map(|character| self.glyph(character)) {
                    let start = pen + glyph.left;
                    if width == 0 {
                        (left, width) = (start, glyph.width);
                    } else if start != 0 {
                        let end = (left + width).max(start + glyph.width);
                        left = left.min(start);
                        width = end - left;
                    }
                    pen += glyph.advance;
                }
                if width == 0 { 0 } else { -(width / 2 + left) }
            }
        }
    }

    /// Give `run` every horizontal run (start and length) of `text` on its
    /// baseline. Returns the x past its last glyph's bitmap.
    pub(crate) fn draw(
        &self,
        text: &str,
        position: Point,
        alignment: HorizontalAlignment,
        mut run: impl FnMut(Point, u32),
    ) -> i32 {
        let mut pen = position.x + self.offset(text, alignment);
        let mut end = None;
        for mut glyph in text.chars().filter_map(|character| self.glyph(character)) {
            let left = pen + glyph.left;
            pen += glyph.advance;
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }
            end = end.max(Some(left + glyph.width));
            let top = position.y - glyph.bottom - glyph.height;
            let (mut x, mut y) = (0, 0);
            'glyph: loop {
                let [background, foreground] =
                    RUN_BITS.map(|field| glyph.bitmap.read(self.0[field]));
                // The pair of runs, repeated while a 1 follows.
                loop {
                    x += background;
                    let mut rest = foreground;
                    loop {
                        while x >= glyph.width {
                            x -= glyph.width;
                            y += 1;
                        }
                        if y >= glyph.height {
                            break 'glyph;
                        }
                        if rest == 0 {
                            break;
                        }
                        let length = rest.min(glyph.width - x);
                        run(Point::new(left + x, top + y), length as u32);
                        x += length;
                        rest -= length;
                    }
                    if glyph.bitmap.read(1) == 0 {
                        break;
                    }
                }
            }
        }
        end.unwrap_or(position.x)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use embedded_graphics::pixelcolor::BinaryColor;
    use embedded_graphics::prelude::*;
    use std::{string::String, vec::Vec};
    use u8g2_fonts::types::{self, FontColor, VerticalPosition};
    use u8g2_fonts::{FontRenderer, fonts};

    struct Pixels(Vec<Point>);
    impl OriginDimensions for Pixels {
        fn size(&self) -> Size {
            Size::new(u32::MAX, u32::MAX)
        }
    }
    impl DrawTarget for Pixels {
        type Color = BinaryColor;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = Pixel<BinaryColor>>>(
            &mut self,
            pixels: I,
        ) -> Result<(), Self::Error> {
            self.0.extend(pixels.into_iter().map(|pixel| pixel.0));
            Ok(())
        }
    }

    fn check<F: u8g2_fonts::Font<FontDataType = &'static [u8]>>() {
        let expected = FontRenderer::new::<F>().with_ignore_unknown_chars(true);
        let font = Font::new::<F>();
        let size = expected
            .get_font_bounding_box(VerticalPosition::Baseline)
            .size;
        assert_eq!(font.size(), (size.width, size.height));
        // Every character alone, then every pair of printable ones, and lines.
        let all = ('\0'..='\u{17f}').chain(['\u{2126}', '\u{ffff}', '\u{1f50b}']);
        let mut texts: Vec<String> = all.filter(|&c| c != '\n').map(String::from).collect();
        for first in ' '..='~' {
            texts.extend((' '..='~').map(|second| [first, second].iter().collect()));
        }
        texts.extend(
            ["", " ", "  A ", "20.00V  5.00A", "\u{b5}\u{3a9} x\u{20ac}"].map(String::from),
        );
        for text in &texts {
            let dimensions = expected
                .get_rendered_dimensions(text.as_str(), Point::zero(), VerticalPosition::Baseline)
                .unwrap();
            assert_eq!(font.width(text), dimensions.advance.x, "{text:?}");
            for (alignment, theirs) in [
                (HorizontalAlignment::Left, types::HorizontalAlignment::Left),
                (
                    HorizontalAlignment::Center,
                    types::HorizontalAlignment::Center,
                ),
                (
                    HorizontalAlignment::Right,
                    types::HorizontalAlignment::Right,
                ),
            ] {
                let position = Point::new(37, 51);
                let mut pixels = Pixels(Vec::new());
                let end = expected
                    .render_aligned(
                        text.as_str(),
                        position,
                        VerticalPosition::Baseline,
                        theirs,
                        FontColor::Transparent(BinaryColor::On),
                        &mut pixels,
                    )
                    .unwrap()
                    .map_or(position.x, |area| area.top_left.x + area.size.width as i32);
                let mut drawn = Vec::new();
                let past = font.draw(text, position, alignment, |start, length| {
                    drawn.extend((0..length as i32).map(|x| start + Point::new(x, 0)));
                });
                assert_eq!(drawn, pixels.0, "{text:?}");
                assert_eq!(past, end, "{text:?}");
            }
        }
    }

    #[test]
    fn same_pixels_as_u8g2_fonts() {
        check::<fonts::u8g2_font_inb19_mn>();
        check::<fonts::u8g2_font_inb27_mn>();
        check::<fonts::u8g2_font_t0_16b_mr>();
        check::<fonts::u8g2_font_t0_14b_mr>();
        check::<fonts::u8g2_font_6x13_mr>();
        check::<fonts::u8g2_font_profont12_mr>();
        check::<fonts::u8g2_font_NokiaSmallPlain_tr>();
    }
}
