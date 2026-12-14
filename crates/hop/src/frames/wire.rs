use std::sync::Arc;

use hop_codec::{ChangedTile, Rect};
use hop_proto::InputKind;

pub const VERSION: u16 = 2;
pub const OLDEST_VERSION: u16 = 1;
pub const DEMAND_SINCE: u16 = 2;
pub const MAX_BODY_BYTES: usize = 256 * 1024 * 1024;

const HELLO: u8 = 0x01;
const FRAME: u8 = 0x10;
const INPUT: u8 = 0x30;
const WELCOME: u8 = 0x81;
const REFUSED: u8 = 0x8F;
const LINK: u8 = 0x90;
const DEMAND: u8 = 0x91;
const TILES: u8 = 0xA0;

const ROLE_CAPTURE: u8 = 1;
const ROLE_VIEWER: u8 = 2;

const MOVE: u8 = 1;
const BUTTON: u8 = 2;
const SCROLL: u8 = 3;
const KEY: u8 = 4;

const FRAME_HEADER: usize = 37;
const TILES_HEADER: usize = 38;
const TILE_HEADER: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("message ends early")]
    Truncated,
    #[error("message type {0:#04x} is not part of frame socket version {VERSION}")]
    UnknownType(u8),
    #[error("role {0} is not capture (1) or viewer (2)")]
    UnknownRole(u8),
    #[error("input kind {0} is not move, button, scroll or key")]
    UnknownInput(u8),
    #[error("text is not UTF-8")]
    NotUtf8,
    #[error("message of {0} bytes is over the {MAX_BODY_BYTES} byte limit")]
    TooLarge(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleRequest {
    Capture,
    Viewer { peer: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub seq: u64,
    pub age_micros: u64,
    pub echoes_marker: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalInput {
    pub marker: Option<u64>,
    pub kind: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkState {
    pub up: bool,
    pub pixels: bool,
    pub input: bool,
}

#[derive(Debug, Clone)]
pub struct TileBatch {
    pub seq: u64,
    pub echoes_marker: Option<u64>,
    pub received_age_micros: u64,
    pub width: u32,
    pub height: u32,
    pub full: bool,
    pub tiles: Vec<ChangedTile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage {
    Hello { version: u16, role: RoleRequest },
    Frame(CapturedFrame),
    Input(LocalInput),
}

#[derive(Debug, Clone)]
pub enum DaemonMessage {
    Welcome {
        version: u16,
        tile_width: u16,
        tile_height: u16,
    },
    Refused {
        reason: String,
    },
    Link(LinkState),
    Demand {
        wanted: bool,
    },
    Tiles(TileBatch),
    Input(LocalInput),
}

pub fn length_prefix(body: &[u8]) -> [u8; 4] {
    u32::try_from(body.len()).unwrap_or(u32::MAX).to_le_bytes()
}

pub fn body_length(prefix: [u8; 4]) -> Result<usize, WireError> {
    let length = u32::from_le_bytes(prefix) as usize;
    match length <= MAX_BODY_BYTES {
        true => Ok(length),
        false => Err(WireError::TooLarge(length)),
    }
}

impl ClientMessage {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ClientMessage::Hello { version, role } => {
                let (role, name) = match role {
                    RoleRequest::Capture => (ROLE_CAPTURE, ""),
                    RoleRequest::Viewer { peer } => (ROLE_VIEWER, peer.as_str()),
                };
                let name = &name.as_bytes()[..name.len().min(255)];
                [
                    &[HELLO][..],
                    &version.to_le_bytes(),
                    &[role, u8::try_from(name.len()).unwrap_or(u8::MAX)],
                    name,
                ]
                .concat()
            }
            ClientMessage::Frame(frame) => [
                &[FRAME][..],
                &frame.seq.to_le_bytes(),
                &frame.age_micros.to_le_bytes(),
                &frame.echoes_marker.unwrap_or(0).to_le_bytes(),
                &frame.width.to_le_bytes(),
                &frame.height.to_le_bytes(),
                &frame.stride.to_le_bytes(),
                &frame.pixels,
            ]
            .concat(),
            ClientMessage::Input(input) => encode_input(input),
        }
    }

    pub fn decode(body: &[u8]) -> Result<ClientMessage, WireError> {
        match *body.first().ok_or(WireError::Truncated)? {
            HELLO => decode_hello(body),
            FRAME => Ok(ClientMessage::Frame(CapturedFrame {
                seq: u64_at(body, 1)?,
                age_micros: u64_at(body, 9)?,
                echoes_marker: marker(u64_at(body, 17)?),
                width: u32_at(body, 25)?,
                height: u32_at(body, 29)?,
                stride: u32_at(body, 33)?,
                pixels: body.get(FRAME_HEADER..).unwrap_or_default().to_vec(),
            })),
            INPUT => decode_input(body).map(ClientMessage::Input),
            other => Err(WireError::UnknownType(other)),
        }
    }
}

impl DaemonMessage {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            DaemonMessage::Welcome {
                version,
                tile_width,
                tile_height,
            } => [
                &[WELCOME][..],
                &version.to_le_bytes(),
                &tile_width.to_le_bytes(),
                &tile_height.to_le_bytes(),
            ]
            .concat(),
            DaemonMessage::Refused { reason } => [&[REFUSED][..], reason.as_bytes()].concat(),
            DaemonMessage::Link(link) => vec![
                LINK,
                u8::from(link.up),
                u8::from(link.pixels),
                u8::from(link.input),
            ],
            DaemonMessage::Demand { wanted } => vec![DEMAND, u8::from(*wanted)],
            DaemonMessage::Tiles(batch) => encode_tiles(batch),
            DaemonMessage::Input(input) => encode_input(input),
        }
    }

    pub fn decode(body: &[u8]) -> Result<DaemonMessage, WireError> {
        match *body.first().ok_or(WireError::Truncated)? {
            WELCOME => Ok(DaemonMessage::Welcome {
                version: u16_at(body, 1)?,
                tile_width: u16_at(body, 3)?,
                tile_height: u16_at(body, 5)?,
            }),
            REFUSED => Ok(DaemonMessage::Refused {
                reason: text(&body[1..])?,
            }),
            LINK => Ok(DaemonMessage::Link(LinkState {
                up: u8_at(body, 1)? != 0,
                pixels: u8_at(body, 2)? != 0,
                input: u8_at(body, 3)? != 0,
            })),
            DEMAND => Ok(DaemonMessage::Demand {
                wanted: u8_at(body, 1)? != 0,
            }),
            TILES => decode_tiles(body).map(DaemonMessage::Tiles),
            INPUT => decode_input(body).map(DaemonMessage::Input),
            other => Err(WireError::UnknownType(other)),
        }
    }
}

fn decode_hello(body: &[u8]) -> Result<ClientMessage, WireError> {
    let version = u16_at(body, 1)?;
    let name_length = usize::from(u8_at(body, 4)?);
    let name = text(body.get(5..5 + name_length).ok_or(WireError::Truncated)?)?;
    let role = match u8_at(body, 3)? {
        ROLE_CAPTURE => RoleRequest::Capture,
        ROLE_VIEWER => RoleRequest::Viewer { peer: name },
        other => return Err(WireError::UnknownRole(other)),
    };
    Ok(ClientMessage::Hello { version, role })
}

fn encode_input(input: &LocalInput) -> Vec<u8> {
    let kind: Vec<u8> = match input.kind {
        InputKind::Move { x, y } => [&[MOVE][..], &x.to_le_bytes(), &y.to_le_bytes()].concat(),
        InputKind::Button { button, down } => vec![BUTTON, button, u8::from(down)],
        InputKind::Scroll { dx, dy } => {
            [&[SCROLL][..], &dx.to_le_bytes(), &dy.to_le_bytes()].concat()
        }
        InputKind::Key {
            code,
            down,
            modifiers,
        } => [
            &[KEY][..],
            &code.to_le_bytes(),
            &[u8::from(down)],
            &modifiers.to_le_bytes(),
        ]
        .concat(),
    };
    [
        &[INPUT][..],
        &input.marker.unwrap_or(0).to_le_bytes(),
        &kind,
    ]
    .concat()
}

fn decode_input(body: &[u8]) -> Result<LocalInput, WireError> {
    let kind = match u8_at(body, 9)? {
        MOVE => InputKind::Move {
            x: i32_at(body, 10)?,
            y: i32_at(body, 14)?,
        },
        BUTTON => InputKind::Button {
            button: u8_at(body, 10)?,
            down: u8_at(body, 11)? != 0,
        },
        SCROLL => InputKind::Scroll {
            dx: i32_at(body, 10)?,
            dy: i32_at(body, 14)?,
        },
        KEY => InputKind::Key {
            code: u32_at(body, 10)?,
            down: u8_at(body, 14)? != 0,
            modifiers: u32_at(body, 15)?,
        },
        other => return Err(WireError::UnknownInput(other)),
    };
    Ok(LocalInput {
        marker: marker(u64_at(body, 1)?),
        kind,
    })
}

fn encode_tiles(batch: &TileBatch) -> Vec<u8> {
    let header = [
        &[TILES][..],
        &batch.seq.to_le_bytes(),
        &batch.echoes_marker.unwrap_or(0).to_le_bytes(),
        &batch.received_age_micros.to_le_bytes(),
        &batch.width.to_le_bytes(),
        &batch.height.to_le_bytes(),
        &[u8::from(batch.full)],
        &u32::try_from(batch.tiles.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    ]
    .concat();
    let tile_headers: Vec<[u8; TILE_HEADER]> = batch
        .tiles
        .iter()
        .map(|tile| rect_bytes(tile.rect))
        .collect();
    let parts: Vec<&[u8]> = std::iter::once(header.as_slice())
        .chain(
            tile_headers
                .iter()
                .zip(&batch.tiles)
                .flat_map(|(header, tile)| [header.as_slice(), &tile.bytes[..]]),
        )
        .collect();
    parts.concat()
}

fn rect_bytes(rect: Rect) -> [u8; TILE_HEADER] {
    let bytes = [
        rect.x.to_le_bytes(),
        rect.y.to_le_bytes(),
        rect.width.to_le_bytes(),
        rect.height.to_le_bytes(),
    ]
    .concat();
    <[u8; TILE_HEADER]>::try_from(bytes.as_slice()).unwrap_or([0; TILE_HEADER])
}

fn decode_tiles(body: &[u8]) -> Result<TileBatch, WireError> {
    let count = u32_at(body, 34)? as usize;
    let tiles = (0..count)
        .scan(TILES_HEADER, |at, _| {
            let tile = tile_at(body, *at);
            *at = tile
                .as_ref()
                .map_or(usize::MAX, |tile| *at + TILE_HEADER + tile.rect.byte_len());
            Some(tile)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TileBatch {
        seq: u64_at(body, 1)?,
        echoes_marker: marker(u64_at(body, 9)?),
        received_age_micros: u64_at(body, 17)?,
        width: u32_at(body, 25)?,
        height: u32_at(body, 29)?,
        full: u8_at(body, 33)? != 0,
        tiles,
    })
}

fn tile_at(body: &[u8], at: usize) -> Result<ChangedTile, WireError> {
    let rect = Rect {
        x: u32_at(body, at)?,
        y: u32_at(body, at.saturating_add(4))?,
        width: u32_at(body, at.saturating_add(8))?,
        height: u32_at(body, at.saturating_add(12))?,
    };
    let start = at.saturating_add(TILE_HEADER);
    let bytes = body
        .get(start..start.saturating_add(rect.byte_len()))
        .ok_or(WireError::Truncated)?;
    Ok(ChangedTile {
        rect,
        bytes: Arc::from(bytes),
    })
}

fn marker(raw: u64) -> Option<u64> {
    (raw != 0).then_some(raw)
}

fn text(bytes: &[u8]) -> Result<String, WireError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| WireError::NotUtf8)
}

fn array_at<const N: usize>(body: &[u8], at: usize) -> Result<[u8; N], WireError> {
    at.checked_add(N)
        .and_then(|end| body.get(at..end))
        .and_then(|bytes| <[u8; N]>::try_from(bytes).ok())
        .ok_or(WireError::Truncated)
}

fn u8_at(body: &[u8], at: usize) -> Result<u8, WireError> {
    body.get(at).copied().ok_or(WireError::Truncated)
}

fn u16_at(body: &[u8], at: usize) -> Result<u16, WireError> {
    array_at(body, at).map(u16::from_le_bytes)
}

fn u32_at(body: &[u8], at: usize) -> Result<u32, WireError> {
    array_at(body, at).map(u32::from_le_bytes)
}

fn i32_at(body: &[u8], at: usize) -> Result<i32, WireError> {
    array_at(body, at).map(i32::from_le_bytes)
}

fn u64_at(body: &[u8], at: usize) -> Result<u64, WireError> {
    array_at(body, at).map(u64::from_le_bytes)
}
