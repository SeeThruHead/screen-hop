use std::time::Duration;

use futures::future::BoxFuture;
use futures::{FutureExt, SinkExt, StreamExt, TryStreamExt};
use hop_policy::{Agreed, Channel, MachineName, Offer};
use hop_proto::{Flow, Hello, Incoming, Message, PROTOCOL_VERSION, Pong, Role, Session, secure};
use hop_wakeup::UnixMillis;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::context::{LinkHandle, Shared, WakeupSender};
use crate::input::{InputInbox, InputSender};
use crate::metrics::Event;
use crate::pixels::{PixelInbox, PixelSender, WatchedBy, WatchingReporter};
use crate::seat::PresenceReporter;
use crate::steer::{SteerInbox, SteerReplies, SteerSender};
use crate::{discovery, inbox, outbox};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct Route {
    pub kind: String,
    pub address: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionEnd {
    #[error("handshake did not finish in time")]
    Timeout,
    #[error(transparent)]
    Proto(#[from] hop_proto::ProtoError),
    #[error("machine key {0} is not in this machine's policy")]
    UnknownKey(String),
    #[error("peer broke the protocol: {0}")]
    Violation(String),
    #[error("peer closed the link")]
    Closed,
}

struct Channels {
    wakeup_in: Option<inbox::WakeupInbox>,
    wakeup_acks: Option<outbox::WakeupAcks>,
    pixels_in: Option<PixelInbox>,
    watched_by: Option<WatchedBy>,
    input_in: Option<InputInbox>,
    steer_in: Option<SteerInbox>,
    steer_replies: Option<SteerReplies>,
}

impl Channels {
    fn open(
        context: &Shared,
        peer: &MachineName,
        link: &LinkHandle,
        outgoing: &mpsc::Sender<Message>,
    ) -> Channels {
        let agreed = link.agreed;
        Channels {
            wakeup_in: inbox::WakeupInbox::open(context, peer, agreed, outgoing),
            wakeup_acks: outbox::WakeupAcks::open(context, peer, agreed),
            pixels_in: PixelInbox::open(context, peer, agreed),
            watched_by: WatchedBy::open(context, peer, agreed, link.id),
            input_in: InputInbox::open(context, peer, agreed),
            steer_in: SteerInbox::open(context, peer, agreed, outgoing),
            steer_replies: SteerReplies::open(context, peer, agreed, link.id),
        }
    }
}

pub async fn run<S>(context: Shared, stream: S, role: Role, route: Route) -> Result<(), SessionEnd>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let started = context.metrics.mono();
    let session = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        secure(stream, &context.me.identity, role),
    )
    .await
    .map_err(|_| SessionEnd::Timeout)??;
    let peer = identify(&context, &session)?;
    let (agreed, session) = greet(&context, &peer, session).await?;
    let handshake_micros = context.metrics.mono().0.saturating_sub(started.0);
    serve(context, peer, agreed, session, route, handshake_micros).await
}

fn identify(context: &Shared, session: &Session) -> Result<MachineName, SessionEnd> {
    match context.policy.machine_with_key(&session.remote) {
        Some(peer) => Ok(peer.clone()),
        None => {
            context.metrics.emit(Event::PeerRefused {
                key: session.remote.encode(),
                reason: "not in policy".to_owned(),
            });
            Err(SessionEnd::UnknownKey(session.remote.encode()))
        }
    }
}

async fn greet(
    context: &Shared,
    peer: &MachineName,
    session: Session,
) -> Result<(Agreed, Session), SessionEnd> {
    let grant = context.policy.grant_for(peer);
    let Session {
        remote,
        handshake_hash,
        incoming,
        mut outgoing,
    } = session;
    outgoing
        .send(Message::Hello(Hello {
            protocol: PROTOCOL_VERSION,
            name: context.me.name.clone(),
            offer: Offer::from(grant),
            candidates: discovery::my_candidates(&context.listen),
        }))
        .await?;
    let (first, incoming) = tokio::time::timeout(HANDSHAKE_TIMEOUT, incoming.into_future())
        .await
        .map_err(|_| SessionEnd::Timeout)?;
    let hello = check_hello(peer, first)?;
    discovery::learn_from_hello(context, peer, &hello.candidates);
    Ok((
        Agreed::negotiate(grant, hello.offer),
        Session {
            remote,
            handshake_hash,
            incoming,
            outgoing,
        },
    ))
}

fn check_hello(
    peer: &MachineName,
    first: Option<Result<Message, hop_proto::ProtoError>>,
) -> Result<Hello, SessionEnd> {
    match first {
        None => Err(SessionEnd::Closed),
        Some(Err(error)) => Err(SessionEnd::Proto(error)),
        Some(Ok(Message::Hello(hello))) if hello.name != *peer => Err(SessionEnd::Violation(
            format!("key belongs to {peer} but it said it is {}", hello.name),
        )),
        Some(Ok(Message::Hello(hello))) if hello.protocol != PROTOCOL_VERSION => {
            Err(SessionEnd::Violation(format!(
                "protocol {} is not {PROTOCOL_VERSION}",
                hello.protocol
            )))
        }
        Some(Ok(Message::Hello(hello))) => Ok(hello),
        Some(Ok(_)) => Err(SessionEnd::Violation(
            "first message was not Hello".to_owned(),
        )),
    }
}

async fn serve(
    context: Shared,
    peer: MachineName,
    agreed: Agreed,
    session: Session,
    route: Route,
    handshake_micros: u64,
) -> Result<(), SessionEnd> {
    let (outgoing, queue) = mpsc::channel::<Message>(256);
    let link = LinkHandle {
        id: context.next_link_id(),
        kind: route.kind.clone(),
        address: route.address.clone(),
        agreed,
        wakeup: WakeupSender::open(agreed, &outgoing),
        input: InputSender::open(agreed, &outgoing),
        steer: SteerSender::open(agreed, &outgoing),
        since: UnixMillis::now(),
    };
    let background = Background::start(BackgroundTasks {
        writer: Writer {
            wire: session.outgoing,
            queue,
            pixels: PixelSender::open(&context, &peer, agreed, link.id),
        },
        pinger: ping_forever(context.clone(), outgoing.clone()).boxed(),
        watching: WatchingReporter::open(&context, &peer, agreed, &outgoing),
        presence: PresenceReporter::open(&context, agreed, &outgoing),
    });
    let channels = Channels::open(&context, &peer, &link, &outgoing);
    let registration = Registration::new(&context, &peer, link);
    context.metrics.emit(Event::LinkUp {
        peer: peer.to_string(),
        kind: route.kind.clone(),
        address: route.address.clone(),
        handshake_micros,
        outbound: agreed.outbound().to_string(),
        inbound: agreed.inbound().to_string(),
    });
    outbox::link_up(&context, &peer);
    let ended = read_until_end(&context, &peer, &channels, &outgoing, session.incoming).await;
    drop(registration);
    drop(background);
    context.metrics.emit(Event::LinkDown {
        peer: peer.to_string(),
        kind: route.kind,
        reason: ended
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_else(|| "closed".to_owned()),
    });
    ended
}

struct Registration {
    context: Shared,
    peer: MachineName,
    link_id: u64,
}

impl Registration {
    fn new(context: &Shared, peer: &MachineName, link: LinkHandle) -> Registration {
        let link_id = link.id;
        context.register(peer, link);
        Registration {
            context: context.clone(),
            peer: peer.clone(),
            link_id,
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.context.unregister(&self.peer, self.link_id);
    }
}

struct Background {
    _running: JoinSet<()>,
}

struct BackgroundTasks {
    writer: Writer,
    pinger: BoxFuture<'static, ()>,
    watching: Option<WatchingReporter>,
    presence: Option<PresenceReporter>,
}

impl Background {
    fn start(tasks: BackgroundTasks) -> Background {
        let watching = tasks
            .watching
            .map(|reporter| reporter.report_forever().boxed());
        let presence = tasks
            .presence
            .map(|reporter| reporter.report_forever().boxed());
        Background {
            _running: [tasks.writer.write_forever().boxed(), tasks.pinger]
                .into_iter()
                .chain(watching)
                .chain(presence)
                .collect(),
        }
    }
}

struct Writer {
    wire: hop_proto::Outgoing,
    queue: mpsc::Receiver<Message>,
    pixels: Option<PixelSender>,
}

impl Writer {
    async fn write_forever(self) {
        let queued = tokio_stream::wrappers::ReceiverStream::new(self.queue);
        let screen = match self.pixels {
            Some(pixels) => pixels.frames().boxed(),
            None => futures::stream::pending().boxed(),
        };
        let queued_first = |_: &mut ()| futures::stream::PollNext::Left;
        let _ = futures::stream::select_with_strategy(queued, screen, queued_first)
            .map(Ok::<_, hop_proto::ProtoError>)
            .try_fold(self.wire, |mut wire, message| async move {
                wire.send(message).await.map(|()| wire)
            })
            .await;
    }
}

async fn ping_forever(context: Shared, outgoing: mpsc::Sender<Message>) {
    tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(PING_EVERY))
        .enumerate()
        .take_while(|(nonce, _)| {
            let sent = outgoing
                .try_send(Message::Ping(hop_proto::Ping {
                    nonce: u64::try_from(*nonce).unwrap_or(u64::MAX),
                    sent_at: context.metrics.mono(),
                }))
                .is_ok();
            futures::future::ready(sent)
        })
        .for_each(|_| futures::future::ready(()))
        .await;
}

async fn read_until_end(
    context: &Shared,
    peer: &MachineName,
    channels: &Channels,
    outgoing: &mpsc::Sender<Message>,
    incoming: Incoming,
) -> Result<(), SessionEnd> {
    let outcome = incoming
        .map_err(SessionEnd::Proto)
        .try_for_each(|message| dispatch(context, peer, channels, outgoing, message))
        .await;
    match outcome {
        Err(SessionEnd::Closed) | Ok(()) => Ok(()),
        Err(SessionEnd::Violation(reason)) => {
            context.metrics.emit(Event::ProtocolViolation {
                peer: peer.to_string(),
                reason: reason.clone(),
            });
            Err(SessionEnd::Violation(reason))
        }
        Err(other) => Err(other),
    }
}

async fn dispatch(
    context: &Shared,
    peer: &MachineName,
    channels: &Channels,
    outgoing: &mpsc::Sender<Message>,
    message: Message,
) -> Result<(), SessionEnd> {
    match (message.flow(), message) {
        (Flow::Control, Message::Ping(ping)) => {
            let _ = outgoing.try_send(Message::Pong(Pong {
                nonce: ping.nonce,
                ping_sent_at: ping.sent_at,
                received_at: context.metrics.mono(),
            }));
            Ok(())
        }
        (Flow::Control, Message::Pong(pong)) => {
            context.metrics.emit(Event::RoundTrip {
                peer: peer.to_string(),
                micros: context.metrics.mono().0.saturating_sub(pong.ping_sent_at.0),
            });
            Ok(())
        }
        (Flow::Control, Message::Bye) => Err(SessionEnd::Closed),
        (_, Message::Wakeup(wakeup)) => channels
            .wakeup_in
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Wakeup))
            .map(|inbox| inbox.receive(wakeup)),
        (_, Message::WakeupAck(ack)) => channels
            .wakeup_acks
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Wakeup))
            .map(|acks| acks.acked(ack)),
        (_, Message::PixelFrame(frame)) => channels
            .pixels_in
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Pixels))?
            .receive(frame)
            .map_err(|error| SessionEnd::Violation(format!("undecodable frame: {error}"))),
        (_, Message::ViewerWatching(said)) => channels
            .watched_by
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Pixels))
            .map(|watched_by| watched_by.receive(said)),
        (_, Message::InputEvent(event)) => {
            channels
                .input_in
                .as_ref()
                .ok_or_else(|| not_agreed(Channel::Input))?
                .receive(event)
                .await;
            Ok(())
        }
        (_, Message::Steer(steer)) => channels
            .steer_in
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Steer))
            .map(|inbox| inbox.receive(steer)),
        (_, Message::SteerDone(done)) => channels
            .steer_replies
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Steer))
            .map(|replies| replies.done(done)),
        (_, Message::Presence(presence)) => channels
            .steer_replies
            .as_ref()
            .ok_or_else(|| not_agreed(Channel::Steer))
            .map(|replies| replies.presence(presence)),
        (_, Message::Hello(_)) => Err(SessionEnd::Violation("Hello sent twice".to_owned())),
        (_, other) => Err(SessionEnd::Violation(format!("unexpected {other:?}"))),
    }
}

fn not_agreed(channel: Channel) -> SessionEnd {
    SessionEnd::Violation(format!("{} is not open on this link", channel.name()))
}
