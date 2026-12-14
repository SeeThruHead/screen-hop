#![allow(clippy::unwrap_used, clippy::expect_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use hop_codec::{Frame, Picture, Tile, encode};

const WIDTH: u32 = 5120;
const HEIGHT: u32 = 2880;

fn hash(x: u32, y: u32, seed: u32) -> u32 {
    (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed).wrapping_mul(0xC2B2_AE3D)
}

fn desktop_pixel(x: u32, y: u32, seed: u32) -> [u8; 4] {
    let in_window = (400..4700).contains(&x) && (200..2600).contains(&y);
    let text_line = (y % 40) < 22 && (x % 900) < 820;
    let glyph = hash(x / 3, y / 3, seed).is_multiple_of(5);
    match (in_window, text_line && glyph) {
        (false, _) => [96, 64, 40, 255],
        (true, true) => [24, 24, 24, 255],
        (true, false) => [250, 250, 250, 255],
    }
}

fn frame(pixel: impl Fn(u32, u32) -> [u8; 4] + Sync) -> Frame {
    let pixels: Vec<u8> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    Frame::new(WIDTH, HEIGHT, pixels).unwrap()
}

struct Scenario {
    name: &'static str,
    previous: Option<Frame>,
    next: Frame,
}

fn scenarios() -> Vec<Scenario> {
    let desktop = frame(|x, y| desktop_pixel(x, y, 1));
    let typed = frame(
        |x, y| match (1000..1024).contains(&x) && (800..830).contains(&y) {
            true => [24, 24, 24, 255],
            false => desktop_pixel(x, y, 1),
        },
    );
    let scrolled = frame(
        |x, y| match (400..4700).contains(&x) && (200..2600).contains(&y) {
            true => desktop_pixel(x, y + 37, 1),
            false => desktop_pixel(x, y, 1),
        },
    );
    let video = frame(
        |x, y| match (1000..2280).contains(&x) && (600..1320).contains(&y) {
            true => hash(x, y, 9).to_le_bytes(),
            false => desktop_pixel(x, y, 1),
        },
    );
    vec![
        Scenario {
            name: "first frame",
            previous: None,
            next: desktop.clone(),
        },
        Scenario {
            name: "static",
            previous: Some(desktop.clone()),
            next: desktop.clone(),
        },
        Scenario {
            name: "typing",
            previous: Some(desktop.clone()),
            next: typed,
        },
        Scenario {
            name: "scroll 37px",
            previous: Some(desktop.clone()),
            next: scrolled,
        },
        Scenario {
            name: "720p video",
            previous: Some(desktop),
            next: video,
        },
    ]
}

fn wire_bytes(tiles: &[Tile]) -> usize {
    postcard::to_stdvec(tiles)
        .map(|bytes| bytes.len())
        .unwrap_or(0)
}

fn codec(criterion: &mut Criterion) {
    let group_name = format!("{WIDTH}x{HEIGHT}");
    let all = scenarios();
    all.iter().for_each(|scenario| {
        let tiles = encode(scenario.previous.as_ref(), &scenario.next);
        eprintln!(
            "{group_name} {}: {} tiles, {} wire bytes",
            scenario.name,
            tiles.len(),
            wire_bytes(&tiles)
        );
    });
    let mut group = criterion.benchmark_group(group_name);
    group.sample_size(20);
    all.iter().for_each(|scenario| {
        group.bench_function(format!("encode {}", scenario.name), |bencher| {
            bencher.iter(|| encode(scenario.previous.as_ref(), &scenario.next));
        });
        let tiles = encode(scenario.previous.as_ref(), &scenario.next);
        let base = scenario.previous.as_ref().map(Picture::from_frame);
        group.bench_function(format!("decode {}", scenario.name), |bencher| {
            bencher.iter(|| Picture::decode(base.as_ref(), WIDTH, HEIGHT, &tiles).unwrap());
        });
    });
    group.finish();
}

criterion_group!(benches, codec);
criterion_main!(benches);
