use hop_codec::Tile;
use hop_policy::{Channel, MachineName, Offer};
use hop_wakeup::{WakeId, Wakeup};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MonoMicros(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    Ping(Ping),
    Pong(Pong),
    Wakeup(Wakeup),
    WakeupAck(WakeupAck),
    PixelFrame(PixelFrame),
    InputEvent(InputEvent),
    Bye,
    ViewerWatching(ViewerWatching),
    Presence(Presence),
    Steer(Steer),
    SteerDone(SteerDone),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Control,
    Forward(Channel),
    Reply(Channel),
}

impl Message {
    pub fn flow(&self) -> Flow {
        match self {
            Message::Hello(_) | Message::Ping(_) | Message::Pong(_) | Message::Bye => Flow::Control,
            Message::Wakeup(_) => Flow::Forward(Channel::Wakeup),
            Message::WakeupAck(_) => Flow::Reply(Channel::Wakeup),
            Message::PixelFrame(_) => Flow::Forward(Channel::Pixels),
            Message::InputEvent(_) => Flow::Forward(Channel::Input),
            Message::ViewerWatching(_) => Flow::Reply(Channel::Pixels),
            Message::Steer(_) => Flow::Forward(Channel::Steer),
            Message::Presence(_) | Message::SteerDone(_) => Flow::Reply(Channel::Steer),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u16,
    pub name: MachineName,
    pub offer: Offer,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    pub nonce: u64,
    pub sent_at: MonoMicros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pong {
    pub nonce: u64,
    pub ping_sent_at: MonoMicros,
    pub received_at: MonoMicros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WakeOutcome {
    Delivered,
    Busy { retry_after_millis: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeupAck {
    pub id: WakeId,
    pub outcome: WakeOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelFrame {
    pub seq: u64,
    pub captured_at: MonoMicros,
    pub encoded_at: MonoMicros,
    pub echoes_marker: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<Tile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEvent {
    pub seq: u64,
    pub sent_at: MonoMicros,
    pub marker: Option<u64>,
    pub kind: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    Move {
        x: i32,
        y: i32,
    },
    Button {
        button: u8,
        down: bool,
    },
    Scroll {
        dx: i32,
        dy: i32,
    },
    Key {
        code: u32,
        down: bool,
        modifiers: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerWatching {
    pub watching: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub last_input_age_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steer {
    pub id: u64,
    pub action: SteerAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SteerAction {
    To { machine: MachineName },
    Back,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteerDone {
    pub id: u64,
    pub outcome: SteerOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SteerOutcome {
    Shown,
    WentBack,
    NothingToGoBackTo,
    Refused { reason: String },
    Failed { reason: String },
}

pub fn encode(message: &Message) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_stdvec(message)
}

pub fn decode(bytes: &[u8]) -> Result<Message, postcard::Error> {
    postcard::from_bytes(bytes)
}
