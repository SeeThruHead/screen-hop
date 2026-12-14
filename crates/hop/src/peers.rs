use std::net::SocketAddr;
use std::time::Duration;

use futures::StreamExt;
use hop_policy::MachineName;
use hop_proto::Role;
use hop_transport::{
    Candidate, InterfaceSource, SystemInterfaces, Tcp, dial_best, dial_faster, ranked, resolve,
};
use tokio::net::TcpStream;

use crate::context::Shared;
use crate::metrics::Event;
use crate::session::{self, Route};

const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(3);
const RETRY_AFTER: Duration = Duration::from_secs(2);
const PROBE_FASTER_EVERY: Duration = Duration::from_secs(5);

enum PeerState {
    Dial,
    Run(Candidate, TcpStream),
    Wait(Duration),
}

pub fn wanted(context: &Shared) -> Vec<MachineName> {
    context
        .policy
        .machines()
        .map(|(name, _)| name.clone())
        .filter(|name| !context.policy.grant_for(name).is_nothing())
        .collect()
}

fn dials(context: &Shared, peer: &MachineName) -> bool {
    let has_reach = !context.policy.reach_of(peer).is_empty();
    let lower_key_dials = context
        .policy
        .key_of(peer)
        .is_some_and(|key| context.me.identity.public() < *key);
    has_reach || lower_key_dials
}

pub async fn hold(context: Shared, peer: MachineName) {
    futures::stream::unfold(PeerState::Dial, |state| {
        let context = context.clone();
        let peer = peer.clone();
        async move { Some(((), step(&context, &peer, state).await)) }
    })
    .for_each(|()| futures::future::ready(()))
    .await;
}

async fn step(context: &Shared, peer: &MachineName, state: PeerState) -> PeerState {
    match state {
        PeerState::Wait(delay) => {
            tokio::time::sleep(delay).await;
            PeerState::Dial
        }
        PeerState::Dial => dial(context, peer).await,
        PeerState::Run(candidate, stream) => run(context, peer, candidate, stream).await,
    }
}

async fn candidates(context: &Shared, peer: &MachineName) -> Vec<Candidate> {
    let addresses: Vec<SocketAddr> = resolve(context.policy.reach_of(peer))
        .await
        .into_iter()
        .chain(context.discovered_addresses(peer))
        .collect();
    ranked(&addresses, &SystemInterfaces.interfaces())
}

async fn dial(context: &Shared, peer: &MachineName) -> PeerState {
    if context.link_to(peer).is_some() {
        return PeerState::Wait(RETRY_AFTER);
    }
    if !dials(context, peer) {
        return PeerState::Wait(RETRY_AFTER);
    }
    let backend = Tcp {
        attempt_timeout: ATTEMPT_TIMEOUT,
    };
    match dial_best(&backend, &candidates(context, peer).await).await {
        Ok((candidate, stream)) => PeerState::Run(candidate, stream),
        Err(_) => PeerState::Wait(RETRY_AFTER),
    }
}

async fn run(
    context: &Shared,
    peer: &MachineName,
    candidate: Candidate,
    stream: TcpStream,
) -> PeerState {
    let route = Route {
        kind: candidate.kind.to_string(),
        address: candidate.address.to_string(),
    };
    let session = session::run(context.clone(), stream, Role::Initiator, route);
    tokio::select! {
        _ = session => PeerState::Wait(RETRY_AFTER),
        (faster, stream) = find_faster(context, peer, candidate) => {
            context.metrics.emit(Event::LinkUpgraded {
                peer: peer.to_string(),
                from: candidate.kind.to_string(),
                to: faster.kind.to_string(),
            });
            PeerState::Run(faster, stream)
        }
    }
}

async fn find_faster(
    context: &Shared,
    peer: &MachineName,
    current: Candidate,
) -> (Candidate, TcpStream) {
    let context = context.clone();
    let peer = peer.clone();
    let found = tokio_stream::wrappers::IntervalStream::new(tokio::time::interval_at(
        tokio::time::Instant::now() + PROBE_FASTER_EVERY,
        PROBE_FASTER_EVERY,
    ))
    .then(move |_| probe_faster(context.clone(), peer.clone(), current))
    .filter_map(futures::future::ready)
    .boxed()
    .next()
    .await;
    match found {
        Some(faster) => faster,
        None => futures::future::pending().await,
    }
}

async fn probe_faster(
    context: Shared,
    peer: MachineName,
    current: Candidate,
) -> Option<(Candidate, TcpStream)> {
    let backend = Tcp {
        attempt_timeout: ATTEMPT_TIMEOUT,
    };
    let candidates = candidates(&context, &peer).await;
    dial_faster(&backend, &candidates, &current).await
}
