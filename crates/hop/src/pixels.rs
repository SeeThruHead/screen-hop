use std::sync::{Arc, Mutex, PoisonError};

use futures::stream::BoxStream;
use futures::{Stream, StreamExt, TryStreamExt};
use hop_codec::{CodecError, Frame, Picture, Tile, encode};
use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{Message, MonoMicros, PixelFrame, ViewerWatching};
use tokio::sync::mpsc;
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
    link_id: u64,
}

impl PixelSender {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        link_id: u64,
    ) -> Option<PixelSender> {
        agreed.may_send(Channel::Pixels).then(|| PixelSender {
            context: context.clone(),
            peer: peer.clone(),
            link_id,
        })
    }

    pub fn frames(self) -> impl Stream<Item = Message> + Send + 'static {
        let captures = futures::stream::unfold(
            (self.clone(), self.wakes()),
            |(sender, mut wakes)| async move {
                wakes.next().await?;
                Some((sender.wanted_capture(), (sender, wakes)))
            },
        )
        .filter_map(futures::future::ready);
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

    fn wakes(&self) -> BoxStream<'static, ()> {
        let captured = WatchStream::new(self.context.screen.subscribe()).map(|_| ());
        let watched = WatchStream::new(self.context.watched_links.subscribe()).map(|_| ());
        futures::stream::select(captured, watched).boxed()
    }

    fn wanted_capture(&self) -> Option<Arc<Captured>> {
        self.context
            .link_is_watched(self.link_id)
            .then(|| self.context.screen.borrow().clone())
            .flatten()
    }

    async fn frame_message(
        &self,
        last_sent: Option<Arc<Captured>>,
        captured: Arc<Captured>,
    ) -> Option<Message> {
        let already_sent = last_sent
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, &captured));
        if already_sent {
            return None;
        }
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

pub struct WatchedBy {
    context: Shared,
    peer: MachineName,
    link_id: u64,
}

impl WatchedBy {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        link_id: u64,
    ) -> Option<WatchedBy> {
        agreed.may_send(Channel::Pixels).then(|| WatchedBy {
            context: context.clone(),
            peer: peer.clone(),
            link_id,
        })
    }

    pub fn receive(&self, said: ViewerWatching) {
        if self.context.peer_watches_link(self.link_id, said.watching) {
            self.context.metrics.emit(Event::PeerWatching {
                peer: self.peer.to_string(),
                watching: said.watching,
            });
        }
    }
}

impl Drop for WatchedBy {
    fn drop(&mut self) {
        self.context.peer_watches_link(self.link_id, false);
    }
}

pub struct WatchingReporter {
    context: Shared,
    peer: MachineName,
    outgoing: mpsc::Sender<Message>,
}

impl WatchingReporter {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        outgoing: &mpsc::Sender<Message>,
    ) -> Option<WatchingReporter> {
        agreed
            .may_receive(Channel::Pixels)
            .then(|| WatchingReporter {
                context: context.clone(),
                peer: peer.clone(),
                outgoing: outgoing.clone(),
            })
    }

    pub async fn report_forever(self) {
        let WatchingReporter {
            context,
            peer,
            outgoing,
        } = self;
        let _ = WatchStream::new(context.viewers.subscribe())
            .map(|viewers| {
                Ok::<_, mpsc::error::SendError<Message>>(Message::ViewerWatching(ViewerWatching {
                    watching: viewers.contains_key(&peer),
                }))
            })
            .try_for_each(|message| outgoing.send(message))
            .await;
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
