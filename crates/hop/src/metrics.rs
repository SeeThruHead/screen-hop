use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hop_proto::MonoMicros;
use hop_wakeup::UnixMillis;
use serde::Serialize;

use crate::steer::HopOutcome;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    DaemonStarted {
        listen: String,
    },
    LinkUp {
        peer: String,
        kind: String,
        address: String,
        handshake_micros: u64,
        outbound: String,
        inbound: String,
    },
    LinkDown {
        peer: String,
        kind: String,
        reason: String,
    },
    LinkUpgraded {
        peer: String,
        from: String,
        to: String,
    },
    PeerRefused {
        key: String,
        reason: String,
    },
    RoundTrip {
        peer: String,
        micros: u64,
    },
    WakeSent {
        peer: String,
        id: String,
        attempt: u32,
    },
    WakeAcked {
        peer: String,
        id: String,
        enqueue_to_ack_millis: u64,
    },
    WakeBusy {
        peer: String,
        id: String,
        retry_after_millis: u64,
    },
    WakeReceived {
        peer: String,
        id: String,
        duplicate: bool,
    },
    WakeShown {
        peer: String,
        id: String,
        receive_to_show_millis: u64,
    },
    WakeClicked {
        peer: String,
        id: String,
        show_to_click_millis: u64,
    },
    ProtocolViolation {
        peer: String,
        reason: String,
    },
    PeerDiscovered {
        peer: String,
        address: String,
        via: String,
    },
    DiscoveryOff {
        reason: String,
    },
    FrameClientAttached {
        role: String,
        peer: Option<String>,
    },
    FrameClientRefused {
        role: String,
        reason: String,
    },
    PeerWatching {
        peer: String,
        watching: bool,
    },
    CaptureDemand {
        wanted: bool,
    },
    FrameSent {
        peer: String,
        seq: u64,
        tiles: usize,
        bytes: usize,
        capture_to_encode_micros: u64,
        encode_micros: u64,
    },
    FrameReceived {
        peer: String,
        seq: u64,
        tiles: usize,
        decode_micros: u64,
    },
    FrameDelivered {
        peer: String,
        seq: u64,
        tiles: usize,
        receive_to_deliver_micros: u64,
    },
    InputSent {
        peer: String,
        seq: u64,
        marker: Option<u64>,
    },
    InputDelivered {
        peer: String,
        seq: u64,
        marker: Option<u64>,
    },
    InputDiscarded {
        peer: String,
        reason: String,
    },
    InputEchoed {
        peer: String,
        marker: u64,
        input_to_frame_micros: u64,
    },
    ViewShown {
        peer: String,
        open_to_picture_micros: u64,
    },
    BackDone {
        back_micros: u64,
        returned: bool,
    },
    ViewRate {
        peer: String,
        presented: u64,
        batches: u64,
        over_micros: u64,
    },
    InputPainted {
        peer: String,
        marker: u64,
        input_to_paint_micros: u64,
    },
    HopAsked {
        action: String,
        machine: Option<String>,
        seat: Option<String>,
        outcome: HopOutcome,
        dry_run: bool,
        micros: u64,
    },
    SteerDone {
        from: String,
        action: String,
        machine: Option<String>,
        outcome: String,
        micros: u64,
    },
    InputWatch {
        source: String,
        running: bool,
        reason: String,
    },
}

#[derive(Serialize)]
struct Line<'a> {
    at_millis: u64,
    mono_micros: u64,
    #[serde(flatten)]
    event: &'a Event,
}

#[derive(Clone)]
pub struct Metrics {
    sink: Arc<Mutex<Option<std::fs::File>>>,
    started: Instant,
}

impl Metrics {
    pub fn to_file(path: PathBuf) -> Metrics {
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        Metrics {
            sink: Arc::new(Mutex::new(file)),
            started: Instant::now(),
        }
    }

    pub fn discard() -> Metrics {
        Metrics {
            sink: Arc::new(Mutex::new(None)),
            started: Instant::now(),
        }
    }

    pub fn mono(&self) -> MonoMicros {
        MonoMicros(u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX))
    }

    pub fn emit(&self, event: Event) {
        let line = Line {
            at_millis: UnixMillis::now().0,
            mono_micros: self.mono().0,
            event: &event,
        };
        let text = serde_json::to_string(&line).unwrap_or_default();
        if let Ok(mut sink) = self.sink.lock() {
            let _ = sink.as_mut().map(|file| writeln!(file, "{text}"));
        }
    }
}
