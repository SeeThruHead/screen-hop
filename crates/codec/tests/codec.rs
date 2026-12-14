#![allow(clippy::unwrap_used, clippy::expect_used)]

use hop_codec::{CodecError, Frame, Picture, TILE_HEIGHT, TILE_WIDTH, Tile, TileEncoding, encode};
use proptest::prelude::*;

#[derive(Debug, Clone)]
enum Edit {
    Fill {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        colour: [u8; 4],
    },
    Noise {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        seed: u32,
    },
    ShiftTiles {
        columns: i32,
        rows: i32,
    },
}

fn noise(x: u32, y: u32, seed: u32) -> [u8; 4] {
    let mixed = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed)
        .wrapping_mul(0xC2B2_AE3D);
    mixed.to_le_bytes()
}

fn inside(px: u32, py: u32, x: u32, y: u32, width: u32, height: u32) -> bool {
    px >= x && py >= y && px < x + width && py < y + height
}

fn pixel_at(frame: &Frame, x: i64, y: i64) -> Option<[u8; 4]> {
    let inside = x >= 0 && y >= 0 && x < i64::from(frame.width()) && y < i64::from(frame.height());
    inside.then(|| {
        let offset = (y as usize * frame.width() as usize + x as usize) * 4;
        <[u8; 4]>::try_from(&frame.pixels()[offset..offset + 4]).unwrap()
    })
}

fn apply(previous: &Frame, edits: &[Edit]) -> Frame {
    let (width, height) = (previous.width(), previous.height());
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            edits.iter().fold(
                pixel_at(previous, i64::from(x), i64::from(y)).unwrap(),
                |colour, edit| match *edit {
                    Edit::Fill {
                        x: ex,
                        y: ey,
                        width: ew,
                        height: eh,
                        colour: fill,
                    } if inside(x, y, ex, ey, ew, eh) => fill,
                    Edit::Noise {
                        x: ex,
                        y: ey,
                        width: ew,
                        height: eh,
                        seed,
                    } if inside(x, y, ex, ey, ew, eh) => noise(x, y, seed),
                    Edit::ShiftTiles { columns, rows } => pixel_at(
                        previous,
                        i64::from(x) - i64::from(columns) * i64::from(TILE_WIDTH),
                        i64::from(y) - i64::from(rows) * i64::from(TILE_HEIGHT),
                    )
                    .unwrap_or(colour),
                    _ => colour,
                },
            )
        })
        .collect();
    Frame::new(width, height, pixels).unwrap()
}

fn base_frame(width: u32, height: u32, seed: u32) -> Frame {
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| match (y / 16 + seed) % 3 {
            0 => [30, 30, 30, 255],
            1 => noise(x, y, seed),
            _ => [(x % 256) as u8, (y % 256) as u8, 0, 255],
        })
        .collect();
    Frame::new(width, height, pixels).unwrap()
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0u32..400, 0u32..300, 1u32..300, 1u32..200, any::<[u8; 4]>()).prop_map(
            |(x, y, width, height, colour)| Edit::Fill {
                x,
                y,
                width,
                height,
                colour
            }
        ),
        (0u32..400, 0u32..300, 1u32..80, 1u32..40, any::<u32>()).prop_map(
            |(x, y, width, height, seed)| Edit::Noise {
                x,
                y,
                width,
                height,
                seed
            }
        ),
        (-2i32..3, -2i32..3).prop_map(|(columns, rows)| Edit::ShiftTiles { columns, rows }),
    ]
}

fn decoded(previous: Option<&Frame>, next: &Frame) -> Frame {
    let tiles = encode(previous, next);
    let base = previous.map(Picture::from_frame);
    Picture::decode(base.as_ref(), next.width(), next.height(), &tiles)
        .unwrap()
        .to_frame()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_delta_decodes_to_the_next_frame_byte_for_byte(
        width in 1u32..420,
        height in 1u32..260,
        seed in any::<u32>(),
        edits in proptest::collection::vec(edit(), 0..6),
    ) {
        let previous = base_frame(width, height, seed);
        let next = apply(&previous, &edits);
        prop_assert_eq!(decoded(Some(&previous), &next), next);
    }

    #[test]
    fn a_first_frame_decodes_without_any_history(
        width in 1u32..420,
        height in 1u32..260,
        seed in any::<u32>(),
    ) {
        let frame = base_frame(width, height, seed);
        prop_assert_eq!(decoded(None, &frame), frame);
    }

    #[test]
    fn an_unchanged_screen_encodes_to_no_tiles(
        width in 1u32..420,
        height in 1u32..260,
        seed in any::<u32>(),
    ) {
        let frame = base_frame(width, height, seed);
        prop_assert!(encode(Some(&frame), &frame).is_empty());
    }

    #[test]
    fn a_resized_screen_is_sent_whole(
        seed in any::<u32>(),
        width in 1u32..300,
        height in 1u32..200,
    ) {
        let small = base_frame(width, height, seed);
        let large = base_frame(width + 7, height + 3, seed ^ 1);
        prop_assert_eq!(decoded(Some(&small), &large), large);
    }

    #[test]
    fn frames_round_trip_through_postcard(
        width in 1u32..300,
        height in 1u32..200,
        seed in any::<u32>(),
        edits in proptest::collection::vec(edit(), 0..4),
    ) {
        let previous = base_frame(width, height, seed);
        let tiles = encode(Some(&previous), &apply(&previous, &edits));
        let bytes = postcard::to_stdvec(&tiles).unwrap();
        prop_assert_eq!(postcard::from_bytes::<Vec<Tile>>(&bytes).unwrap(), tiles);
    }
}

#[test]
fn a_scroll_by_whole_tiles_is_sent_as_copies() {
    let previous = base_frame(512, 256, 1);
    let next = apply(
        &previous,
        &[Edit::ShiftTiles {
            columns: 0,
            rows: -1,
        }],
    );
    let tiles = encode(Some(&previous), &next);
    let copies = tiles
        .iter()
        .filter(|tile| matches!(tile.encoding, TileEncoding::CopyFrom { .. }))
        .count();
    assert!(copies >= 4, "expected moved tiles as copies, got {tiles:?}");
    assert_eq!(decoded(Some(&previous), &next), next);
}

#[test]
fn a_flat_tile_is_one_colour() {
    let frame = Frame::new(128, 64, [9, 8, 7, 255].repeat(128 * 64)).unwrap();
    assert_eq!(
        encode(None, &frame),
        vec![Tile {
            column: 0,
            row: 0,
            encoding: TileEncoding::Solid([9, 8, 7, 255])
        }]
    );
}

#[test]
fn a_padded_capture_buffer_is_repacked() {
    let rows: Vec<u8> = (0..3u8)
        .flat_map(|row| [row, row, row, row, row, row, row, row, 0xEE, 0xEE])
        .collect();
    let frame = Frame::from_strided(2, 3, 10, &rows).unwrap();
    assert_eq!(
        frame.pixels(),
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2
        ]
    );
}

#[test]
fn a_viewer_without_history_refuses_a_partial_frame() {
    let frame = base_frame(300, 100, 3);
    let tiles: Vec<Tile> = encode(None, &frame).into_iter().skip(1).collect();
    assert!(matches!(
        Picture::decode(None, 300, 100, &tiles),
        Err(CodecError::Missing { missing: 1 })
    ));
}

#[test]
fn a_tile_outside_the_frame_or_sent_twice_is_refused() {
    let solid = |column, row| Tile {
        column,
        row,
        encoding: TileEncoding::Solid([0; 4]),
    };
    assert!(matches!(
        Picture::decode(None, 128, 64, &[solid(1, 0)]),
        Err(CodecError::OutsideFrame { .. })
    ));
    assert!(matches!(
        Picture::decode(None, 128, 64, &[solid(0, 0), solid(0, 0)]),
        Err(CodecError::Duplicate { .. })
    ));
    assert!(matches!(
        Picture::decode(
            None,
            128,
            64,
            &[Tile {
                column: 0,
                row: 0,
                encoding: TileEncoding::Raw(vec![0; 3])
            }]
        ),
        Err(CodecError::BadTileLength { .. })
    ));
}

#[test]
fn only_tiles_that_changed_are_handed_to_a_viewer() {
    let previous = base_frame(512, 256, 5);
    let next = apply(
        &previous,
        &[Edit::Fill {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            colour: [1, 2, 3, 4],
        }],
    );
    let first = Picture::from_frame(&previous);
    let second = Picture::decode(Some(&first), 512, 256, &encode(Some(&previous), &next)).unwrap();
    let changed = second.changed_since(Some(&first));
    assert_eq!(changed.len(), 1);
    assert_eq!((changed[0].rect.x, changed[0].rect.y), (0, 0));
    assert_eq!(second.changed_since(None).len(), 16);
}

#[test]
fn tile_wire_bytes_never_change() {
    let tiles = vec![
        Tile {
            column: 1,
            row: 2,
            encoding: TileEncoding::Solid([1, 2, 3, 4]),
        },
        Tile {
            column: 300,
            row: 0,
            encoding: TileEncoding::Raw(vec![9, 9]),
        },
        Tile {
            column: 0,
            row: 0,
            encoding: TileEncoding::Lz4(vec![7]),
        },
        Tile {
            column: 3,
            row: 4,
            encoding: TileEncoding::CopyFrom { column: 5, row: 6 },
        },
    ];
    let golden: Vec<u8> = vec![
        4, 1, 2, 0, 1, 2, 3, 4, 172, 2, 0, 1, 2, 9, 9, 0, 0, 2, 1, 7, 3, 4, 3, 5, 6,
    ];
    assert_eq!(postcard::to_stdvec(&tiles).unwrap(), golden);
    assert_eq!(postcard::from_bytes::<Vec<Tile>>(&golden).unwrap(), tiles);
}

#[test]
fn impossible_sizes_and_strides_are_refused() {
    assert!(matches!(
        Frame::from_strided(0, 1, 0, &[]),
        Err(CodecError::BadSize { .. })
    ));
    assert!(matches!(
        Frame::from_strided(2, 1, 4, &[0; 8]),
        Err(CodecError::WrongLength { .. })
    ));
    assert!(matches!(
        Frame::new(16_385, 1, vec![0; 16_385 * 4]),
        Err(CodecError::BadSize { .. })
    ));
    assert!(matches!(
        Picture::decode(None, u32::MAX, u32::MAX, &[]),
        Err(CodecError::BadSize { .. })
    ));
}
