//! Index U8g2 glyphs and decode their bitmaps at compile time. The packer
//! compresses similar rows across fonts; drawing only scans set runs.

use embedded_graphics::prelude::Point;

pub(crate) struct Font {
    width: u8,
    height: u8,
    stride: usize,
    records: &'static [u8],
}

/// Which part of a text its position is. The numbers go into snapshots.
#[derive(Clone, Copy)]
pub(crate) enum HorizontalAlignment {
    Left,
    Center,
    Right,
}

// U8g2 header and record layout:
// <https://github.com/olikraus/u8g2/wiki/u8g2fontformat>
const HEADER: usize = 23;
const BACKGROUND_BITS: usize = 2;
const FOREGROUND_BITS: usize = 3;
const FIELD_BITS: usize = 4;
const BOX_WIDTH: usize = 9;
const BOX_HEIGHT: usize = 10;
const FIRST: u8 = b' ';
// Width, height, left bearing, bottom bearing and advance. Zero advance
// marks holes in the character range, especially in the numeric fonts.
const METRICS: usize = 5;
// Read each byte-aligned row as a word and mask off any following bits.
// Pad the last row so even a single-byte row allows a complete word read.
const PAD: usize = size_of::<u32>() - 1;

const fn row_bytes(width: u8) -> usize {
    (width as usize).div_ceil(u8::BITS as usize)
}

const fn stride(data: &[u8]) -> usize {
    let row = row_bytes(data[BOX_WIDTH]);
    METRICS + row * data[BOX_HEIGHT] as usize
}

/// U8g2 records start with a character code and their length in bytes.
/// Index the whole range, up to the zero-length terminator.
pub(crate) const fn raster_size(data: &[u8]) -> usize {
    let mut at = HEADER;
    let mut last = FIRST;
    while data[at + 1] != 0 {
        last = data[at];
        at += data[at + 1] as usize;
    }
    (last - FIRST + 1) as usize * stride(data) + PAD
}

struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl Bits<'_> {
    const fn read(&mut self, bits: u8) -> u8 {
        let byte = self.bit / 8;
        let shift = self.bit % 8;
        self.bit += bits as usize;
        let word = u16::from_le_bytes([self.data[byte], self.data[byte + 1]]);
        ((word >> shift) & ((1 << bits) - 1)) as u8
    }
}

pub(crate) const fn raster<const N: usize>(data: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    let mut at = HEADER;
    while data[at + 1] != 0 {
        let start = (data[at] - FIRST) as usize * stride(data);
        let mut bits = Bits {
            data,
            bit: (at + 2) * 8,
        };
        // The dimensions are unsigned. The other three fields encode
        // zero halfway through their range; store them as signed bytes.
        let mut field = 0;
        while field < METRICS {
            let count = data[FIELD_BITS + field];
            let bias = if field < 2 { 0 } else { 1 << (count - 1) };
            out[start + field] = bits.read(count).wrapping_sub(bias);
            field += 1;
        }
        let width = out[start] as usize;
        let height = out[start + 1] as usize;
        // The draw loop shifts a u32 by a full run and uses advance 0 for gaps.
        assert!(width <= data[BOX_WIDTH] as usize && width < u32::BITS as usize);
        assert!(height <= data[BOX_HEIGHT] as usize && out[start + METRICS - 1] != 0);
        let row = row_bytes(data[BOX_WIDTH]);
        let mut pixel = 0;
        while pixel < width * height {
            let background = bits.read(data[BACKGROUND_BITS]) as usize;
            let foreground = bits.read(data[FOREGROUND_BITS]) as usize;
            // A continuation bit repeats the same pair, even across rows.
            loop {
                pixel += background;
                let end = pixel + foreground;
                while pixel < end && pixel < width * height {
                    let x = pixel % width;
                    out[start + METRICS + pixel / width * row + x / 8] |= 1 << (x % 8);
                    pixel += 1;
                }
                if pixel >= width * height || bits.read(1) == 0 {
                    break;
                }
            }
        }
        at += data[at + 1] as usize;
    }
    out
}

struct Glyph {
    width: i32,
    height: i32,
    left: i32,
    bottom: i32,
    advance: i32,
    bitmap: &'static [u8],
}

impl Font {
    pub(crate) const fn new(data: &[u8], records: &'static [u8]) -> Self {
        Self {
            width: data[BOX_WIDTH],
            height: data[BOX_HEIGHT],
            stride: stride(data),
            records,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width.into(), self.height.into())
    }

    fn glyph(&self, character: char) -> Option<Glyph> {
        let index = (character as usize).checked_sub(FIRST as usize)?;
        let record = self.records.get(index * self.stride..)?;
        let &[width, height, left, bottom, advance, ref bitmap @ ..] = record else {
            return None;
        };
        (advance != 0).then_some(Glyph {
            width: width.into(),
            height: height.into(),
            left: left as i8 as i32,
            bottom: bottom as i8 as i32,
            advance: advance as i8 as i32,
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
        for glyph in text.chars().filter_map(|character| self.glyph(character)) {
            let left = pen + glyph.left;
            pen += glyph.advance;
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }
            end = end.max(Some(left + glyph.width));
            let top = position.y - glyph.bottom - glyph.height;
            let mask = (1_u32 << glyph.width) - 1;
            let mut bitmap = glyph.bitmap;
            for y in 0..glyph.height {
                let Some(bytes) = bitmap.first_chunk::<4>() else {
                    break;
                };
                let mut row = u32::from_le_bytes(*bytes) & mask;
                bitmap = &bitmap[row_bytes(self.width)..];
                let mut x = left;
                while row != 0 {
                    let skip = row.trailing_zeros();
                    row >>= skip;
                    x += skip as i32;
                    let length = row.trailing_ones();
                    run(Point::new(x, top + y), length);
                    row >>= length;
                    x += length as i32;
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

    fn check<F: u8g2_fonts::Font<FontDataType = &'static [u8]>>(font: &Font) {
        let expected = FontRenderer::new::<F>().with_ignore_unknown_chars(true);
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
        check::<fonts::u8g2_font_inb19_mn>(&crate::READING);
        check::<fonts::u8g2_font_inb27_mn>(&crate::POWER);
        check::<fonts::u8g2_font_t0_16b_mr>(&crate::BOLD);
        check::<fonts::u8g2_font_t0_14b_mr>(&crate::ROW);
        check::<fonts::u8g2_font_6x13_mr>(&crate::GRAPH_VALUES);
        check::<fonts::u8g2_font_profont12_mr>(&crate::PLAIN);
        check::<fonts::u8g2_font_NokiaSmallPlain_tr>(&crate::SMALL);
    }
}
