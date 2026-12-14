use std::collections::HashMap;
use std::sync::Arc;

use rayon::prelude::*;

use crate::error::CodecError;
use crate::frame::{Frame, checked_grid};
use crate::grid::{BYTES_PER_PIXEL, Grid, Rect, TILE_HEIGHT, TilePosition};
use crate::tile::{Tile, TileEncoding};

pub type TileBytes = Arc<[u8]>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    grid: Grid,
    tiles: Vec<TileBytes>,
}

#[derive(Debug, Clone)]
pub struct ChangedTile {
    pub rect: Rect,
    pub bytes: TileBytes,
}

impl Picture {
    pub fn from_frame(frame: &Frame) -> Picture {
        let grid = frame.grid();
        Picture {
            grid,
            tiles: (0..grid.tile_count())
                .into_par_iter()
                .map(|index| TileBytes::from(frame.tile_bytes(grid.rect(index))))
                .collect(),
        }
    }

    pub fn decode(
        previous: Option<&Picture>,
        width: u32,
        height: u32,
        tiles: &[Tile],
    ) -> Result<Picture, CodecError> {
        let grid = checked_grid(width, height)?;
        let base = previous.filter(|previous| previous.grid == grid);
        let updates: HashMap<usize, TileBytes> = tiles
            .par_iter()
            .map(|tile| decode_tile(grid, base, tile))
            .collect::<Result<_, _>>()?;
        if updates.len() != tiles.len() {
            return Err(first_duplicate(tiles));
        }
        let merged: Vec<Option<TileBytes>> = (0..grid.tile_count())
            .map(|index| {
                updates
                    .get(&index)
                    .cloned()
                    .or_else(|| base.map(|base| Arc::clone(&base.tiles[index])))
            })
            .collect();
        let missing = merged.iter().filter(|tile| tile.is_none()).count();
        match missing {
            0 => Ok(Picture {
                grid,
                tiles: merged.into_iter().flatten().collect(),
            }),
            missing => Err(CodecError::Missing { missing }),
        }
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn to_frame(&self) -> Frame {
        let grid = self.grid;
        let rows: Vec<&[u8]> = (0..grid.height())
            .flat_map(|y| {
                (0..grid.columns()).map(move |column| {
                    let index =
                        (y / TILE_HEIGHT) as usize * grid.columns() as usize + column as usize;
                    let row_bytes = grid.rect(index).row_bytes();
                    let start = (y % TILE_HEIGHT) as usize * row_bytes;
                    &self.tiles[index][start..start + row_bytes]
                })
            })
            .collect();
        Frame::from_parts(grid, rows.concat())
    }

    pub fn changed_since(&self, earlier: Option<&Picture>) -> Vec<ChangedTile> {
        let base = earlier.filter(|earlier| earlier.grid == self.grid);
        self.tiles
            .iter()
            .enumerate()
            .filter(|(index, bytes)| {
                base.is_none_or(|base| !Arc::ptr_eq(&base.tiles[*index], bytes))
            })
            .map(|(index, bytes)| ChangedTile {
                rect: self.grid.rect(index),
                bytes: Arc::clone(bytes),
            })
            .collect()
    }
}

fn decode_tile(
    grid: Grid,
    base: Option<&Picture>,
    tile: &Tile,
) -> Result<(usize, TileBytes), CodecError> {
    let (column, row) = (tile.column, tile.row);
    let index = grid
        .index(TilePosition { column, row })
        .ok_or(CodecError::OutsideFrame { column, row })?;
    let expected = grid.rect(index).byte_len();
    let bytes: TileBytes = match &tile.encoding {
        TileEncoding::Solid(pixel) => TileBytes::from(pixel.repeat(expected / BYTES_PER_PIXEL)),
        TileEncoding::Raw(bytes) => TileBytes::from(bytes.as_slice()),
        TileEncoding::Lz4(packed) => lz4_flex::block::decompress(packed, expected)
            .map(TileBytes::from)
            .map_err(|error| CodecError::Lz4 {
                column,
                row,
                reason: error.to_string(),
            })?,
        TileEncoding::CopyFrom {
            column: source_column,
            row: source_row,
        } => base
            .and_then(|base| {
                grid.index(TilePosition {
                    column: *source_column,
                    row: *source_row,
                })
                .map(|source| Arc::clone(&base.tiles[source]))
            })
            .ok_or(CodecError::NoSource { column, row })?,
    };
    match bytes.len() == expected {
        true => Ok((index, bytes)),
        false => Err(CodecError::BadTileLength { column, row }),
    }
}

fn first_duplicate(tiles: &[Tile]) -> CodecError {
    tiles
        .iter()
        .enumerate()
        .find(|(at, tile)| {
            tiles[..*at]
                .iter()
                .any(|earlier| (earlier.column, earlier.row) == (tile.column, tile.row))
        })
        .map(|(_, tile)| CodecError::Duplicate {
            column: tile.column,
            row: tile.row,
        })
        .unwrap_or(CodecError::Missing { missing: 0 })
}
