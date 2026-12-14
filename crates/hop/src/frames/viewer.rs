use std::sync::Arc;

use futures::{StreamExt, TryStreamExt};
use hop_policy::{Channel, MachineName};
use hop_proto::InputEvent;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio_stream::wrappers::WatchStream;

use super::wire::{ClientMessage, DaemonMessage, LinkState, LocalInput, TileBatch};
use super::{Client, read_client, refuse, welcome, write_daemon};
use crate::context::Shared;
use crate::metrics::Event;
use crate::pixels::{Shown, sampled};

const ROLE: &str = "viewer";

enum ViewUpdate {
    Link(LinkState),
    Shown(Arc<Shown>),
}

pub async fn serve(context: Shared, peer: String, client: Client) {
    let Client {
        version,
        reader,
        mut writer,
    } = client;
    let watchable = MachineName::parse(&peer)
        .ok()
        .filter(|peer| context.policy.may_receive_from(peer, Channel::Pixels));
    let Some(peer) = watchable else {
        let reason = format!("this machine's policy does not receive pixels from {peer}");
        return refuse(&context, writer, ROLE, reason).await;
    };
    if write_daemon(&mut writer, &welcome(version)).await.is_err() {
        return;
    }
    context.metrics.emit(Event::FrameClientAttached {
        role: ROLE.to_owned(),
        peer: Some(peer.to_string()),
    });
    let attachment = Attachment::new(&context, &peer);
    tokio::select! {
        () = forward_input(&context, &peer, reader) => {},
        () = stream_view(&context, &peer, writer) => {},
    }
    drop(attachment);
}

struct Attachment {
    context: Shared,
    peer: MachineName,
}

impl Attachment {
    fn new(context: &Shared, peer: &MachineName) -> Attachment {
        context.viewer_attached(peer);
        Attachment {
            context: context.clone(),
            peer: peer.clone(),
        }
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.context.viewer_detached(&self.peer);
    }
}

fn link_state(context: &Shared, peer: &MachineName) -> LinkState {
    context
        .link_to(peer)
        .map(|link| LinkState {
            up: true,
            pixels: link.agreed.may_receive(Channel::Pixels),
            input: link.input.is_some(),
        })
        .unwrap_or(LinkState {
            up: false,
            pixels: false,
            input: false,
        })
}

async fn stream_view(context: &Shared, peer: &MachineName, writer: OwnedWriteHalf) {
    let links = WatchStream::new(context.links_changed.subscribe())
        .map(|_| ViewUpdate::Link(link_state(context, peer)));
    let pictures = WatchStream::new(context.view_of(peer).subscribe())
        .filter_map(futures::future::ready)
        .map(ViewUpdate::Shown);
    let _ = futures::stream::select(links, pictures)
        .map(Ok)
        .try_fold(
            (writer, None::<Arc<Shown>>),
            |(writer, last), update| async move {
                match update {
                    ViewUpdate::Link(state) => send(writer, &DaemonMessage::Link(state))
                        .await
                        .map(|w| (w, last)),
                    ViewUpdate::Shown(shown) => deliver(context, peer, writer, last, shown).await,
                }
            },
        )
        .await;
}

async fn send(
    mut writer: OwnedWriteHalf,
    message: &DaemonMessage,
) -> std::io::Result<OwnedWriteHalf> {
    write_daemon(&mut writer, message).await.map(|()| writer)
}

async fn deliver(
    context: &Shared,
    peer: &MachineName,
    writer: OwnedWriteHalf,
    last: Option<Arc<Shown>>,
    shown: Arc<Shown>,
) -> std::io::Result<(OwnedWriteHalf, Option<Arc<Shown>>)> {
    let Some(batch) = batch_since(context, last.as_deref(), &shown) else {
        return Ok((writer, last));
    };
    let tiles = batch.tiles.len();
    let writer = send(writer, &DaemonMessage::Tiles(batch)).await?;
    if sampled(shown.seq) {
        context.metrics.emit(Event::FrameDelivered {
            peer: peer.to_string(),
            seq: shown.seq,
            tiles,
            receive_to_deliver_micros: context.metrics.mono().0.saturating_sub(shown.received_at.0),
        });
    }
    Ok((writer, Some(shown)))
}

fn batch_since(context: &Shared, last: Option<&Shown>, shown: &Shown) -> Option<TileBatch> {
    let earlier = last.map(|last| last.picture.as_ref());
    let tiles = shown.picture.changed_since(earlier);
    let marker_is_new = last.is_none_or(|last| last.echoes_marker != shown.echoes_marker);
    if tiles.is_empty() && !marker_is_new {
        return None;
    }
    let grid = shown.picture.grid();
    Some(TileBatch {
        seq: shown.seq,
        echoes_marker: shown.echoes_marker,
        received_age_micros: context.metrics.mono().0.saturating_sub(shown.received_at.0),
        width: grid.width(),
        height: grid.height(),
        full: earlier.is_none_or(|earlier| earlier.grid() != grid),
        tiles,
    })
}

async fn forward_input(context: &Shared, peer: &MachineName, reader: OwnedReadHalf) {
    futures::stream::unfold(reader, |mut reader| async move {
        read_client(&mut reader)
            .await
            .ok()
            .map(|message| (message, reader))
    })
    .filter_map(|message| {
        futures::future::ready(match message {
            ClientMessage::Input(input) => Some(input),
            _ => None,
        })
    })
    .enumerate()
    .for_each(|(seq, input)| send_input(context, peer, seq as u64, input))
    .await;
}

async fn send_input(context: &Shared, peer: &MachineName, seq: u64, input: LocalInput) {
    let Some(sender) = context.link_to(peer).and_then(|link| link.input) else {
        return context.metrics.emit(Event::InputDiscarded {
            peer: peer.to_string(),
            reason: "no link to this machine carries input".to_owned(),
        });
    };
    let sent_at = context.metrics.mono();
    if let Some(marker) = input.marker {
        context.marker_sent(marker, sent_at);
    }
    let sent = sender
        .send(InputEvent {
            seq,
            sent_at,
            marker: input.marker,
            kind: input.kind,
        })
        .await;
    let event = match sent {
        true => Event::InputSent {
            peer: peer.to_string(),
            seq,
            marker: input.marker,
        },
        false => Event::InputDiscarded {
            peer: peer.to_string(),
            reason: "the link closed while sending".to_owned(),
        },
    };
    let worth_a_line = !sent || input.marker.is_some();
    if worth_a_line {
        context.metrics.emit(event);
    }
}
