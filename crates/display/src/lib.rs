//! Framebuffer and memory-LCD command encoder. `no_std`, no allocation, no hardware access.
//!
//! UNVERIFIED ON HARDWARE. Geometry, pixel format and the command set are assumptions, not
//! evidence. The RE notes (`docs/re/display.md`) found display strings but no resolution, pixel
//! format or panel command bytes. The defaults below are placeholders to replace once the panel
//! is identified (C-P4-5). Every value that depends on the panel is a parameter, not a constant.
//!
//! Pixel format assumed: one bit per pixel, most significant bit first, rows padded to whole
//! bytes. Command format assumed: a Sharp-style memory LCD line update (command byte, then per
//! line a 1-based line address, the line's bytes and a zero trailer).

#![no_std]

#[cfg(feature = "watch")]
pub mod watch;

/// Panel size in pixels. Assumed 240 x 240 from the task hint; not confirmed from the RE notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub width: u16,
    pub height: u16,
}

impl Geometry {
    /// Assumed panel. UNVERIFIED ON HARDWARE.
    pub const ASSUMED: Geometry = Geometry {
        width: 240,
        height: 240,
    };

    /// Bytes in one row at one bit per pixel.
    pub fn row_bytes(&self) -> usize {
        usize::from(self.width).div_ceil(8)
    }

    /// Bytes in the whole framebuffer.
    pub fn buffer_len(&self) -> usize {
        self.row_bytes() * usize::from(self.height)
    }
}

/// Errors from framebuffer and encoder operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The geometry has a zero dimension.
    BadGeometry,
    /// The backing buffer is not the size the geometry needs.
    BufferSize { need: usize, have: usize },
    /// A coordinate or line is outside the panel.
    OutOfRange,
    /// The output buffer cannot hold the encoded command.
    OutputTooSmall { need: usize },
}

/// Command byte for a line update. Assumed value.
pub const CMD_WRITE_LINES: u8 = 0x80;
/// Command byte that clears the whole panel. Assumed value.
pub const CMD_CLEAR: u8 = 0x20;
/// Trailer byte after each line and after the command. Assumed value.
pub const TRAILER: u8 = 0x00;

/// A one-bit-per-pixel framebuffer over caller-owned storage.
#[derive(Debug)]
pub struct Framebuffer<'a> {
    geometry: Geometry,
    bytes: &'a mut [u8],
}

impl<'a> Framebuffer<'a> {
    /// Wraps `bytes`, which must be exactly `geometry.buffer_len()` long.
    pub fn new(geometry: Geometry, bytes: &'a mut [u8]) -> Result<Self, Error> {
        if geometry.width == 0 || geometry.height == 0 {
            return Err(Error::BadGeometry);
        }
        let need = geometry.buffer_len();
        if bytes.len() != need {
            return Err(Error::BufferSize {
                need,
                have: bytes.len(),
            });
        }
        Ok(Framebuffer { geometry, bytes })
    }

    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// The bytes of row `y` (0-based).
    pub fn row(&self, y: u16) -> Result<&[u8], Error> {
        if y >= self.geometry.height {
            return Err(Error::OutOfRange);
        }
        let start = usize::from(y) * self.geometry.row_bytes();
        Ok(&self.bytes[start..start + self.geometry.row_bytes()])
    }

    /// Sets pixel `(x, y)` on or off.
    pub fn set(&mut self, x: u16, y: u16, on: bool) -> Result<(), Error> {
        let (index, mask) = self.locate(x, y)?;
        if on {
            self.bytes[index] |= mask;
        } else {
            self.bytes[index] &= !mask;
        }
        Ok(())
    }

    /// Reads pixel `(x, y)`.
    pub fn get(&self, x: u16, y: u16) -> Result<bool, Error> {
        let (index, mask) = self.locate(x, y)?;
        Ok(self.bytes[index] & mask != 0)
    }

    /// Fills the whole buffer with `on`.
    pub fn fill(&mut self, on: bool) {
        let v = if on { 0xFF } else { 0x00 };
        self.bytes.iter_mut().for_each(|b| *b = v);
    }

    fn locate(&self, x: u16, y: u16) -> Result<(usize, u8), Error> {
        if x >= self.geometry.width || y >= self.geometry.height {
            return Err(Error::OutOfRange);
        }
        let index = usize::from(y) * self.geometry.row_bytes() + usize::from(x) / 8;
        let mask = 0x80u8 >> (x % 8);
        Ok((index, mask))
    }
}

/// Encodes a clear command into `out`. Returns the bytes written.
pub fn encode_clear(out: &mut [u8]) -> Result<usize, Error> {
    if out.len() < 2 {
        return Err(Error::OutputTooSmall { need: 2 });
    }
    out[0] = CMD_CLEAR;
    out[1] = TRAILER;
    Ok(2)
}

/// Encodes an update of rows `first..first + count` (0-based) into `out`.
/// Returns the bytes written. Each line is written as its 1-based address, its bytes and a trailer.
pub fn encode_lines(
    fb: &Framebuffer<'_>,
    first: u16,
    count: u16,
    out: &mut [u8],
) -> Result<usize, Error> {
    let g = fb.geometry();
    let end = u32::from(first) + u32::from(count);
    if count == 0 || end > u32::from(g.height) {
        return Err(Error::OutOfRange);
    }
    let row = g.row_bytes();
    let need = 1 + usize::from(count) * (1 + row + 1) + 1;
    if out.len() < need {
        return Err(Error::OutputTooSmall { need });
    }
    let mut n = 0;
    out[n] = CMD_WRITE_LINES;
    n += 1;
    for y in first..first + count {
        let line = u16::try_from(usize::from(y) + 1).map_err(|_| Error::OutOfRange)?;
        // Address is one byte, so only panels up to 255 lines can be addressed this way.
        let addr = u8::try_from(line).map_err(|_| Error::OutOfRange)?;
        out[n] = addr;
        n += 1;
        out[n..n + row].copy_from_slice(fb.row(y)?);
        n += row;
        out[n] = TRAILER;
        n += 1;
    }
    out[n] = TRAILER;
    n += 1;
    Ok(n)
}

/// A place to send encoded commands. Implemented per target; the host has none.
pub trait Transport {
    type Error;
    fn send(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Geometry = Geometry {
        width: 10,
        height: 3,
    };

    #[test]
    fn geometry_sizes() {
        assert_eq!(SMALL.row_bytes(), 2);
        assert_eq!(SMALL.buffer_len(), 6);
        assert_eq!(Geometry::ASSUMED.row_bytes(), 30);
        assert_eq!(Geometry::ASSUMED.buffer_len(), 7200);
    }

    #[test]
    fn rejects_zero_geometry_and_wrong_buffer_size() {
        let mut buf = [0u8; 6];
        let zero = Geometry {
            width: 0,
            height: 3,
        };
        assert_eq!(
            Framebuffer::new(zero, &mut buf).unwrap_err(),
            Error::BadGeometry
        );
        let mut short = [0u8; 5];
        assert_eq!(
            Framebuffer::new(SMALL, &mut short).unwrap_err(),
            Error::BufferSize { need: 6, have: 5 }
        );
    }

    #[test]
    fn pixels_pack_msb_first_per_row() {
        let mut buf = [0u8; 6];
        let mut fb = Framebuffer::new(SMALL, &mut buf).unwrap();
        fb.set(0, 0, true).unwrap();
        fb.set(7, 0, true).unwrap();
        fb.set(8, 0, true).unwrap();
        // Row 0: x=0 is bit 7 of byte 0, x=7 is bit 0 of byte 0, x=8 is bit 7 of byte 1.
        assert_eq!(fb.row(0).unwrap(), &[0b1000_0001, 0b1000_0000]);
        assert_eq!(fb.row(1).unwrap(), &[0, 0]);
        assert!(fb.get(7, 0).unwrap());
        assert!(!fb.get(6, 0).unwrap());
        fb.set(0, 0, false).unwrap();
        assert!(!fb.get(0, 0).unwrap());
    }

    #[test]
    fn out_of_range_pixels_are_refused() {
        let mut buf = [0u8; 6];
        let mut fb = Framebuffer::new(SMALL, &mut buf).unwrap();
        assert_eq!(fb.set(10, 0, true), Err(Error::OutOfRange));
        assert_eq!(fb.set(0, 3, true), Err(Error::OutOfRange));
        assert_eq!(fb.get(10, 0), Err(Error::OutOfRange));
        assert_eq!(fb.row(3), Err(Error::OutOfRange));
    }

    #[test]
    fn fill_sets_every_bit_within_the_panel_bytes() {
        let mut buf = [0u8; 6];
        let mut fb = Framebuffer::new(SMALL, &mut buf).unwrap();
        fb.fill(true);
        assert_eq!(fb.row(2).unwrap(), &[0xFF, 0xFF]);
        fb.fill(false);
        assert_eq!(fb.row(0).unwrap(), &[0, 0]);
    }

    #[test]
    fn clear_command_bytes() {
        let mut out = [0xEEu8; 4];
        assert_eq!(encode_clear(&mut out), Ok(2));
        assert_eq!(&out[..2], &[CMD_CLEAR, TRAILER]);
        let mut tiny = [0u8; 1];
        assert_eq!(
            encode_clear(&mut tiny),
            Err(Error::OutputTooSmall { need: 2 })
        );
    }

    #[test]
    fn line_update_matches_the_expected_bytes() {
        let mut buf = [0u8; 6];
        let mut fb = Framebuffer::new(SMALL, &mut buf).unwrap();
        fb.set(0, 1, true).unwrap(); // row 1 = [0x80, 0x00]
        fb.set(9, 2, true).unwrap(); // row 2 = [0x00, 0x40]
        let mut out = [0u8; 32];
        let n = encode_lines(&fb, 1, 2, &mut out).unwrap();
        // command, line 2 + data + trailer, line 3 + data + trailer, final trailer
        assert_eq!(
            &out[..n],
            &[
                CMD_WRITE_LINES,
                2,
                0x80,
                0x00,
                TRAILER,
                3,
                0x00,
                0x40,
                TRAILER,
                TRAILER
            ]
        );
    }

    #[test]
    fn line_update_checks_ranges_and_output_size() {
        let mut buf = [0u8; 6];
        let fb = Framebuffer::new(SMALL, &mut buf).unwrap();
        let mut out = [0u8; 32];
        assert_eq!(encode_lines(&fb, 2, 2, &mut out), Err(Error::OutOfRange));
        assert_eq!(encode_lines(&fb, 0, 0, &mut out), Err(Error::OutOfRange));
        let mut small = [0u8; 4];
        assert!(matches!(
            encode_lines(&fb, 0, 1, &mut small),
            Err(Error::OutputTooSmall { .. })
        ));
    }

    #[test]
    fn full_panel_encodes_within_the_declared_bound() {
        let g = Geometry::ASSUMED;
        let mut buf = [0u8; 7200];
        let fb = Framebuffer::new(g, &mut buf).unwrap();
        let mut out = [0u8; 7200 + 2 * 240 + 16];
        let n = encode_lines(&fb, 0, 240, &mut out).unwrap();
        assert_eq!(n, 1 + 240 * (1 + 30 + 1) + 1);
    }
}
