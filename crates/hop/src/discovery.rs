use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use hop_policy::MachineName;
use hop_transport::{
    BEACON_BYTES, Beacon, InterfaceSource, KeyFingerprint, SystemInterfaces, beacon_routes,
};
use tokio::net::UdpSocket;
use tokio_stream::wrappers::IntervalStream;

use crate::context::Shared;
use crate::metrics::Event;

const ANNOUNCE_EVERY: Duration = Duration::from_secs(2);
const BEACON_LIFETIME: Duration = Duration::from_secs(30);
const HELLO_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
pub struct BeaconOptions {
    pub port: u16,
    pub also_to: Vec<SocketAddr>,
}

pub async fn run(context: Shared, options: BeaconOptions, listening_port: u16) {
    let socket = match UdpSocket::bind(("0.0.0.0", options.port)).await {
        Ok(socket) => Arc::new(socket),
        Err(error) => {
            return context.metrics.emit(Event::DiscoveryOff {
                reason: format!("cannot listen for beacons on {}: {error}", options.port),
            });
        }
    };
    let beacon = Beacon {
        fingerprint: KeyFingerprint::of(&context.me.identity.public()),
        port: listening_port,
    };
    tokio::join!(
        listen_forever(context.clone(), Arc::clone(&socket), beacon.fingerprint),
        announce_forever(socket, beacon, options),
    );
}

async fn announce_forever(socket: Arc<UdpSocket>, beacon: Beacon, options: BeaconOptions) {
    IntervalStream::new(tokio::time::interval(ANNOUNCE_EVERY))
        .for_each(|_| announce_once(Arc::clone(&socket), beacon, options.clone()))
        .await;
}

async fn announce_once(socket: Arc<UdpSocket>, beacon: Beacon, options: BeaconOptions) {
    let bytes = beacon.encode();
    announce_on_cables(bytes, options.port).await;
    futures::future::join_all(
        options
            .also_to
            .iter()
            .map(|target| socket.send_to(&bytes, *target)),
    )
    .await;
}

async fn announce_on_cables(bytes: [u8; BEACON_BYTES], port: u16) {
    let routes = beacon_routes(&SystemInterfaces.interfaces(), port);
    futures::future::join_all(routes.into_iter().map(|route| async move {
        let socket = UdpSocket::bind(SocketAddr::new(route.from, 0)).await.ok()?;
        socket.set_broadcast(true).ok()?;
        socket.send_to(&bytes, route.to).await.ok()
    }))
    .await;
}

async fn listen_forever(context: Shared, socket: Arc<UdpSocket>, mine: KeyFingerprint) {
    futures::stream::unfold(socket, |socket| async move {
        let heard = receive(&socket).await;
        Some((heard, socket))
    })
    .filter_map(futures::future::ready)
    .filter(|(beacon, _)| futures::future::ready(beacon.fingerprint != mine))
    .for_each(|(beacon, sender)| {
        heard(&context, beacon, sender);
        futures::future::ready(())
    })
    .await;
}

async fn receive(socket: &UdpSocket) -> Option<(Beacon, SocketAddr)> {
    let mut buffer = [0u8; 64];
    let (length, sender) = socket.recv_from(&mut buffer).await.ok()?;
    Beacon::parse(&buffer[..length]).map(|beacon| (beacon, sender))
}

fn heard(context: &Shared, beacon: Beacon, sender: SocketAddr) {
    let known = context
        .policy
        .machines()
        .find(|(_, key)| KeyFingerprint::of(key) == beacon.fingerprint)
        .map(|(name, _)| name.clone());
    if let Some(peer) = known {
        learn(
            context,
            &peer,
            &[beacon.candidate_from(sender)],
            Source::Beacon,
        );
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Source {
    Beacon,
    Hello,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Beacon => "beacon",
            Source::Hello => "hello",
        }
    }

    fn lifetime(self) -> Duration {
        match self {
            Source::Beacon => BEACON_LIFETIME,
            Source::Hello => HELLO_LIFETIME,
        }
    }
}

pub fn learn(context: &Shared, peer: &MachineName, addresses: &[SocketAddr], source: Source) {
    context
        .learn_addresses(peer, addresses, source.lifetime())
        .into_iter()
        .for_each(|address| {
            context.metrics.emit(Event::PeerDiscovered {
                peer: peer.to_string(),
                address: address.to_string(),
                via: source.name().to_owned(),
            });
        });
}

pub fn learn_from_hello(context: &Shared, peer: &MachineName, candidates: &[String]) {
    let addresses: Vec<SocketAddr> = candidates
        .iter()
        .filter_map(|candidate| candidate.parse().ok())
        .collect();
    learn(context, peer, &addresses, Source::Hello);
}

pub fn my_candidates(listen: &str) -> Vec<String> {
    let Ok(bound) = listen.parse::<SocketAddr>() else {
        return Vec::new();
    };
    if !bound.ip().is_unspecified() {
        return vec![bound.to_string()];
    }
    SystemInterfaces
        .interfaces()
        .into_iter()
        .map(|interface| interface.address)
        .filter(|address| dialable_from_elsewhere(*address))
        .map(|address| SocketAddr::new(address, bound.port()).to_string())
        .collect()
}

fn dialable_from_elsewhere(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => !v4.is_loopback(),
        IpAddr::V6(v6) => !v6.is_loopback() && !v6.is_unicast_link_local(),
    }
}
