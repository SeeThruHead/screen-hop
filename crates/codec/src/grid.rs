use serde::{Deserialize, Serialize};

pub const TILE_WIDTH: u32 = 128;
pub const TILE_HEIGHT: u32 = 64;
pub const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn byte_len(self) -> usize {
        self.row_bytes() * self.height as usize
    }

    pub fn row_bytes(self) -> usize {
        self.width as usize * BYTES_PER_PIXEL
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TilePosition {
    pub column: u16,
    pub row: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Grid {
    width: u32,
    height: u32,
}

impl Grid {
    pub const MAX_SIDE: u32 = u16::MAX as u32 * TILE_HEIGHT;

    pub(crate) fn new(width: u32, height: u32) -> Grid {
        Grid { width, height }
    }

    pub fn width(self) -> u32 {
        self.width
    }

    pub fn height(self) -> u32 {
        self.height
    }

    pub fn columns(self) -> u32 {
        self.width.div_ceil(TILE_WIDTH)
    }

    pub fn rows(self) -> u32 {
        self.height.div_ceil(TILE_HEIGHT)
    }

    pub fn tile_count(self) -> usize {
        self.columns() as usize * self.rows() as usize
    }

    pub fn position(self, index: usize) -> TilePosition {
        let columns = self.columns() as usize;
        TilePosition {
            column: u16::try_from(index % columns).unwrap_or(u16::MAX),
            row: u16::try_from(index / columns).unwrap_or(u16::MAX),
        }
    }

    pub fn index(self, position: TilePosition) -> Option<usize> {
        let inside =
            u32::from(position.column) < self.columns() && u32::from(position.row) < self.rows();
        inside.then(|| {
            usize::from(position.row) * self.columns() as usize + usize::from(position.column)
        })
    }

    pub fn rect(self, index: usize) -> Rect {
        let position = self.position(index);
        let x = u32::from(position.column) * TILE_WIDTH;
        let y = u32::from(position.row) * TILE_HEIGHT;
        Rect {
            x,
            y,
            width: TILE_WIDTH.min(self.width - x),
            height: TILE_HEIGHT.min(self.height - y),
        }
    }
}
