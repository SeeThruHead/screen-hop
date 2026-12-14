use crate::frames::canvas::Size;

pub const CELL_WIDTH: u32 = 8;
pub const CELL_HEIGHT: u32 = 16;
pub const SCROLL_PERIOD: u32 = 8;

pub fn pixel(x: u32, y: u32) -> [u8; 4] {
    let cell = scramble(x / CELL_WIDTH, y / CELL_HEIGHT);
    let column = x % CELL_WIDTH;
    let row = y % CELL_HEIGHT;
    let stroke = row > 2 && row < 13 && column < 6 && (cell >> ((row - 3) * 6 + column)) & 1 == 1;
    let band = (y / (CELL_HEIGHT * 4)) % 6;
    let paper = [
        [250, 250, 250],
        [235, 244, 255],
        [255, 246, 230],
        [30, 30, 36],
        [240, 255, 240],
        [255, 236, 244],
    ][band as usize];
    let ink = match band {
        3 => [235, 235, 235],
        _ => [
            scramble_channel(cell, 0),
            scramble_channel(cell, 8),
            scramble_channel(cell, 16),
        ],
    };
    let [blue, green, red] = match stroke {
        true => ink,
        false => paper,
    };
    [blue, green, red, 255]
}

pub fn pixels(size: Size) -> Vec<u8> {
    scrolled(size, 0)
}

pub fn scrolled(size: Size, step: u32) -> Vec<u8> {
    let shift = (step % SCROLL_PERIOD) * CELL_HEIGHT;
    (0..size.height)
        .flat_map(|y| (0..size.width).flat_map(move |x| pixel(x, y + shift)))
        .collect()
}

pub fn row(width: u32, y: u32, step: u32) -> Vec<u8> {
    let shift = (step % SCROLL_PERIOD) * CELL_HEIGHT;
    (0..width).flat_map(|x| pixel(x, y + shift)).collect()
}

fn scramble(x: u32, y: u32) -> u64 {
    let seed = (u64::from(x) << 32 | u64::from(y)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mixed = (seed ^ (seed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed ^ (mixed >> 32)
}

fn scramble_channel(cell: u64, shift: u32) -> u8 {
    u8::try_from((cell >> (40 + shift / 2)) & 0x7F).unwrap_or(0)
}
