#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;

use hop_policy::MachineKey;
use hop_transport::{Beacon, KeyFingerprint, LocalInterface, beacon_routes};
use proptest::prelude::*;

fn interface(name: &str, address: &str, prefix_len: u8, driver: Option<&str>) -> LocalInterface {
    LocalInterface {
        name: name.to_owned(),
        address: address.parse().unwrap(),
        prefix_len,
        driver: driver.map(str::to_owned),
        speed_mbps: None,
    }
}

fn key(byte: u8) -> MachineKey {
    MachineKey::from_bytes([byte; 32])
}

#[test]
fn a_beacon_carries_only_a_fingerprint_and_a_port() {
    let beacon = Beacon {
        fingerprint: KeyFingerprint::of(&key(1)),
        port: 49380,
    };
    let bytes = beacon.encode();
    assert_eq!(bytes.len(), 23);
    assert_eq!(&bytes[..5], b"HOPB\x01");
    assert_eq!(&bytes[21..], &49380u16.to_be_bytes());
    assert!(!bytes.windows(32).any(|window| window == key(1).as_bytes()));
    assert_eq!(Beacon::parse(&bytes), Some(beacon));
}

#[test]
fn different_keys_have_different_fingerprints() {
    assert_ne!(KeyFingerprint::of(&key(1)), KeyFingerprint::of(&key(2)));
    assert_eq!(KeyFingerprint::of(&key(3)), KeyFingerprint::of(&key(3)));
}

#[test]
fn malformed_beacons_are_ignored() {
    let good = Beacon {
        fingerprint: KeyFingerprint::of(&key(1)),
        port: 1,
    }
    .encode();
    assert_eq!(Beacon::parse(&good[..22]), None);
    assert_eq!(Beacon::parse(&[good.as_slice(), &[0]].concat()), None);
    let wrong_version: Vec<u8> = good
        .iter()
        .enumerate()
        .map(|(index, byte)| if index == 4 { 2 } else { *byte })
        .collect();
    assert_eq!(Beacon::parse(&wrong_version), None);
    let zero_port: Vec<u8> = good[..21].iter().copied().chain([0, 0]).collect();
    assert_eq!(Beacon::parse(&zero_port), None);
}

#[test]
fn the_candidate_is_the_senders_address_with_the_announced_port() {
    let beacon = Beacon {
        fingerprint: KeyFingerprint::of(&key(1)),
        port: 49380,
    };
    let sender: SocketAddr = "169.254.20.2:51515".parse().unwrap();
    assert_eq!(
        beacon.candidate_from(sender),
        "169.254.20.2:49380".parse::<SocketAddr>().unwrap()
    );
}

#[test]
fn beacons_go_only_to_cable_and_link_local_networks() {
    let interfaces = vec![
        interface("thunderbolt0", "169.254.10.1", 16, Some("thunderbolt-net")),
        interface("enx001122", "10.42.0.1", 24, Some("cdc_ncm")),
        interface("bridge0", "169.254.7.9", 16, None),
        interface("eth0", "192.168.0.20", 24, None),
        interface("tailscale0", "100.100.1.1", 32, None),
        interface("lo", "127.0.0.1", 8, None),
    ];
    let routes: Vec<String> = beacon_routes(&interfaces, 49381)
        .iter()
        .map(|route| format!("{} -> {}", route.from, route.to))
        .collect();
    assert_eq!(
        routes,
        vec![
            "169.254.10.1 -> 169.254.255.255:49381",
            "10.42.0.1 -> 10.42.0.255:49381",
            "169.254.7.9 -> 169.254.255.255:49381"
        ]
    );
}

proptest! {
    #[test]
    fn parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        let _ = Beacon::parse(&bytes);
    }

    #[test]
    fn beacons_round_trip(seed in any::<u8>(), port in 1u16..) {
        let beacon = Beacon { fingerprint: KeyFingerprint::of(&key(seed)), port };
        prop_assert_eq!(Beacon::parse(&beacon.encode()), Some(beacon));
    }
}
