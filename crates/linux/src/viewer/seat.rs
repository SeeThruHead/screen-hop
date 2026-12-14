use hop_policy::MachineName;
use hop_proto::InputKind;

use crate::keys::{self, HeldKeys};

const MARK_EVERY_MOVES: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Picture,
    BackButton,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SeatEvent {
    KeyboardEnter(MachineName),
    KeyboardLeave,
    Key {
        evdev: u32,
        down: bool,
    },
    PointerEnter {
        peer: MachineName,
        part: Part,
        x: f64,
        y: f64,
    },
    PointerLeave,
    Motion {
        x: f64,
        y: f64,
    },
    Button {
        evdev: u32,
        down: bool,
    },
    Wheel {
        horizontal: bool,
        value120: i32,
    },
    Smooth {
        horizontal: bool,
        value: f64,
    },
    Frame,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Send {
        peer: MachineName,
        kind: InputKind,
        marked: bool,
    },
    Point {
        peer: MachineName,
        x: f64,
        y: f64,
        marked: bool,
    },
    Scroll {
        peer: MachineName,
        wheel120: (i32, i32),
        smooth: (f64, f64),
    },
    Back {
        peer: MachineName,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seat {
    keyboard: Option<MachineName>,
    held: HeldKeys,
    swallowed: Option<u32>,
    pointer: Option<(MachineName, Part)>,
    moved_to: Option<(f64, f64)>,
    wheel120: (i32, i32),
    smooth: (f64, f64),
    moves: u64,
}

impl Seat {
    pub fn step(self, event: SeatEvent) -> (Seat, Vec<Action>) {
        match event {
            SeatEvent::KeyboardEnter(peer) => (
                Seat {
                    keyboard: Some(peer),
                    held: HeldKeys::default(),
                    swallowed: None,
                    ..self
                },
                vec![],
            ),
            SeatEvent::KeyboardLeave => self.release_all_keys(),
            SeatEvent::Key { evdev, down } => self.key(evdev, down),
            SeatEvent::PointerEnter { peer, part, x, y } => (
                Seat {
                    moved_to: (part == Part::Picture).then_some((x, y)),
                    pointer: Some((peer, part)),
                    ..self
                },
                vec![],
            ),
            SeatEvent::PointerLeave => (
                Seat {
                    pointer: None,
                    moved_to: None,
                    ..self
                },
                vec![],
            ),
            SeatEvent::Motion { x, y } => {
                let on_picture = self.pointer_part() == Some(Part::Picture);
                (
                    Seat {
                        moved_to: on_picture.then_some((x, y)).or(self.moved_to),
                        ..self
                    },
                    vec![],
                )
            }
            SeatEvent::Button { evdev, down } => self.button(evdev, down),
            SeatEvent::Wheel {
                horizontal,
                value120,
            } => (
                Seat {
                    wheel120: add_axis(self.wheel120, horizontal, value120),
                    ..self
                },
                vec![],
            ),
            SeatEvent::Smooth { horizontal, value } => (
                Seat {
                    smooth: add_axis(self.smooth, horizontal, value),
                    ..self
                },
                vec![],
            ),
            SeatEvent::Frame => self.end_of_frame(),
        }
    }

    pub fn held(&self) -> &HeldKeys {
        &self.held
    }

    fn pointer_part(&self) -> Option<Part> {
        self.pointer.as_ref().map(|(_, part)| *part)
    }

    fn key(self, evdev: u32, down: bool) -> (Seat, Vec<Action>) {
        let Some(peer) = self.keyboard.clone() else {
            return (self, vec![]);
        };
        let Some(hid) = keys::hid_from_evdev(evdev) else {
            return (self, vec![]);
        };
        if down && self.held.is_back_chord(hid) {
            return (
                Seat {
                    swallowed: Some(hid),
                    ..self
                },
                vec![Action::Back { peer }],
            );
        }
        if !down && self.swallowed == Some(hid) {
            return (
                Seat {
                    swallowed: None,
                    ..self
                },
                vec![],
            );
        }
        let held = match down {
            true => self.held.press(hid),
            false => self.held.release(hid),
        };
        let kind = InputKind::Key {
            code: hid,
            down,
            modifiers: held.modifiers(),
        };
        (
            Seat { held, ..self },
            vec![Action::Send {
                peer,
                kind,
                marked: down,
            }],
        )
    }

    fn release_all_keys(self) -> (Seat, Vec<Action>) {
        let releases = match &self.keyboard {
            None => vec![],
            Some(peer) => self
                .held
                .keys()
                .scan(self.held.clone(), |held, hid| {
                    *held = held.release(hid);
                    Some(Action::Send {
                        peer: peer.clone(),
                        kind: InputKind::Key {
                            code: hid,
                            down: false,
                            modifiers: held.modifiers(),
                        },
                        marked: false,
                    })
                })
                .collect(),
        };
        (
            Seat {
                keyboard: None,
                held: HeldKeys::default(),
                swallowed: None,
                ..self
            },
            releases,
        )
    }

    fn button(self, evdev: u32, down: bool) -> (Seat, Vec<Action>) {
        let Some((peer, part)) = self.pointer.clone() else {
            return (self, vec![]);
        };
        if part == Part::BackButton {
            let actions = match down {
                true => vec![Action::Back { peer }],
                false => vec![],
            };
            return (self, actions);
        }
        let Some(button) = keys::button_from_evdev(evdev) else {
            return (self, vec![]);
        };
        let (seat, moved) = self.flush_motion(&peer);
        let press = Action::Send {
            peer,
            kind: InputKind::Button { button, down },
            marked: down,
        };
        (seat, moved.into_iter().chain([press]).collect())
    }

    fn flush_motion(self, peer: &MachineName) -> (Seat, Option<Action>) {
        let Some((x, y)) = self.moved_to else {
            return (self, None);
        };
        let moves = self.moves + 1;
        (
            Seat {
                moved_to: None,
                moves,
                ..self
            },
            Some(Action::Point {
                peer: peer.clone(),
                x,
                y,
                marked: moves.is_multiple_of(MARK_EVERY_MOVES),
            }),
        )
    }

    fn end_of_frame(self) -> (Seat, Vec<Action>) {
        let Some((peer, _)) = self.pointer.clone() else {
            return (
                Seat {
                    wheel120: (0, 0),
                    smooth: (0.0, 0.0),
                    ..self
                },
                vec![],
            );
        };
        let scrolled = self.wheel120 != (0, 0) || self.smooth != (0.0, 0.0);
        let scroll = scrolled.then(|| Action::Scroll {
            peer: peer.clone(),
            wheel120: self.wheel120,
            smooth: self.smooth,
        });
        let (seat, moved) = self.flush_motion(&peer);
        (
            Seat {
                wheel120: (0, 0),
                smooth: (0.0, 0.0),
                ..seat
            },
            moved.into_iter().chain(scroll).collect(),
        )
    }
}

fn add_axis<T: std::ops::Add<Output = T> + Copy>(
    totals: (T, T),
    horizontal: bool,
    value: T,
) -> (T, T) {
    match horizontal {
        true => (totals.0 + value, totals.1),
        false => (totals.0, totals.1 + value),
    }
}
