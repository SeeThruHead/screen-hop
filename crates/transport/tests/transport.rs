#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use futures::FutureExt;
use futures::future::BoxFuture;
use hop_transport::{
    Backend, Candidate, LinkKind, LocalInterface, classify, dial_best, dial_faster, ranked,
};
use proptest::prelude::*;
use tokio::io::DuplexStream;

fn interface(
    name: &str,
    address: &str,
    prefix_len: u8,
    driver: Option<&str>,
    speed: Option<u32>,
) -> LocalInterface {
    LocalInterface {
        name: name.to_owned(),
        address: address.parse().unwrap(),
        prefix_len,
        driver: driver.map(str::to_owned),
        speed_mbps: speed,
    }
}

fn sthdev_interfaces() -> Vec<LocalInterface> {
    vec![
        interface(
            "thunderbolt0",
            "169.254.10.1",
            16,
            Some("thunderbolt-net"),
            Some(20_000),
        ),
        interface("enx001122", "10.42.0.1", 24, Some("cdc_ncm"), Some(5_000)),
        interface("eno1", "192.168.0.50", 24, Some("igc"), Some(2_500)),
        interface("tailscale0", "100.100.1.2", 32, None, None),
    ]
}

fn address(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

#[test]
fn interfaces_are_classified_by_name_driver_and_address() {
    let ip = |text: &str| -> IpAddr { text.parse().unwrap() };
    assert_eq!(
        classify("thunderbolt0", ip("169.254.1.1"), None),
        LinkKind::ThunderboltBridge
    );
    assert_eq!(
        classify("bridge0", ip("169.254.1.1"), None),
        LinkKind::ThunderboltBridge
    );
    assert_eq!(
        classify("enp9s0", ip("169.254.1.1"), Some("thunderbolt-net")),
        LinkKind::ThunderboltBridge
    );
    assert_eq!(
        classify("enx1", ip("10.0.0.1"), Some("cdc_ether")),
        LinkKind::UsbNet
    );
    assert_eq!(
        classify("enx2", ip("10.0.0.1"), Some("r8152")),
        LinkKind::Lan
    );
    assert_eq!(
        classify("tailscale0", ip("100.101.1.1"), None),
        LinkKind::Tailnet
    );
    assert_eq!(classify("utun4", ip("100.64.0.9"), None), LinkKind::Tailnet);
    assert_eq!(classify("lo", ip("127.0.0.1"), None), LinkKind::Loopback);
}

#[test]
fn the_fastest_link_comes_first() {
    let order: Vec<LinkKind> = ranked(
        &[
            address("100.100.9.9:49380"),
            address("192.168.0.29:49380"),
            address("10.42.0.2:49380"),
            address("169.254.10.2:49380"),
        ],
        &sthdev_interfaces(),
    )
    .into_iter()
    .map(|candidate| candidate.kind)
    .collect();
    assert_eq!(
        order,
        vec![
            LinkKind::ThunderboltBridge,
            LinkKind::UsbNet,
            LinkKind::Lan,
            LinkKind::Tailnet
        ]
    );
}

#[test]
fn an_address_outside_every_subnet_is_routed_lan_unless_it_is_tailnet() {
    let far = Candidate::for_address(address("8.8.8.8:1"), &sthdev_interfaces());
    let tail = Candidate::for_address(address("100.70.0.1:1"), &[]);
    assert_eq!(far.kind, LinkKind::Lan);
    assert_eq!(tail.kind, LinkKind::Tailnet);
}

struct FakeNetwork {
    up: HashSet<SocketAddr>,
    tried: Arc<std::sync::Mutex<Vec<SocketAddr>>>,
}

impl Backend for FakeNetwork {
    type Stream = DuplexStream;

    fn connect(&self, candidate: Candidate) -> BoxFuture<'static, std::io::Result<DuplexStream>> {
        let is_up = self.up.contains(&candidate.address);
        let tried = Arc::clone(&self.tried);
        async move {
            tried.lock().unwrap().push(candidate.address);
            match is_up {
                true => Ok(tokio::io::duplex(64).0),
                false => Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    "down",
                )),
            }
        }
        .boxed()
    }
}

fn network(up: &[&str]) -> FakeNetwork {
    FakeNetwork {
        up: up.iter().map(|text| address(text)).collect(),
        tried: Arc::default(),
    }
}

fn all_four() -> Vec<Candidate> {
    ranked(
        &[
            address("169.254.10.2:49380"),
            address("10.42.0.2:49380"),
            address("192.168.0.29:49380"),
            address("100.100.9.9:49380"),
        ],
        &sthdev_interfaces(),
    )
}

#[tokio::test]
async fn dialing_falls_over_to_the_next_fastest_link_that_is_up() {
    let backend = network(&["192.168.0.29:49380", "100.100.9.9:49380"]);
    let (chosen, _) = dial_best(&backend, &all_four()).await.unwrap();
    assert_eq!(chosen.kind, LinkKind::Lan);
    assert_eq!(backend.tried.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn dialing_fails_with_the_last_reason_when_nothing_is_up() {
    let error = dial_best(&network(&[]), &all_four()).await.err().unwrap();
    assert!(error.to_string().contains("100.100.9.9:49380"));
}

#[tokio::test]
async fn a_faster_link_coming_up_is_found_and_slower_ones_are_never_tried() {
    let backend = network(&["169.254.10.2:49380", "100.100.9.9:49380"]);
    let candidates = all_four();
    let current = candidates[2];
    let (upgrade, _) = dial_faster(&backend, &candidates, &current).await.unwrap();
    assert_eq!(upgrade.kind, LinkKind::ThunderboltBridge);
    let slowest = candidates[3];
    assert!(
        dial_faster(&backend, &candidates, &candidates[0])
            .await
            .is_none()
    );
    assert!(!backend.tried.lock().unwrap().contains(&slowest.address));
}

fn any_address() -> impl Strategy<Value = SocketAddr> {
    prop_oneof![
        (0u8..4, 1u16..4).prop_map(|(host, port)| address(&format!("169.254.10.{host}:{port}"))),
        (0u8..4, 1u16..4).prop_map(|(host, port)| address(&format!("10.42.0.{host}:{port}"))),
        (0u8..4, 1u16..4).prop_map(|(host, port)| address(&format!("192.168.0.{host}:{port}"))),
        (0u8..4, 1u16..4).prop_map(|(host, port)| address(&format!("100.100.0.{host}:{port}"))),
        (0u8..4, 1u16..4).prop_map(|(host, port)| address(&format!("8.8.4.{host}:{port}"))),
    ]
}

proptest! {
    #[test]
    fn ranking_is_sorted_and_keeps_each_address_once(addresses in proptest::collection::vec(any_address(), 0..30)) {
        let candidates = ranked(&addresses, &sthdev_interfaces());
        let unique: HashSet<SocketAddr> = addresses.iter().copied().collect();
        prop_assert_eq!(candidates.len(), unique.len());
        prop_assert!(candidates.windows(2).all(|pair| !pair[1].is_faster_than(&pair[0])));
    }
}
