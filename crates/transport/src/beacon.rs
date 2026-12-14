use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use hop_policy::MachineKey;
use xxhash_rust::xxh3::xxh3_128;

use crate::link::{LinkKind, LocalInterface};

pub const BEACON_PORT: u16 = 49381;

const MAGIC: &[u8; 4] = b"HOPB";
const VERSION: u8 = 1;
const FINGERPRINT_DOMAIN: &[u8] = b"screen-hop beacon fingerprint 1";
pub const BEACON_BYTES: usize = 4 + 1 + 16 + 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyFingerprint([u8; 16]);

impl KeyFingerprint {
    pub fn of(key: &MachineKey) -> KeyFingerprint {
        let input: Vec<u8> = [FINGERPRINT_DOMAIN, key.as_bytes()].concat();
        KeyFingerprint(xxh3_128(&input).to_be_bytes())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beacon {
    pub fingerprint: KeyFingerprint,
    pub port: u16,
}

impl Beacon {
    pub fn encode(&self) -> [u8; BEACON_BYTES] {
        let bytes = [
            &MAGIC[..],
            &[VERSION],
            &self.fingerprint.0,
            &self.port.to_be_bytes(),
        ]
        .concat();
        <[u8; BEACON_BYTES]>::try_from(bytes.as_slice()).unwrap_or([0; BEACON_BYTES])
    }

    pub fn parse(bytes: &[u8]) -> Option<Beacon> {
        let exact = bytes.len() == BEACON_BYTES && bytes.starts_with(MAGIC) && bytes[4] == VERSION;
        if !exact {
            return None;
        }
        let fingerprint = <[u8; 16]>::try_from(&bytes[5..21]).ok()?;
        let port = u16::from_be_bytes(<[u8; 2]>::try_from(&bytes[21..23]).ok()?);
        (port != 0).then_some(Beacon {
            fingerprint: KeyFingerprint(fingerprint),
            port,
        })
    }

    pub fn candidate_from(&self, sender: SocketAddr) -> SocketAddr {
        SocketAddr::new(sender.ip(), self.port)
    }
}

pub fn announces_on(interface: &LocalInterface) -> bool {
    let direct_cable = matches!(
        interface.kind(),
        LinkKind::ThunderboltBridge | LinkKind::UsbNet
    );
    direct_cable || is_link_local(interface.address)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeaconRoute {
    pub from: IpAddr,
    pub to: SocketAddr,
}

pub fn beacon_routes(interfaces: &[LocalInterface], port: u16) -> Vec<BeaconRoute> {
    interfaces
        .iter()
        .filter(|interface| announces_on(interface))
        .filter_map(|interface| match interface.address {
            IpAddr::V4(address) => Some(BeaconRoute {
                from: interface.address,
                to: SocketAddr::new(
                    IpAddr::V4(broadcast_of(address, interface.prefix_len)),
                    port,
                ),
            }),
            IpAddr::V6(_) => None,
        })
        .collect()
}

fn is_link_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    }
}

fn broadcast_of(address: Ipv4Addr, prefix_len: u8) -> Ipv4Addr {
    let host_bits = 32u32.saturating_sub(u32::from(prefix_len.min(32)));
    let host_mask = match host_bits {
        32 => u32::MAX,
        bits => (1u32 << bits) - 1,
    };
    Ipv4Addr::from_bits(address.to_bits() | host_mask)
}
