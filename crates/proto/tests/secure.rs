#![allow(clippy::unwrap_used, clippy::expect_used)]

use futures::{SinkExt, StreamExt};
use hop_policy::{Channel, ChannelSet, MachineName, Offer};
use hop_proto::{
    Flow, Hello, Identity, InputEvent, InputKind, Message, MonoMicros, PROTOCOL_VERSION,
    PixelFrame, Presence, Role, Steer, SteerAction, SteerDone, SteerOutcome, Tile, TileEncoding,
    ViewerWatching, decode, encode, secure,
};
use hop_wakeup::{UnixMillis, WakeId, WakeText, Wakeup};
use proptest::prelude::*;

fn hello() -> Message {
    Message::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        name: MachineName::parse("sthdev").unwrap(),
        offer: Offer {
            send: ChannelSet::all(),
            receive: [Channel::Pixels].into_iter().collect(),
        },
        candidates: vec!["192.168.0.10:49380".to_owned()],
    })
}

fn big_frame(bytes: usize) -> Message {
    Message::PixelFrame(PixelFrame {
        seq: 9,
        captured_at: MonoMicros(1),
        encoded_at: MonoMicros(2),
        echoes_marker: Some(77),
        width: 5120,
        height: 2880,
        tiles: vec![Tile {
            column: 3,
            row: 4,
            encoding: TileEncoding::Raw((0..bytes).map(|i| (i % 251) as u8).collect()),
        }],
    })
}

async fn connected_pair() -> (hop_proto::Session, hop_proto::Session, Identity, Identity) {
    let a = Identity::generate().unwrap();
    let b = Identity::generate().unwrap();
    let (left, right) = tokio::io::duplex(1 << 16);
    let a_key = Identity::from_parts(*a.private_bytes(), a.public());
    let b_key = Identity::from_parts(*b.private_bytes(), b.public());
    let (left, right) = tokio::join!(
        secure(left, &a_key, Role::Initiator),
        secure(right, &b_key, Role::Responder)
    );
    (left.unwrap(), right.unwrap(), a, b)
}

#[tokio::test]
async fn both_ends_learn_each_others_pinned_key() {
    let (left, right, a, b) = connected_pair().await;
    assert_eq!(left.remote, b.public());
    assert_eq!(right.remote, a.public());
    assert_eq!(left.handshake_hash, right.handshake_hash);
}

#[tokio::test]
async fn messages_cross_in_order_including_ones_larger_than_a_noise_record() {
    let (mut left, mut right, _, _) = connected_pair().await;
    let sent = vec![hello(), big_frame(3 * 65535 + 17), Message::Bye];
    let sender = async {
        futures::stream::iter(sent.clone().into_iter().map(Ok))
            .forward(&mut left.outgoing)
            .await
            .unwrap();
    };
    let receiver = async { (&mut right.incoming).take(3).collect::<Vec<_>>().await };
    let ((), received) = tokio::join!(sender, receiver);
    let received: Vec<Message> = received.into_iter().map(Result::unwrap).collect();
    assert_eq!(received, sent);
}

#[tokio::test]
async fn a_closed_connection_ends_the_stream_cleanly() {
    let (left, mut right, _, _) = connected_pair().await;
    drop(left);
    assert!(right.incoming.next().await.is_none());
}

#[tokio::test]
async fn replies_flow_back_on_the_same_session() {
    let (mut left, mut right, _, _) = connected_pair().await;
    left.outgoing.send(Message::Bye).await.unwrap();
    assert_eq!(right.incoming.next().await.unwrap().unwrap(), Message::Bye);
    right.outgoing.send(hello()).await.unwrap();
    assert_eq!(left.incoming.next().await.unwrap().unwrap(), hello());
}

#[test]
fn every_message_says_which_channel_carries_it() {
    let wakeup = Wakeup {
        id: WakeId::random(),
        text: WakeText::parse("hi").unwrap(),
        created_at: UnixMillis(1),
    };
    assert_eq!(
        Message::Wakeup(wakeup).flow(),
        Flow::Forward(Channel::Wakeup)
    );
    assert_eq!(big_frame(1).flow(), Flow::Forward(Channel::Pixels));
    assert_eq!(hello().flow(), Flow::Control);
}

#[test]
fn wire_bytes_of_a_bye_never_change() {
    assert_eq!(encode(&Message::Bye).unwrap(), vec![7]);
    assert_eq!(decode(&[7]).unwrap(), Message::Bye);
}

#[test]
fn an_oversized_wakeup_on_the_wire_is_refused() {
    let id = WakeId::random();
    let honest = Message::Wakeup(Wakeup {
        id,
        text: WakeText::parse("x").unwrap(),
        created_at: UnixMillis(5),
    });
    let bytes = encode(&honest).unwrap();
    let text_at = bytes.iter().position(|b| *b == b'x').unwrap();
    let forged: Vec<u8> = bytes[..text_at - 1]
        .iter()
        .copied()
        .chain([0xE9, 0x07])
        .chain(std::iter::repeat_n(b'x', 1001))
        .chain(bytes[text_at + 1..].iter().copied())
        .collect();
    assert!(decode(&forged).is_err());
}

proptest! {
    #[test]
    fn frames_round_trip_through_the_codec(seq in any::<u64>(), marker in any::<Option<u64>>(), raw in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let frame = Message::PixelFrame(PixelFrame {
            seq,
            captured_at: MonoMicros(seq / 2),
            encoded_at: MonoMicros(seq / 3),
            echoes_marker: marker,
            width: 1,
            height: 1,
            tiles: vec![Tile { column: 0, row: 0, encoding: TileEncoding::Lz4(raw) }],
        });
        prop_assert_eq!(decode(&encode(&frame).unwrap()).unwrap(), frame);
    }
}

#[test]
fn wire_bytes_of_a_pixel_frame_never_change() {
    let frame = Message::PixelFrame(PixelFrame {
        seq: 300,
        captured_at: MonoMicros(5),
        encoded_at: MonoMicros(6),
        echoes_marker: Some(7),
        width: 5120,
        height: 2880,
        tiles: vec![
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
        ],
    });
    let golden: Vec<u8> = vec![
        5, 172, 2, 5, 6, 1, 7, 128, 40, 192, 22, 4, 1, 2, 0, 1, 2, 3, 4, 172, 2, 0, 1, 2, 9, 9, 0,
        0, 2, 1, 7, 3, 4, 3, 5, 6,
    ];
    assert_eq!(encode(&frame).unwrap(), golden);
    assert_eq!(decode(&golden).unwrap(), frame);
}

#[test]
fn wire_bytes_of_an_input_event_never_change() {
    let event = Message::InputEvent(InputEvent {
        seq: 1,
        sent_at: MonoMicros(2),
        marker: None,
        kind: InputKind::Key {
            code: 4,
            down: true,
            modifiers: 3,
        },
    });
    let golden: Vec<u8> = vec![6, 1, 2, 0, 3, 4, 1, 3];
    assert_eq!(encode(&event).unwrap(), golden);
    assert_eq!(decode(&golden).unwrap(), event);
}

#[test]
fn wire_bytes_of_viewer_watching_never_change() {
    let watching = Message::ViewerWatching(ViewerWatching { watching: true });
    let stopped = Message::ViewerWatching(ViewerWatching { watching: false });
    assert_eq!(encode(&watching).unwrap(), vec![8, 1]);
    assert_eq!(encode(&stopped).unwrap(), vec![8, 0]);
    assert_eq!(decode(&[8, 1]).unwrap(), watching);
    assert_eq!(
        watching.flow(),
        Flow::Reply(Channel::Pixels),
        "only the side receiving pixels may say it watches"
    );
}

#[test]
fn wire_bytes_of_presence_and_steering_never_change() {
    let presence = Message::Presence(Presence {
        last_input_age_micros: Some(1500),
    });
    let to = Message::Steer(Steer {
        id: 7,
        action: SteerAction::To {
            machine: MachineName::parse("sthdev").unwrap(),
        },
    });
    let back = Message::Steer(Steer {
        id: 7,
        action: SteerAction::Back,
    });
    let shown = Message::SteerDone(SteerDone {
        id: 7,
        outcome: SteerOutcome::Shown,
    });
    let refused = Message::SteerDone(SteerDone {
        id: 7,
        outcome: SteerOutcome::Refused {
            reason: "no".to_owned(),
        },
    });
    let cases: Vec<(Message, Vec<u8>)> = vec![
        (presence, vec![9, 1, 220, 11]),
        (
            Message::Presence(Presence {
                last_input_age_micros: None,
            }),
            vec![9, 0],
        ),
        (to, [vec![10, 7, 0, 6], b"sthdev".to_vec()].concat()),
        (back, vec![10, 7, 1]),
        (shown, vec![11, 7, 0]),
        (refused, vec![11, 7, 3, 2, b'n', b'o']),
    ];
    cases.into_iter().for_each(|(message, golden)| {
        assert_eq!(encode(&message).unwrap(), golden, "{message:?}");
        assert_eq!(decode(&golden).unwrap(), message);
    });
}

#[test]
fn steering_flows_only_on_the_steer_channel() {
    let steer = Message::Steer(Steer {
        id: 1,
        action: SteerAction::Back,
    });
    let presence = Message::Presence(Presence {
        last_input_age_micros: None,
    });
    let done = Message::SteerDone(SteerDone {
        id: 1,
        outcome: SteerOutcome::WentBack,
    });
    assert_eq!(steer.flow(), Flow::Forward(Channel::Steer));
    assert_eq!(
        presence.flow(),
        Flow::Reply(Channel::Steer),
        "a machine tells its input time only to machines that may steer it"
    );
    assert_eq!(done.flow(), Flow::Reply(Channel::Steer));
}

#[test]
fn an_offer_without_steer_encodes_as_it_always_did() {
    let offer = Offer {
        send: [Channel::Pixels, Channel::Wakeup].into_iter().collect(),
        receive: [Channel::Input].into_iter().collect(),
    };
    let with_steer = Offer {
        send: [Channel::Steer].into_iter().collect(),
        receive: ChannelSet::EMPTY,
    };
    assert_eq!(postcard::to_stdvec(&offer).unwrap(), vec![2, 0, 4, 1, 1]);
    assert_eq!(postcard::to_stdvec(&with_steer).unwrap(), vec![1, 5, 0]);
}
