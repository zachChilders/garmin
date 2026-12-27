//! Draws ASCII text into a framebuffer with the 5 x 7 font (P4-8).
//!
//! UNVERIFIED ON HARDWARE. Pixels are set through `display::Framebuffer::set`, so
//! every pixel is bounds-checked. A character with no glyph draws as a blank of the
//! same width, so the layout does not shift.

use crate::app::font;
use display::{Error, Framebuffer};

/// Width in pixels of `len` characters at `scale`, including the gaps between them.
pub fn ascii_width(len: usize, scale: u16) -> u16 {
    if len == 0 {
        return 0;
    }
    let len = len as u16;
    len * font::WIDTH * scale + (len - 1) * scale
}

/// Draws `text` with its top-left corner at `(x, y)`. Each font pixel becomes a
/// `scale` x `scale` block.
pub fn draw_ascii(
    fb: &mut Framebuffer<'_>,
    x: u16,
    y: u16,
    scale: u16,
    text: &[u8],
) -> Result<(), Error> {
    let advance = font::WIDTH * scale + scale;
    for (i, &byte) in text.iter().enumerate() {
        let origin_x = x + i as u16 * advance;
        let rows = font::glyph(char::from(byte)).unwrap_or([0; 7]);
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..font::WIDTH {
                if bits & (0x10 >> col) == 0 {
                    continue;
                }
                let px = origin_x + col * scale;
                let py = y + row as u16 * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        fb.set(px + dx, py + dy, true)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Two ASCII digits for `n`, which must be 0 to 99. Larger values are clamped to 99.
pub fn two_digits(n: u8) -> [u8; 2] {
    let n = n.min(99);
    [b'0' + n / 10, b'0' + n % 10]
}

#[cfg(test)]
mod tests {
    use super::*;
    use display::Geometry;

    #[test]
    fn width_counts_gaps_between_glyphs_only() {
        assert_eq!(ascii_width(0, 6), 0);
        assert_eq!(ascii_width(1, 6), 30);
        assert_eq!(ascii_width(5, 6), 5 * 30 + 4 * 6);
    }

    #[test]
    fn two_digits_pads_and_clamps() {
        assert_eq!(two_digits(7), *b"07");
        assert_eq!(two_digits(23), *b"23");
        assert_eq!(two_digits(200), *b"99");
    }

    #[test]
    fn a_single_glyph_sets_only_its_pixels() {
        let mut bytes = [0u8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        // '1' at scale 1 has a set pixel at row 0, column 2 (bits 0x04).
        draw_ascii(&mut fb, 0, 0, 1, b"1").unwrap();
        assert!(fb.get(2, 0).unwrap());
        assert!(!fb.get(0, 0).unwrap());
        assert!(!fb.get(5, 0).unwrap());
    }

    #[test]
    fn drawing_off_the_panel_is_an_error_not_a_panic() {
        let mut bytes = [0u8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        assert_eq!(draw_ascii(&mut fb, 238, 0, 6, b"8"), Err(Error::OutOfRange));
    }
}
