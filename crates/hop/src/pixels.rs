use std::sync::{Arc, Mutex, PoisonError};

use futures::{Stream, StreamExt};
use hop_codec::{CodecError, Frame, Picture, Tile, encode};
use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{Message, MonoMicros, PixelFrame};
use tokio_stream::wrappers::WatchStream;

use crate::context::{Shared, ViewFeed};
use crate::metrics::Event;

const SAMPLE_EVERY: u64 = 30;

pub struct Captured {
    pub frame: Arc<Frame>,
    pub seq: u64,
    pub captured_at: MonoMicros,
    pub echoes_marker: Option<u64>,
}

pub struct Shown {
    pub picture: Arc<Picture>,
    pub seq: u64,
    pub echoes_marker: Option<u64>,
    pub received_at: MonoMicros,
}

pub fn sampled(seq: u64) -> bool {
    seq.is_multiple_of(SAMPLE_EVERY)
}

#[derive(Clone)]
pub struct PixelSender {
    context: Shared,
    peer: MachineName,
}

impl PixelSender {
    pub fn open(context: &Shared, peer: &MachineName, agreed: Agreed) -> Option<PixelSender> {
        agreed.may_send(Channel::Pixels).then(|| PixelSender {
            context: context.clone(),
            peer: peer.clone(),
        })
    }

    pub fn frames(self) -> impl Stream<Item = Message> + Send + 'static {
        let captures =
            WatchStream::new(self.context.screen.subscribe()).filter_map(futures::future::ready);
        futures::stream::unfold(
            (self, captures.boxed(), None),
            |(sender, mut captures, last_sent)| async move {
                let captured = captures.next().await?;
                let message = sender
                    .frame_message(last_sent.clone(), Arc::clone(&captured))
                    .await;
                let last_sent = message.as_ref().map_or(last_sent, |_| Some(captured));
                Some((message, (sender, captures, last_sent)))
            },
        )
        .filter_map(futures::future::ready)
    }

    async fn frame_message(
        &self,
        last_sent: Option<Arc<Captured>>,
        captured: Arc<Captured>,
    ) -> Option<Message> {
        let started = self.context.metrics.mono();
        let marker_is_new = last_sent
            .as_ref()
            .is_none_or(|last| last.echoes_marker != captured.echoes_marker);
        let previous: Option<Arc<Frame>> = last_sent.map(|last| Arc::clone(&last.frame));
        let frame = Arc::clone(&captured.frame);
        let tiles = tokio::task::spawn_blocking(move || encode(previous.as_deref(), &frame))
            .await
            .ok()?;
        if tiles.is_empty() && !marker_is_new {
            return None;
        }
        let encoded_at = self.context.metrics.mono();
        self.record_sent(&captured, &tiles, started, encoded_at);
        Some(Message::PixelFrame(PixelFrame {
            seq: captured.seq,
            captured_at: captured.captured_at,
            encoded_at,
            echoes_marker: captured.echoes_marker,
            width: captured.frame.width(),
            height: captured.frame.height(),
            tiles,
        }))
    }

    fn record_sent(
        &self,
        captured: &Captured,
        tiles: &[Tile],
        started: MonoMicros,
        encoded_at: MonoMicros,
    ) {
        if !sampled(captured.seq) {
            return;
        }
        self.context.metrics.emit(Event::FrameSent {
            peer: self.peer.to_string(),
            seq: captured.seq,
            tiles: tiles.len(),
            bytes: tiles.iter().map(Tile::wire_bytes).sum(),
            capture_to_encode_micros: encoded_at.0.saturating_sub(captured.captured_at.0),
            encode_micros: encoded_at.0.saturating_sub(started.0),
        });
    }
}

pub struct PixelInbox {
    context: Shared,
    peer: MachineName,
    feed: ViewFeed,
    decoded: Mutex<Option<Arc<Picture>>>,
}

impl PixelInbox {
    pub fn open(context: &Shared, peer: &MachineName, agreed: Agreed) -> Option<PixelInbox> {
        agreed.may_receive(Channel::Pixels).then(|| PixelInbox {
            context: context.clone(),
            peer: peer.clone(),
            feed: context.view_of(peer),
            decoded: Mutex::new(None),
        })
    }

    pub fn receive(&self, frame: PixelFrame) -> Result<(), CodecError> {
        let received_at = self.context.metrics.mono();
        let mut decoded = self.decoded.lock().unwrap_or_else(PoisonError::into_inner);
        let picture = Arc::new(Picture::decode(
            decoded.as_deref(),
            frame.width,
            frame.height,
            &frame.tiles,
        )?);
        *decoded = Some(Arc::clone(&picture));
        self.record_received(&frame, received_at);
        self.feed.send_replace(Some(Arc::new(Shown {
            picture,
            seq: frame.seq,
            echoes_marker: frame.echoes_marker,
            received_at,
        })));
        Ok(())
    }

    fn record_received(&self, frame: &PixelFrame, received_at: MonoMicros) {
        let now = self.context.metrics.mono();
        if sampled(frame.seq) {
            self.context.metrics.emit(Event::FrameReceived {
                peer: self.peer.to_string(),
                seq: frame.seq,
                tiles: frame.tiles.len(),
                decode_micros: now.0.saturating_sub(received_at.0),
            });
        }
        let echoed = frame
            .echoes_marker
            .and_then(|marker| Some((marker, self.context.marker_echoed(marker)?)));
        if let Some((marker, sent_at)) = echoed {
            self.context.metrics.emit(Event::InputEchoed {
                peer: self.peer.to_string(),
                marker,
                input_to_frame_micros: now.0.saturating_sub(sent_at.0),
            });
        }
    }
}
