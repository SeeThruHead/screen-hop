use crate::frames::wire::TileBatch;
use hop_codec::{BYTES_PER_PIXEL, ChangedTile, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn new(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    pub fn byte_len(self) -> usize {
        self.width as usize * self.height as usize * BYTES_PER_PIXEL
    }

    pub fn whole(self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSpan {
    pub y: u32,
    pub from_x: u32,
    pub to_x: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CanvasError {
    #[error("tile at {x},{y} of {width}x{height} lies outside the {canvas_width}x{canvas_height} picture", x = .0.x, y = .0.y, width = .0.width, height = .0.height, canvas_width = .1.width, canvas_height = .1.height)]
    OutOfBounds(Rect, Size),
    #[error("tile at {x},{y} carries {0} bytes, not width * height * 4", x = .1.x, y = .1.y)]
    WrongLength(usize, Rect),
    #[error("a {width}x{height} batch changes the picture size without being full", width = .0.width, height = .0.height)]
    ResizedWithoutFull(Size),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Canvas {
    size: Size,
    pixels: Vec<u8>,
}

impl Canvas {
    pub fn blank(size: Size) -> Canvas {
        Canvas {
            size,
            pixels: vec![0; size.byte_len()],
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn row_span(&self, span: RowSpan) -> &[u8] {
        let row = span.y as usize * self.size.width as usize * BYTES_PER_PIXEL;
        let start = row + span.from_x as usize * BYTES_PER_PIXEL;
        let end = row + span.to_x as usize * BYTES_PER_PIXEL;
        self.pixels.get(start..end).unwrap_or_default()
    }

    pub fn apply(self, batch: &TileBatch) -> Result<Canvas, CanvasError> {
        let size = Size::new(batch.width, batch.height);
        let resized = size != self.size;
        if resized && !batch.full {
            return Err(CanvasError::ResizedWithoutFull(size));
        }
        let base = match batch.full {
            true => Canvas::blank(size),
            false => self,
        };
        batch.tiles.iter().try_fold(base, Canvas::paint)
    }

    fn paint(self, tile: &ChangedTile) -> Result<Canvas, CanvasError> {
        let rect = tile.rect;
        let inside = rect
            .x
            .checked_add(rect.width)
            .is_some_and(|right| right <= self.size.width)
            && rect
                .y
                .checked_add(rect.height)
                .is_some_and(|bottom| bottom <= self.size.height);
        if !inside {
            return Err(CanvasError::OutOfBounds(rect, self.size));
        }
        if tile.bytes.len() != rect.byte_len() {
            return Err(CanvasError::WrongLength(tile.bytes.len(), rect));
        }
        Ok(self.with_rows_copied(rect, &tile.bytes))
    }

    fn with_rows_copied(mut self, rect: Rect, bytes: &[u8]) -> Canvas {
        let row_bytes = rect.width as usize * BYTES_PER_PIXEL;
        let stride = self.size.width as usize * BYTES_PER_PIXEL;
        let left = rect.x as usize * BYTES_PER_PIXEL;
        bytes
            .chunks_exact(row_bytes.max(1))
            .zip(rect.y as usize..)
            .for_each(|(source, y)| {
                let start = y * stride + left;
                self.pixels[start..start + row_bytes].copy_from_slice(source);
            });
        self
    }
}

pub fn damage_of(batch: &TileBatch) -> Vec<Rect> {
    match batch.full {
        true => vec![Size::new(batch.width, batch.height).whole()],
        false => batch.tiles.iter().map(|tile| tile.rect).collect(),
    }
}
