#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("a {width}x{height} frame is not a size this codec carries")]
    BadSize { width: u32, height: u32 },
    #[error("expected {expected} bytes of pixels, got {got}")]
    WrongLength { expected: usize, got: usize },
    #[error("tile {column},{row} is outside the frame")]
    OutsideFrame { column: u16, row: u16 },
    #[error("tile {column},{row} arrived twice in one frame")]
    Duplicate { column: u16, row: u16 },
    #[error("tile {column},{row} has the wrong number of bytes")]
    BadTileLength { column: u16, row: u16 },
    #[error("tile {column},{row} copies from a tile the viewer does not have")]
    NoSource { column: u16, row: u16 },
    #[error("tile {column},{row} does not decompress: {reason}")]
    Lz4 {
        column: u16,
        row: u16,
        reason: String,
    },
    #[error("{missing} tiles have never been sent")]
    Missing { missing: usize },
}
