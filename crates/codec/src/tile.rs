use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub column: u16,
    pub row: u16,
    pub encoding: TileEncoding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileEncoding {
    Solid([u8; 4]),
    Raw(#[serde(with = "serde_bytes")] Vec<u8>),
    Lz4(#[serde(with = "serde_bytes")] Vec<u8>),
    CopyFrom { column: u16, row: u16 },
}

impl Tile {
    pub fn wire_bytes(&self) -> usize {
        match &self.encoding {
            TileEncoding::Solid(_) => 4,
            TileEncoding::Raw(bytes) | TileEncoding::Lz4(bytes) => bytes.len(),
            TileEncoding::CopyFrom { .. } => 4,
        }
    }
}
