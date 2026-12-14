pub const LOGICAL_SIDE: u32 = 40;
pub const LOGICAL_MARGIN: u32 = 16;

const DISC_ALPHA: f64 = 0.6;
const DISC_SHADE: f64 = 0.12;
const CHEVRON: [(f64, f64); 3] = [(0.58, 0.28), (0.38, 0.5), (0.58, 0.72)];
const STROKE: f64 = 0.06;

pub fn pixels(side: u32) -> Vec<u8> {
    let size = f64::from(side.max(1));
    (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let point = ((f64::from(x) + 0.5) / size, (f64::from(y) + 0.5) / size);
            premultiplied(point, size)
        })
        .collect()
}

fn premultiplied(point: (f64, f64), size: f64) -> [u8; 4] {
    let edge = 0.5 - distance(point, (0.5, 0.5));
    let disc = (edge * size + 0.5).clamp(0.0, 1.0) * DISC_ALPHA;
    let stroke = chevron_distance(point);
    let mark = ((STROKE - stroke) * size + 0.5).clamp(0.0, 1.0);
    let alpha = disc + mark * (1.0 - disc);
    let light = DISC_SHADE * disc * (1.0 - mark) + mark;
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(light), byte(light), byte(light), byte(alpha)]
}

fn chevron_distance(point: (f64, f64)) -> f64 {
    CHEVRON
        .windows(2)
        .map(|segment| segment_distance(point, segment[0], segment[1]))
        .fold(f64::INFINITY, f64::min)
}

fn segment_distance(point: (f64, f64), from: (f64, f64), to: (f64, f64)) -> f64 {
    let along = (to.0 - from.0, to.1 - from.1);
    let length = along.0 * along.0 + along.1 * along.1;
    let share =
        (((point.0 - from.0) * along.0 + (point.1 - from.1) * along.1) / length).clamp(0.0, 1.0);
    distance(point, (from.0 + along.0 * share, from.1 + along.1 * share))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}
