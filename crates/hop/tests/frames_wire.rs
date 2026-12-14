#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use hop::frames::wire::{
    CapturedFrame, ClientMessage, DaemonMessage, LinkState, LocalInput, RoleRequest, TileBatch,
    WireError, body_length, length_prefix,
};
use hop_codec::{ChangedTile, Rect};
use hop_proto::InputKind;
use proptest::prelude::*;

#[test]
fn a_viewer_hello_has_the_documented_bytes() {
    let hello = ClientMessage::Hello {
        version: 1,
        role: RoleRequest::Viewer {
            peer: "work-mac".to_owned(),
        },
    };
    let golden = [&[0x01, 1, 0, 2, 8][..], b"work-mac"].concat();
    assert_eq!(hello.encode(), golden);
    assert_eq!(ClientMessage::decode(&golden).unwrap(), hello);
}

#[test]
fn a_capture_frame_has_the_documented_bytes() {
    let frame = ClientMessage::Frame(CapturedFrame {
        seq: 2,
        age_micros: 3,
        echoes_marker: Some(4),
        width: 1,
        height: 1,
        stride: 4,
        pixels: vec![10, 20, 30, 255],
    });
    let golden: Vec<u8> = [
        &[0x10][..],
        &2u64.to_le_bytes(),
        &3u64.to_le_bytes(),
        &4u64.to_le_bytes(),
        &1u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &4u32.to_le_bytes(),
        &[10, 20, 30, 255],
    ]
    .concat();
    assert_eq!(frame.encode(), golden);
    assert_eq!(ClientMessage::decode(&golden).unwrap(), frame);
}

#[test]
fn input_has_the_documented_bytes_in_both_directions() {
    let input = LocalInput {
        marker: Some(9),
        kind: InputKind::Key {
            code: 0x41,
            down: true,
            modifiers: 2,
        },
    };
    let golden: Vec<u8> = [
        &[0x30][..],
        &9u64.to_le_bytes(),
        &[4],
        &0x41u32.to_le_bytes(),
        &[1],
        &2u32.to_le_bytes(),
    ]
    .concat();
    assert_eq!(ClientMessage::Input(input).encode(), golden);
    assert_eq!(DaemonMessage::Input(input).encode(), golden);
    assert_eq!(
        ClientMessage::decode(&golden).unwrap(),
        ClientMessage::Input(input)
    );
}

#[test]
fn a_tile_batch_has_the_documented_bytes() {
    let batch = DaemonMessage::Tiles(TileBatch {
        seq: 7,
        echoes_marker: None,
        received_age_micros: 5,
        width: 2,
        height: 1,
        full: true,
        tiles: vec![ChangedTile {
            rect: Rect {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            bytes: Arc::from(&[1u8, 2, 3, 4][..]),
        }],
    });
    let golden: Vec<u8> = [
        &[0xA0][..],
        &7u64.to_le_bytes(),
        &0u64.to_le_bytes(),
        &5u64.to_le_bytes(),
        &2u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &[1],
        &1u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &0u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &[1, 2, 3, 4],
    ]
    .concat();
    assert_eq!(batch.encode(), golden);
    let DaemonMessage::Tiles(decoded) = DaemonMessage::decode(&golden).unwrap() else {
        panic!("not tiles");
    };
    assert_eq!(decoded.seq, 7);
    assert_eq!(decoded.echoes_marker, None);
    assert_eq!(decoded.tiles[0].rect.x, 1);
    assert_eq!(&decoded.tiles[0].bytes[..], &[1, 2, 3, 4]);
}

#[test]
fn welcome_link_and_refusal_have_the_documented_bytes() {
    let welcome = DaemonMessage::Welcome {
        version: 1,
        tile_width: 128,
        tile_height: 64,
    };
    assert_eq!(welcome.encode(), vec![0x81, 1, 0, 128, 0, 64, 0]);
    let link = DaemonMessage::Link(LinkState {
        up: true,
        pixels: true,
        input: false,
    });
    assert_eq!(link.encode(), vec![0x90, 1, 1, 0]);
    let refused = DaemonMessage::Refused {
        reason: "no".to_owned(),
    };
    assert_eq!(refused.encode(), vec![0x8F, b'n', b'o']);
}

#[test]
fn the_envelope_is_a_little_endian_length() {
    assert_eq!(length_prefix(&[0; 300]), [44, 1, 0, 0]);
    assert_eq!(body_length([44, 1, 0, 0]), Ok(300));
    assert!(matches!(
        body_length(u32::MAX.to_le_bytes()),
        Err(WireError::TooLarge(_))
    ));
}

#[test]
fn malformed_messages_are_refused_not_misread() {
    assert_eq!(ClientMessage::decode(&[]), Err(WireError::Truncated));
    assert_eq!(
        ClientMessage::decode(&[0x55]),
        Err(WireError::UnknownType(0x55))
    );
    assert_eq!(
        ClientMessage::decode(&[0x01, 1, 0, 3, 0]),
        Err(WireError::UnknownRole(3))
    );
    assert!(DaemonMessage::decode(&[0xA0, 0, 0]).is_err());
}

fn input_kind() -> impl Strategy<Value = InputKind> {
    prop_oneof![
        (any::<i32>(), any::<i32>()).prop_map(|(x, y)| InputKind::Move { x, y }),
        (any::<u8>(), any::<bool>()).prop_map(|(button, down)| InputKind::Button { button, down }),
        (any::<i32>(), any::<i32>()).prop_map(|(dx, dy)| InputKind::Scroll { dx, dy }),
        (any::<u32>(), any::<bool>(), any::<u32>()).prop_map(|(code, down, modifiers)| {
            InputKind::Key {
                code,
                down,
                modifiers,
            }
        }),
    ]
}

proptest! {
    #[test]
    fn input_round_trips(marker in proptest::option::of(1u64..), kind in input_kind()) {
        let input = ClientMessage::Input(LocalInput { marker, kind });
        prop_assert_eq!(ClientMessage::decode(&input.encode()).unwrap(), input);
    }

    #[test]
    fn decoding_never_panics_on_garbage(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = ClientMessage::decode(&bytes);
        let _ = DaemonMessage::decode(&bytes);
    }
}

#[test]
fn a_demand_has_the_documented_bytes() {
    assert_eq!(
        DaemonMessage::Demand { wanted: true }.encode(),
        vec![0x91, 1]
    );
    assert_eq!(
        DaemonMessage::Demand { wanted: false }.encode(),
        vec![0x91, 0]
    );
    assert!(matches!(
        DaemonMessage::decode(&[0x91, 1]).unwrap(),
        DaemonMessage::Demand { wanted: true }
    ));
}

#[test]
fn a_version_2_capture_hello_has_the_documented_bytes() {
    let hello = ClientMessage::Hello {
        version: 2,
        role: RoleRequest::Capture,
    };
    let golden = vec![0x01, 2, 0, 1, 0];
    assert_eq!(hello.encode(), golden);
    assert_eq!(ClientMessage::decode(&golden).unwrap(), hello);
}

#[test]
fn a_version_2_welcome_has_the_documented_bytes() {
    let welcome = DaemonMessage::Welcome {
        version: 2,
        tile_width: 128,
        tile_height: 64,
    };
    assert_eq!(welcome.encode(), vec![0x81, 2, 0, 128, 0, 64, 0]);
}
