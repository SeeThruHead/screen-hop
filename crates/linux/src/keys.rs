use std::collections::BTreeSet;

pub const HID_B: u32 = 0x05;

const HID_LEFT_CONTROL: u32 = 0xE0;
const HID_LEFT_SHIFT: u32 = 0xE1;
const HID_LEFT_ALT: u32 = 0xE2;
const HID_LEFT_SUPER: u32 = 0xE3;
const HID_RIGHT_CONTROL: u32 = 0xE4;
const HID_RIGHT_SHIFT: u32 = 0xE5;
const HID_RIGHT_ALT: u32 = 0xE6;
const HID_RIGHT_SUPER: u32 = 0xE7;
const HID_CAPS_LOCK: u32 = 0x39;

pub const SHIFT: u32 = 1;
pub const CONTROL: u32 = 2;
pub const ALT: u32 = 4;
pub const SUPER: u32 = 8;
pub const CAPS_LOCK: u32 = 16;

const HID_TO_EVDEV: [(u32, u32); 122] = [
    (0x04, 30),
    (0x05, 48),
    (0x06, 46),
    (0x07, 32),
    (0x08, 18),
    (0x09, 33),
    (0x0A, 34),
    (0x0B, 35),
    (0x0C, 23),
    (0x0D, 36),
    (0x0E, 37),
    (0x0F, 38),
    (0x10, 50),
    (0x11, 49),
    (0x12, 24),
    (0x13, 25),
    (0x14, 16),
    (0x15, 19),
    (0x16, 31),
    (0x17, 20),
    (0x18, 22),
    (0x19, 47),
    (0x1A, 17),
    (0x1B, 45),
    (0x1C, 21),
    (0x1D, 44),
    (0x1E, 2),
    (0x1F, 3),
    (0x20, 4),
    (0x21, 5),
    (0x22, 6),
    (0x23, 7),
    (0x24, 8),
    (0x25, 9),
    (0x26, 10),
    (0x27, 11),
    (0x28, 28),
    (0x29, 1),
    (0x2A, 14),
    (0x2B, 15),
    (0x2C, 57),
    (0x2D, 12),
    (0x2E, 13),
    (0x2F, 26),
    (0x30, 27),
    (0x31, 43),
    (0x33, 39),
    (0x34, 40),
    (0x35, 41),
    (0x36, 51),
    (0x37, 52),
    (0x38, 53),
    (0x39, 58),
    (0x3A, 59),
    (0x3B, 60),
    (0x3C, 61),
    (0x3D, 62),
    (0x3E, 63),
    (0x3F, 64),
    (0x40, 65),
    (0x41, 66),
    (0x42, 67),
    (0x43, 68),
    (0x44, 87),
    (0x45, 88),
    (0x46, 99),
    (0x47, 70),
    (0x48, 119),
    (0x49, 110),
    (0x4A, 102),
    (0x4B, 104),
    (0x4C, 111),
    (0x4D, 107),
    (0x4E, 109),
    (0x4F, 106),
    (0x50, 105),
    (0x51, 108),
    (0x52, 103),
    (0x53, 69),
    (0x54, 98),
    (0x55, 55),
    (0x56, 74),
    (0x57, 78),
    (0x58, 96),
    (0x59, 79),
    (0x5A, 80),
    (0x5B, 81),
    (0x5C, 75),
    (0x5D, 76),
    (0x5E, 77),
    (0x5F, 71),
    (0x60, 72),
    (0x61, 73),
    (0x62, 82),
    (0x63, 83),
    (0x64, 86),
    (0x65, 127),
    (0x66, 116),
    (0x67, 117),
    (0x68, 183),
    (0x69, 184),
    (0x6A, 185),
    (0x6B, 186),
    (0x6C, 187),
    (0x6D, 188),
    (0x6E, 189),
    (0x6F, 190),
    (0x7F, 113),
    (0x80, 115),
    (0x81, 114),
    (0x85, 121),
    (0x87, 89),
    (0x89, 124),
    (0x90, 122),
    (0xE0, 29),
    (0xE1, 42),
    (0xE2, 56),
    (0xE3, 125),
    (0xE4, 97),
    (0xE5, 54),
    (0xE6, 100),
    (0xE7, 126),
];

pub fn evdev_from_hid(hid: u32) -> Option<u32> {
    HID_TO_EVDEV
        .iter()
        .find(|(known, _)| *known == hid)
        .map(|(_, evdev)| *evdev)
}

pub fn hid_from_evdev(evdev: u32) -> Option<u32> {
    HID_TO_EVDEV
        .iter()
        .find(|(_, known)| *known == evdev)
        .map(|(hid, _)| *hid)
}

pub fn all_hid_codes() -> impl Iterator<Item = u32> {
    HID_TO_EVDEV.iter().map(|(hid, _)| *hid)
}

pub fn modifier_bit(hid: u32) -> u32 {
    match hid {
        HID_LEFT_SHIFT | HID_RIGHT_SHIFT => SHIFT,
        HID_LEFT_CONTROL | HID_RIGHT_CONTROL => CONTROL,
        HID_LEFT_ALT | HID_RIGHT_ALT => ALT,
        HID_LEFT_SUPER | HID_RIGHT_SUPER => SUPER,
        HID_CAPS_LOCK => CAPS_LOCK,
        _ => 0,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldKeys(BTreeSet<u32>);

impl HeldKeys {
    pub fn press(&self, hid: u32) -> HeldKeys {
        HeldKeys(self.0.iter().copied().chain([hid]).collect())
    }

    pub fn release(&self, hid: u32) -> HeldKeys {
        HeldKeys(self.0.iter().copied().filter(|held| *held != hid).collect())
    }

    pub fn modifiers(&self) -> u32 {
        self.0.iter().fold(0, |bits, hid| bits | modifier_bit(*hid))
    }

    pub fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().copied()
    }

    pub fn is_back_chord(&self, hid: u32) -> bool {
        hid == HID_B && self.modifiers() & (CONTROL | ALT | SUPER) == CONTROL | ALT | SUPER
    }
}

pub const BUTTON_LEFT: u8 = 1;
pub const BUTTON_RIGHT: u8 = 2;
pub const BUTTON_MIDDLE: u8 = 3;
pub const BUTTON_BACK: u8 = 4;
pub const BUTTON_FORWARD: u8 = 5;

const BUTTONS: [(u8, u32); 5] = [
    (BUTTON_LEFT, 0x110),
    (BUTTON_RIGHT, 0x111),
    (BUTTON_MIDDLE, 0x112),
    (BUTTON_BACK, 0x113),
    (BUTTON_FORWARD, 0x114),
];

pub fn button_from_evdev(evdev: u32) -> Option<u8> {
    BUTTONS
        .iter()
        .find(|(_, known)| *known == evdev)
        .map(|(button, _)| *button)
}

pub fn evdev_from_button(button: u8) -> Option<u32> {
    BUTTONS
        .iter()
        .find(|(known, _)| *known == button)
        .map(|(_, evdev)| *evdev)
}

pub const PIXELS_PER_NOTCH: i32 = 40;
