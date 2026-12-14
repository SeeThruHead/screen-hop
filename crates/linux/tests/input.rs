#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use hop_linux::canvas::Size;
use hop_linux::host::inject::{Injection, plan};
use hop_linux::keys::{
    self, HeldKeys, all_hid_codes, evdev_from_button, evdev_from_hid, hid_from_evdev,
};
use hop_linux::viewer::seat::{Action, Part, Seat, SeatEvent};
use hop_policy::MachineName;
use hop_proto::InputKind;
use proptest::prelude::*;

const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTALT: u32 = 56;
const KEY_LEFTMETA: u32 = 125;
const KEY_B: u32 = 48;
const KEY_A: u32 = 30;
const BTN_LEFT: u32 = 0x110;

fn peer() -> MachineName {
    MachineName::parse("mac-mini").unwrap()
}

fn run(events: Vec<SeatEvent>) -> (Seat, Vec<Action>) {
    events
        .into_iter()
        .fold((Seat::default(), vec![]), |(seat, actions), event| {
            let (seat, more) = seat.step(event);
            (seat, actions.into_iter().chain(more).collect())
        })
}

fn key(evdev: u32, down: bool) -> SeatEvent {
    SeatEvent::Key { evdev, down }
}

fn sent_keys(actions: &[Action]) -> Vec<(u32, bool)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Send {
                kind: InputKind::Key { code, down, .. },
                ..
            } => Some((*code, *down)),
            _ => None,
        })
        .collect()
}

#[test]
fn every_hid_code_maps_to_one_evdev_code_and_back() {
    let hids: Vec<u32> = all_hid_codes().collect();
    let evdevs: BTreeSet<u32> = hids.iter().filter_map(|hid| evdev_from_hid(*hid)).collect();
    assert_eq!(hids.iter().collect::<BTreeSet<_>>().len(), hids.len());
    assert_eq!(evdevs.len(), hids.len());
    hids.iter()
        .for_each(|hid| assert_eq!(evdev_from_hid(*hid).and_then(hid_from_evdev), Some(*hid)));
}

#[test]
fn letters_return_and_modifiers_match_the_usb_tables() {
    assert_eq!(hid_from_evdev(KEY_A), Some(0x04));
    assert_eq!(hid_from_evdev(28), Some(0x28));
    assert_eq!(hid_from_evdev(KEY_LEFTCTRL), Some(0xE0));
    assert_eq!(hid_from_evdev(KEY_LEFTMETA), Some(0xE3));
    assert_eq!(evdev_from_button(1), Some(BTN_LEFT));
    assert_eq!(evdev_from_button(2), Some(0x111));
    assert_eq!(evdev_from_button(3), Some(0x112));
}

#[test]
fn ctrl_alt_super_b_goes_back_and_never_reaches_the_remote() {
    let (_, actions) = run(vec![
        SeatEvent::KeyboardEnter(peer()),
        key(KEY_LEFTCTRL, true),
        key(KEY_LEFTALT, true),
        key(KEY_LEFTMETA, true),
        key(KEY_B, true),
        key(KEY_B, false),
        key(KEY_LEFTMETA, false),
        key(KEY_LEFTALT, false),
        key(KEY_LEFTCTRL, false),
    ]);
    assert!(actions.contains(&Action::Back { peer: peer() }));
    assert!(
        !sent_keys(&actions)
            .iter()
            .any(|(code, _)| *code == keys::HID_B)
    );
    assert_eq!(
        sent_keys(&actions),
        vec![
            (0xE0, true),
            (0xE2, true),
            (0xE3, true),
            (0xE3, false),
            (0xE2, false),
            (0xE0, false)
        ]
    );
}

#[test]
fn b_without_the_whole_chord_is_typed_on_the_remote() {
    let (_, actions) = run(vec![
        SeatEvent::KeyboardEnter(peer()),
        key(KEY_LEFTCTRL, true),
        key(KEY_B, true),
        key(KEY_B, false),
    ]);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Back { .. }))
    );
    assert!(sent_keys(&actions).contains(&(keys::HID_B, true)));
    let modifiers = actions.iter().find_map(|action| match action {
        Action::Send {
            kind:
                InputKind::Key {
                    code: keys::HID_B,
                    down: true,
                    modifiers,
                },
            ..
        } => Some(*modifiers),
        _ => None,
    });
    assert_eq!(modifiers, Some(keys::CONTROL));
}

#[test]
fn keys_held_when_focus_leaves_are_released_on_the_remote() {
    let (seat, actions) = run(vec![
        SeatEvent::KeyboardEnter(peer()),
        key(KEY_LEFTCTRL, true),
        key(KEY_A, true),
        SeatEvent::KeyboardLeave,
    ]);
    let sent = sent_keys(&actions);
    assert!(sent.contains(&(0xE0, false)));
    assert!(sent.contains(&(0x04, false)));
    assert_eq!(seat.held(), &HeldKeys::default());
}

#[test]
fn presses_are_marked_and_releases_are_not() {
    let (_, actions) = run(vec![
        SeatEvent::KeyboardEnter(peer()),
        key(KEY_A, true),
        key(KEY_A, false),
    ]);
    let marks: Vec<bool> = actions
        .iter()
        .filter_map(|action| match action {
            Action::Send { marked, .. } => Some(*marked),
            _ => None,
        })
        .collect();
    assert_eq!(marks, vec![true, false]);
}

#[test]
fn a_click_moves_first_then_presses() {
    let (_, actions) = run(vec![
        SeatEvent::PointerEnter {
            peer: peer(),
            part: Part::Picture,
            x: 1.0,
            y: 2.0,
        },
        SeatEvent::Motion { x: 10.5, y: 20.5 },
        SeatEvent::Button {
            evdev: BTN_LEFT,
            down: true,
        },
    ]);
    assert!(matches!(
        actions.first(),
        Some(Action::Point { x, y, .. }) if *x == 10.5 && *y == 20.5
    ));
    assert!(matches!(
        actions.get(1),
        Some(Action::Send {
            kind: InputKind::Button {
                button: 1,
                down: true
            },
            marked: true,
            ..
        })
    ));
}

#[test]
fn the_back_button_goes_back_and_sends_nothing() {
    let (_, actions) = run(vec![
        SeatEvent::PointerEnter {
            peer: peer(),
            part: Part::BackButton,
            x: 1.0,
            y: 1.0,
        },
        SeatEvent::Button {
            evdev: BTN_LEFT,
            down: true,
        },
        SeatEvent::Button {
            evdev: BTN_LEFT,
            down: false,
        },
        SeatEvent::Frame,
    ]);
    assert_eq!(actions, vec![Action::Back { peer: peer() }]);
}

#[test]
fn wheel_and_smooth_scroll_collect_until_the_frame() {
    let (_, actions) = run(vec![
        SeatEvent::PointerEnter {
            peer: peer(),
            part: Part::Picture,
            x: 1.0,
            y: 1.0,
        },
        SeatEvent::Frame,
        SeatEvent::Wheel {
            horizontal: false,
            value120: 120,
        },
        SeatEvent::Smooth {
            horizontal: true,
            value: 3.5,
        },
        SeatEvent::Frame,
    ]);
    assert!(actions.contains(&Action::Scroll {
        peer: peer(),
        wheel120: (0, 120),
        smooth: (3.5, 0.0),
    }));
}

#[test]
fn the_host_turns_whole_notches_into_wheel_clicks_and_the_rest_into_smooth_scroll() {
    let frame = Size::new(100, 50);
    assert_eq!(
        plan(InputKind::Scroll { dx: 0, dy: 80 }, frame),
        vec![
            Injection::Wheel {
                vertical: true,
                notches: 2
            },
            Injection::PointerFrame
        ]
    );
    assert_eq!(
        plan(InputKind::Scroll { dx: -7, dy: 0 }, frame),
        vec![
            Injection::Smooth {
                vertical: false,
                pixels: -7.0
            },
            Injection::PointerFrame
        ]
    );
}

#[test]
fn the_host_presses_evdev_keys_with_xkb_modifiers() {
    let steps = plan(
        InputKind::Key {
            code: 0x04,
            down: true,
            modifiers: keys::SHIFT | keys::SUPER | keys::CAPS_LOCK,
        },
        Size::new(10, 10),
    );
    assert_eq!(
        steps,
        vec![
            Injection::Key {
                evdev: KEY_A,
                pressed: true
            },
            Injection::Modifiers {
                depressed: 1 | 64,
                locked: 2
            }
        ]
    );
}

#[test]
fn unknown_keys_and_buttons_inject_nothing() {
    let frame = Size::new(10, 10);
    assert!(
        plan(
            InputKind::Key {
                code: 0x01,
                down: true,
                modifiers: 0
            },
            frame
        )
        .is_empty()
    );
    assert!(
        plan(
            InputKind::Button {
                button: 9,
                down: true
            },
            frame
        )
        .is_empty()
    );
}

proptest! {
    #[test]
    fn moves_always_land_inside_the_frame(x in any::<i32>(), y in any::<i32>(), width in 1u32..8000, height in 1u32..8000) {
        let frame = Size::new(width, height);
        let steps = plan(InputKind::Move { x, y }, frame);
        let landed = steps.iter().find_map(|step| match step {
            Injection::PointerTo { x, y, extent } => Some((*x, *y, *extent)),
            _ => None,
        });
        let (x, y, extent) = landed.unwrap();
        prop_assert!(x < width && y < height);
        prop_assert_eq!(extent, frame);
    }

    #[test]
    fn whatever_is_pressed_comes_back_up_when_focus_leaves(presses in proptest::collection::vec(1u32..130, 0..20)) {
        let events: Vec<SeatEvent> = std::iter::once(SeatEvent::KeyboardEnter(peer()))
            .chain(presses.iter().map(|evdev| key(*evdev, true)))
            .chain([SeatEvent::KeyboardLeave])
            .collect();
        let (seat, actions) = run(events);
        let sent = sent_keys(&actions);
        let downs: BTreeSet<u32> = sent.iter().filter(|(_, down)| *down).map(|(code, _)| *code).collect();
        let ups: BTreeSet<u32> = sent.iter().filter(|(_, down)| !*down).map(|(code, _)| *code).collect();
        prop_assert_eq!(downs, ups);
        prop_assert_eq!(seat.held(), &HeldKeys::default());
    }
}
