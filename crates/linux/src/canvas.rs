use hop::frames::wire::TileBatch;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub canvas: Size,
    pub view: Size,
    pub offset_x: i64,
    pub offset_y: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Layout {
    pub fn centered(canvas: Size, view: Size) -> Layout {
        Layout::following(
            canvas,
            view,
            (f64::from(view.width) / 2.0, f64::from(view.height) / 2.0),
        )
    }

    pub fn following(canvas: Size, view: Size, pointer: (f64, f64)) -> Layout {
        Layout {
            canvas,
            view,
            offset_x: axis_offset(canvas.width, view.width, pointer.0),
            offset_y: axis_offset(canvas.height, view.height, pointer.1),
        }
    }

    pub fn to_canvas(&self, view_x: f64, view_y: f64) -> (i32, i32) {
        (
            canvas_axis(view_x, self.offset_x, self.canvas.width),
            canvas_axis(view_y, self.offset_y, self.canvas.height),
        )
    }

    pub fn to_view(&self, rect: Rect) -> Option<ViewRect> {
        let left = (i64::from(rect.x) - self.offset_x).max(0);
        let top = (i64::from(rect.y) - self.offset_y).max(0);
        let right = (i64::from(rect.x) + i64::from(rect.width) - self.offset_x)
            .min(i64::from(self.view.width));
        let bottom = (i64::from(rect.y) + i64::from(rect.height) - self.offset_y)
            .min(i64::from(self.view.height));
        let visible = right > left && bottom > top;
        visible.then(|| ViewRect {
            x: u32::try_from(left).unwrap_or(0),
            y: u32::try_from(top).unwrap_or(0),
            width: u32::try_from(right - left).unwrap_or(0),
            height: u32::try_from(bottom - top).unwrap_or(0),
        })
    }

    pub fn whole_view(&self) -> ViewRect {
        ViewRect {
            x: 0,
            y: 0,
            width: self.view.width,
            height: self.view.height,
        }
    }

    pub fn view_row(&self, canvas: &Canvas, view: RowSpan) -> Vec<u8> {
        let canvas_y = i64::from(view.y) + self.offset_y;
        let row_inside = canvas_y >= 0 && canvas_y < i64::from(canvas.size().height);
        let left = i64::from(view.from_x) + self.offset_x;
        let right = i64::from(view.to_x) + self.offset_x;
        let inside_left = left.clamp(0, i64::from(canvas.size().width));
        let inside_right = right.clamp(0, i64::from(canvas.size().width));
        let blank =
            |pixels: i64| vec![0u8; usize::try_from(pixels.max(0)).unwrap_or(0) * BYTES_PER_PIXEL];
        match row_inside && inside_right > inside_left {
            false => blank(right - left),
            true => [
                blank(inside_left - left),
                canvas
                    .row_span(RowSpan {
                        y: u32::try_from(canvas_y).unwrap_or(0),
                        from_x: u32::try_from(inside_left).unwrap_or(0),
                        to_x: u32::try_from(inside_right).unwrap_or(0),
                    })
                    .to_vec(),
                blank(right - inside_right),
            ]
            .concat(),
        }
    }
}

fn axis_offset(canvas: u32, view: u32, pointer: f64) -> i64 {
    match canvas <= view {
        true => -(i64::from(view - canvas) / 2),
        false => {
            let share = (pointer / f64::from(view.max(1))).clamp(0.0, 1.0);
            (f64::from(canvas - view) * share).round() as i64
        }
    }
}

fn canvas_axis(view: f64, offset: i64, canvas: u32) -> i32 {
    let position = view.floor() as i64 + offset;
    let last = i64::from(canvas.saturating_sub(1));
    i32::try_from(position.clamp(0, last)).unwrap_or(0)
}
