use crate::error::CodecError;
use crate::grid::{BYTES_PER_PIXEL, Grid, Rect};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    grid: Grid,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Frame, CodecError> {
        let grid = checked_grid(width, height)?;
        let expected = width as usize * height as usize * BYTES_PER_PIXEL;
        match pixels.len() == expected {
            true => Ok(Frame { grid, pixels }),
            false => Err(CodecError::WrongLength {
                expected,
                got: pixels.len(),
            }),
        }
    }

    pub fn from_strided(
        width: u32,
        height: u32,
        stride: usize,
        bytes: &[u8],
    ) -> Result<Frame, CodecError> {
        checked_grid(width, height)?;
        let row_bytes = width as usize * BYTES_PER_PIXEL;
        let needed = stride
            .saturating_mul((height as usize).saturating_sub(1))
            .saturating_add(row_bytes);
        if stride < row_bytes || bytes.len() < needed {
            return Err(CodecError::WrongLength {
                expected: needed,
                got: bytes.len(),
            });
        }
        let rows: Vec<&[u8]> = bytes
            .chunks(stride)
            .take(height as usize)
            .map(|row| &row[..row_bytes])
            .collect();
        Frame::new(width, height, rows.concat())
    }

    pub(crate) fn from_parts(grid: Grid, pixels: Vec<u8>) -> Frame {
        Frame { grid, pixels }
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn width(&self) -> u32 {
        self.grid.width()
    }

    pub fn height(&self) -> u32 {
        self.grid.height()
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    pub(crate) fn rows_of(&self, rect: Rect) -> impl Iterator<Item = &[u8]> {
        let stride = self.grid.width() as usize * BYTES_PER_PIXEL;
        let start = rect.x as usize * BYTES_PER_PIXEL;
        let width = rect.row_bytes();
        (rect.y..rect.y + rect.height).map(move |y| {
            let offset = y as usize * stride + start;
            &self.pixels[offset..offset + width]
        })
    }

    pub(crate) fn tile_bytes(&self, rect: Rect) -> Vec<u8> {
        self.rows_of(rect).collect::<Vec<_>>().concat()
    }

    pub(crate) fn same_tile(&self, other: &Frame, rect: Rect) -> bool {
        self.rows_of(rect).eq(other.rows_of(rect))
    }
}

pub(crate) fn checked_grid(width: u32, height: u32) -> Result<Grid, CodecError> {
    let fits = width > 0 && height > 0 && width <= Grid::MAX_SIDE && height <= Grid::MAX_SIDE;
    match fits {
        true => Ok(Grid::new(width, height)),
        false => Err(CodecError::BadSize { width, height }),
    }
}
