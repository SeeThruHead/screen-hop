use hop_codec::{BYTES_PER_PIXEL, Rect};

pub use hop::frames::canvas::{Canvas, CanvasError, RowSpan, Size, damage_of};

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
