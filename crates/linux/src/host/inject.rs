use hop_proto::InputKind;

use crate::canvas::Size;
use crate::keys::{self, PIXELS_PER_NOTCH};

const XKB_SHIFT: u32 = 1;
const XKB_LOCK: u32 = 2;
const XKB_CONTROL: u32 = 4;
const XKB_MOD1: u32 = 8;
const XKB_MOD4: u32 = 64;
const WHEEL_DEGREES_PER_NOTCH: f64 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Injection {
    PointerTo { x: u32, y: u32, extent: Size },
    Button { evdev: u32, pressed: bool },
    Wheel { vertical: bool, notches: i32 },
    Smooth { vertical: bool, pixels: f64 },
    PointerFrame,
    Key { evdev: u32, pressed: bool },
    Modifiers { depressed: u32, locked: u32 },
}

impl Injection {
    pub fn wheel_value(notches: i32) -> f64 {
        f64::from(notches) * WHEEL_DEGREES_PER_NOTCH
    }
}

pub fn plan(kind: InputKind, frame: Size) -> Vec<Injection> {
    match kind {
        InputKind::Move { x, y } => vec![
            Injection::PointerTo {
                x: clamp_axis(x, frame.width),
                y: clamp_axis(y, frame.height),
                extent: frame,
            },
            Injection::PointerFrame,
        ],
        InputKind::Button { button, down } => keys::evdev_from_button(button)
            .map(|evdev| {
                vec![
                    Injection::Button {
                        evdev,
                        pressed: down,
                    },
                    Injection::PointerFrame,
                ]
            })
            .unwrap_or_default(),
        InputKind::Scroll { dx, dy } => {
            let axes = [(false, dx), (true, dy)]
                .into_iter()
                .filter(|(_, pixels)| *pixels != 0)
                .map(|(vertical, pixels)| scroll(vertical, pixels));
            axes.chain([Injection::PointerFrame]).collect()
        }
        InputKind::Key {
            code,
            down,
            modifiers,
        } => keys::evdev_from_hid(code)
            .map(|evdev| {
                vec![
                    Injection::Key {
                        evdev,
                        pressed: down,
                    },
                    xkb_modifiers(modifiers),
                ]
            })
            .unwrap_or_default(),
    }
}

fn scroll(vertical: bool, pixels: i32) -> Injection {
    match pixels % PIXELS_PER_NOTCH {
        0 => Injection::Wheel {
            vertical,
            notches: pixels / PIXELS_PER_NOTCH,
        },
        _ => Injection::Smooth {
            vertical,
            pixels: f64::from(pixels),
        },
    }
}

fn xkb_modifiers(held: u32) -> Injection {
    let bit = |wire: u32, xkb: u32| match held & wire {
        0 => 0,
        _ => xkb,
    };
    Injection::Modifiers {
        depressed: bit(keys::SHIFT, XKB_SHIFT)
            | bit(keys::CONTROL, XKB_CONTROL)
            | bit(keys::ALT, XKB_MOD1)
            | bit(keys::SUPER, XKB_MOD4),
        locked: bit(keys::CAPS_LOCK, XKB_LOCK),
    }
}

fn clamp_axis(position: i32, length: u32) -> u32 {
    u32::try_from(position.max(0))
        .unwrap_or(0)
        .min(length.saturating_sub(1))
}
