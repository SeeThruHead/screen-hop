use std::collections::HashMap;

use rayon::prelude::*;
use xxhash_rust::xxh3::xxh3_64;

use crate::frame::Frame;
use crate::grid::Grid;
use crate::tile::{Tile, TileEncoding};

pub fn encode(previous: Option<&Frame>, next: &Frame) -> Vec<Tile> {
    let base = previous.filter(|previous| previous.grid() == next.grid());
    let changed = changed_tiles(base, next);
    let moves = base.filter(|_| !changed.is_empty()).map(MoveSources::index);
    changed
        .par_iter()
        .map(|&index| encode_tile(next, index, moves.as_ref()))
        .collect()
}

fn changed_tiles(base: Option<&Frame>, next: &Frame) -> Vec<usize> {
    let grid = next.grid();
    (0..grid.tile_count())
        .into_par_iter()
        .filter(|&index| base.is_none_or(|base| !base.same_tile(next, grid.rect(index))))
        .collect()
}

fn encode_tile(next: &Frame, index: usize, moves: Option<&MoveSources>) -> Tile {
    let grid = next.grid();
    let position = grid.position(index);
    let bytes = next.tile_bytes(grid.rect(index));
    let encoding = solid_colour(&bytes)
        .map(TileEncoding::Solid)
        .or_else(|| moves.and_then(|moves| moves.find(&bytes, index)))
        .unwrap_or_else(|| packed(bytes));
    Tile {
        column: position.column,
        row: position.row,
        encoding,
    }
}

fn solid_colour(bytes: &[u8]) -> Option<[u8; 4]> {
    let first = <[u8; 4]>::try_from(bytes.get(..4)?).ok()?;
    (bytes[4..] == bytes[..bytes.len() - 4]).then_some(first)
}

fn packed(bytes: Vec<u8>) -> TileEncoding {
    let compressed = lz4_flex::block::compress(&bytes);
    match compressed.len() < bytes.len() {
        true => TileEncoding::Lz4(compressed),
        false => TileEncoding::Raw(bytes),
    }
}

struct MoveSources<'a> {
    base: &'a Frame,
    by_hash: HashMap<u64, usize>,
}

impl<'a> MoveSources<'a> {
    fn index(base: &'a Frame) -> MoveSources<'a> {
        let grid = base.grid();
        let hashes: Vec<(u64, usize)> = (0..grid.tile_count())
            .into_par_iter()
            .map(|index| (xxh3_64(&base.tile_bytes(grid.rect(index))), index))
            .collect();
        MoveSources {
            base,
            by_hash: hashes.into_iter().rev().collect(),
        }
    }

    fn find(&self, bytes: &[u8], destination: usize) -> Option<TileEncoding> {
        let grid: Grid = self.base.grid();
        let source = *self.by_hash.get(&xxh3_64(bytes))?;
        let rect = grid.rect(source);
        let same = source != destination
            && rect.byte_len() == bytes.len()
            && self.base.tile_bytes(rect) == bytes;
        let position = grid.position(source);
        same.then_some(TileEncoding::CopyFrom {
            column: position.column,
            row: position.row,
        })
    }
}
