#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use hop::frames::wire::TileBatch;
use hop_codec::{ChangedTile, Rect};
use hop_linux::canvas::{Canvas, CanvasError, Layout, RowSpan, Size};
use hop_linux::host::pixels::{Order, Shape, to_bgra};
use hop_linux::viewer::DamageLog;
use proptest::prelude::*;

fn tile(rect: Rect, seed: u8) -> ChangedTile {
    let bytes: Vec<u8> = (0..rect.byte_len())
        .map(|at| (at as u8).wrapping_mul(31).wrapping_add(seed))
        .collect();
    ChangedTile {
        rect,
        bytes: Arc::from(bytes),
    }
}

fn batch(size: Size, full: bool, tiles: Vec<ChangedTile>) -> TileBatch {
    TileBatch {
        seq: 1,
        echoes_marker: None,
        received_age_micros: 0,
        width: size.width,
        height: size.height,
        full,
        tiles,
    }
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn pixel(canvas: &Canvas, x: u32, y: u32) -> &[u8] {
    canvas.row_span(RowSpan {
        y,
        from_x: x,
        to_x: x + 1,
    })
}

#[test]
fn a_full_batch_paints_every_tile_where_it_belongs() {
    let size = Size::new(6, 4);
    let left = tile(rect(0, 0, 3, 4), 1);
    let right = tile(rect(3, 0, 3, 4), 2);
    let canvas = Canvas::default()
        .apply(&batch(size, true, vec![left.clone(), right.clone()]))
        .unwrap();
    assert_eq!(canvas.size(), size);
    assert_eq!(pixel(&canvas, 0, 0), &left.bytes[0..4]);
    assert_eq!(pixel(&canvas, 4, 1), &right.bytes[(3 + 1) * 4..(3 + 2) * 4]);
}

#[test]
fn a_partial_batch_changes_only_its_tiles() {
    let size = Size::new(4, 2);
    let first = tile(rect(0, 0, 4, 2), 1);
    let patch = tile(rect(2, 1, 2, 1), 9);
    let canvas = Canvas::default()
        .apply(&batch(size, true, vec![first.clone()]))
        .unwrap()
        .apply(&batch(size, false, vec![patch.clone()]))
        .unwrap();
    assert_eq!(pixel(&canvas, 0, 0), &first.bytes[0..4]);
    assert_eq!(pixel(&canvas, 2, 1), &patch.bytes[0..4]);
    assert_eq!(pixel(&canvas, 3, 1), &patch.bytes[4..8]);
}

#[test]
fn bad_batches_are_refused() {
    let size = Size::new(4, 4);
    let outside = Canvas::default().apply(&batch(size, true, vec![tile(rect(2, 2, 4, 4), 0)]));
    assert!(matches!(outside, Err(CanvasError::OutOfBounds(..))));
    let short = ChangedTile {
        rect: rect(0, 0, 2, 2),
        bytes: Arc::from(vec![0u8; 3]),
    };
    let wrong = Canvas::default().apply(&batch(size, true, vec![short]));
    assert!(matches!(wrong, Err(CanvasError::WrongLength(..))));
    let resized = Canvas::default().apply(&batch(size, false, vec![]));
    assert!(matches!(resized, Err(CanvasError::ResizedWithoutFull(_))));
}

#[test]
fn a_smaller_picture_sits_centred_with_black_around_it() {
    let canvas = Canvas::default()
        .apply(&batch(
            Size::new(2, 2),
            true,
            vec![tile(rect(0, 0, 2, 2), 5)],
        ))
        .unwrap();
    let layout = Layout::centered(canvas.size(), Size::new(4, 4));
    let row = layout.view_row(
        &canvas,
        RowSpan {
            y: 1,
            from_x: 0,
            to_x: 4,
        },
    );
    assert_eq!(&row[0..4], &[0, 0, 0, 0]);
    assert_eq!(&row[4..12], &canvas.pixels()[0..8]);
    assert_eq!(&row[12..16], &[0, 0, 0, 0]);
    assert_eq!(layout.to_canvas(1.5, 1.5), (0, 0));
    assert_eq!(layout.to_canvas(0.0, 0.0), (0, 0));
    assert_eq!(layout.to_canvas(3.9, 3.9), (1, 1));
}

#[test]
fn damage_since_a_painted_generation_is_everything_after_it() {
    let log = DamageLog::default()
        .record(vec![rect(0, 0, 1, 1)])
        .record(vec![rect(1, 1, 1, 1)])
        .record(vec![rect(2, 2, 1, 1)]);
    assert_eq!(log.generation(), 3);
    assert_eq!(log.since(1), Some(vec![rect(1, 1, 1, 1), rect(2, 2, 1, 1)]));
    assert_eq!(log.since(3), Some(vec![]));
}

#[test]
fn damage_older_than_the_log_asks_for_a_full_repaint() {
    let log = (0..40).fold(DamageLog::default(), |log, at| {
        log.record(vec![rect(at, 0, 1, 1)])
    });
    assert_eq!(log.since(1), None);
    assert!(log.since(39).is_some());
}

#[test]
fn rgba_captures_turn_into_bgra_and_flip_when_upside_down() {
    let shape = Shape {
        width: 1,
        height: 2,
        stride: 4,
    };
    let rgba = vec![10, 20, 30, 255, 40, 50, 60, 255];
    assert_eq!(
        to_bgra(rgba.clone(), shape, Order::Rgba, false),
        vec![30, 20, 10, 255, 60, 50, 40, 255]
    );
    assert_eq!(
        to_bgra(rgba, shape, Order::Bgra, true),
        vec![40, 50, 60, 255, 10, 20, 30, 255]
    );
}

proptest! {
    #[test]
    fn the_pointer_always_maps_inside_the_picture(
        canvas_width in 1u32..6000, canvas_height in 1u32..4000,
        view_width in 1u32..6000, view_height in 1u32..4000,
        x in -100.0f64..7000.0, y in -100.0f64..5000.0,
    ) {
        let layout = Layout::following(
            Size::new(canvas_width, canvas_height),
            Size::new(view_width, view_height),
            (x, y),
        );
        let (cx, cy) = layout.to_canvas(x, y);
        prop_assert!(cx >= 0 && (cx as u32) < canvas_width);
        prop_assert!(cy >= 0 && (cy as u32) < canvas_height);
    }

    #[test]
    fn one_to_one_when_the_picture_fits_the_view_exactly(
        width in 1u32..4000, height in 1u32..3000, x in 0u32..4000, y in 0u32..3000,
    ) {
        let size = Size::new(width, height);
        let layout = Layout::centered(size, size);
        let (x, y) = (x % width, y % height);
        prop_assert_eq!(layout.to_canvas(f64::from(x) + 0.5, f64::from(y) + 0.5), (x as i32, y as i32));
        prop_assert_eq!(layout.to_view(rect(x, y, 1, 1)).map(|r| (r.x, r.y)), Some((x, y)));
    }
}
