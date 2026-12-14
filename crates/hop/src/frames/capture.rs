use std::sync::Arc;

use futures::{Stream, StreamExt, TryStreamExt};
use hop_codec::{BYTES_PER_PIXEL, Frame};
use hop_policy::Channel;
use hop_proto::MonoMicros;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, WatchStream};

use super::wire::{CapturedFrame, ClientMessage, DEMAND_SINCE, DaemonMessage, LocalInput};
use super::{Client, FrameSocketError, read_client, refuse, welcome, write_daemon};
use crate::context::Shared;
use crate::input::CaptureInput;
use crate::metrics::Event;
use crate::pixels::Captured;

const INPUT_QUEUE: usize = 1024;
const ROLE: &str = "capture";

pub async fn serve(context: Shared, client: Client) {
    let Client {
        version,
        reader,
        mut writer,
    } = client;
    if !context.policy.sends_to_anyone(Channel::Pixels) {
        return refuse(
            &context,
            writer,
            ROLE,
            "this machine's policy shows its screen to no machine",
        )
        .await;
    }
    if write_daemon(&mut writer, &welcome(version)).await.is_err() {
        return;
    }
    let (sender, inputs) = mpsc::channel(INPUT_QUEUE);
    let attachment = Attachment::new(&context, sender);
    context.metrics.emit(Event::FrameClientAttached {
        role: ROLE.to_owned(),
        peer: None,
    });
    tokio::select! {
        _ = read_frames(&context, reader) => {},
        () = write_to_capture(&context, ToCapture { version, writer, inputs }) => {},
    }
    drop(attachment);
}

struct Attachment {
    context: Shared,
    id: u64,
}

impl Attachment {
    fn new(context: &Shared, sender: mpsc::Sender<LocalInput>) -> Attachment {
        let id = context.next_link_id();
        context.attach_capture(CaptureInput { id, sender });
        Attachment {
            context: context.clone(),
            id,
        }
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.context.detach_capture(self.id);
    }
}

async fn read_frames(context: &Shared, reader: OwnedReadHalf) -> Result<(), FrameSocketError> {
    futures::stream::try_unfold(reader, |mut reader| async move {
        read_client(&mut reader)
            .await
            .map(|message| Some((message, reader)))
    })
    .try_for_each(|message| futures::future::ready(publish(context, message)))
    .await
}

fn publish(context: &Shared, message: ClientMessage) -> Result<(), FrameSocketError> {
    let ClientMessage::Frame(captured) = message else {
        return Ok(());
    };
    let received_at = context.metrics.mono();
    let seq = captured.seq;
    let echoes_marker = captured.echoes_marker;
    let captured_at = MonoMicros(received_at.0.saturating_sub(captured.age_micros));
    let frame = Arc::new(unpadded(captured)?);
    context.screen.send_replace(Some(Arc::new(Captured {
        frame,
        seq,
        captured_at,
        echoes_marker,
    })));
    Ok(())
}

fn unpadded(captured: CapturedFrame) -> Result<Frame, FrameSocketError> {
    let packed = captured.stride as usize == captured.width as usize * BYTES_PER_PIXEL;
    let frame = match packed {
        true => Frame::new(captured.width, captured.height, captured.pixels),
        false => Frame::from_strided(
            captured.width,
            captured.height,
            captured.stride as usize,
            &captured.pixels,
        ),
    };
    Ok(frame?)
}

struct ToCapture {
    version: u16,
    writer: OwnedWriteHalf,
    inputs: mpsc::Receiver<LocalInput>,
}

async fn write_to_capture(context: &Shared, to: ToCapture) {
    let until_inputs_close = ReceiverStream::new(to.inputs)
        .map(|input| Some(DaemonMessage::Input(input)))
        .chain(futures::stream::once(futures::future::ready(None)));
    let demand = match to.version >= DEMAND_SINCE {
        true => demand_changes(context).map(Some).boxed(),
        false => futures::stream::pending().boxed(),
    };
    let _ = futures::stream::select(until_inputs_close, demand)
        .take_while(|message| futures::future::ready(message.is_some()))
        .filter_map(futures::future::ready)
        .map(Ok)
        .try_fold(to.writer, |mut writer, message| async move {
            write_daemon(&mut writer, &message).await.map(|()| writer)
        })
        .await;
}

fn demand_changes(context: &Shared) -> impl Stream<Item = DaemonMessage> + Send + 'static {
    let context = context.clone();
    WatchStream::new(context.watched_links.subscribe()).map(move |watched_links| {
        let wanted = !watched_links.is_empty();
        context.metrics.emit(Event::CaptureDemand { wanted });
        DaemonMessage::Demand { wanted }
    })
}
