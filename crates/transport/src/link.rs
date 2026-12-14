use std::cmp::Reverse;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkKind {
    Loopback,
    ThunderboltBridge,
    UsbNet,
    Lan,
    Tailnet,
}

impl LinkKind {
    pub fn name(self) -> &'static str {
        match self {
            LinkKind::Loopback => "loopback",
            LinkKind::ThunderboltBridge => "thunderbolt-bridge",
            LinkKind::UsbNet => "usb-net",
            LinkKind::Lan => "lan",
            LinkKind::Tailnet => "tailnet",
        }
    }
}

impl std::fmt::Display for LinkKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInterface {
    pub name: String,
    pub address: IpAddr,
    pub prefix_len: u8,
    pub driver: Option<String>,
    pub speed_mbps: Option<u32>,
}

impl LocalInterface {
    pub fn kind(&self) -> LinkKind {
        classify(&self.name, self.address, self.driver.as_deref())
    }

    pub fn contains(&self, remote: IpAddr) -> bool {
        same_subnet(self.address, remote, self.prefix_len)
    }
}

const USB_NET_DRIVERS: [&str; 5] = ["cdc_ether", "cdc_ncm", "rndis_host", "ipheth", "cdc_eem"];

pub fn classify(name: &str, address: IpAddr, driver: Option<&str>) -> LinkKind {
    if address.is_loopback() {
        return LinkKind::Loopback;
    }
    if is_tailnet_address(address) || name.starts_with("tailscale") {
        return LinkKind::Tailnet;
    }
    if is_thunderbolt(name, driver) {
        return LinkKind::ThunderboltBridge;
    }
    if is_usb_net(name, driver) {
        return LinkKind::UsbNet;
    }
    LinkKind::Lan
}

fn is_thunderbolt(name: &str, driver: Option<&str>) -> bool {
    name.starts_with("thunderbolt")
        || name.starts_with("bridge")
        || driver == Some("thunderbolt-net")
}

fn is_usb_net(name: &str, driver: Option<&str>) -> bool {
    name.starts_with("usb") || driver.is_some_and(|driver| USB_NET_DRIVERS.contains(&driver))
}

pub fn is_tailnet_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => same_subnet(IpAddr::V4(v4), IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0)), 10),
        IpAddr::V6(v6) => same_subnet(
            IpAddr::V6(v6),
            IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0)),
            48,
        ),
    }
}

fn same_subnet(a: IpAddr, b: IpAddr, prefix_len: u8) -> bool {
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            masked(u128::from(a.to_bits()), 32, prefix_len)
                == masked(u128::from(b.to_bits()), 32, prefix_len)
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            masked(a.to_bits(), 128, prefix_len) == masked(b.to_bits(), 128, prefix_len)
        }
        _ => false,
    }
}

fn masked(bits: u128, width: u32, prefix_len: u8) -> u128 {
    let keep = u32::from(prefix_len).min(width);
    match keep {
        0 => 0,
        _ => bits >> (width - keep),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Candidate {
    pub address: SocketAddr,
    pub kind: LinkKind,
    pub speed_mbps: Option<u32>,
}

impl Candidate {
    pub fn for_address(address: SocketAddr, interfaces: &[LocalInterface]) -> Candidate {
        let ip = address.ip();
        let fallback_kind = match (ip.is_loopback(), is_tailnet_address(ip)) {
            (true, _) => LinkKind::Loopback,
            (false, true) => LinkKind::Tailnet,
            (false, false) => LinkKind::Lan,
        };
        interfaces
            .iter()
            .filter(|interface| interface.contains(ip))
            .min_by_key(|interface| (interface.kind(), Reverse(interface.speed_mbps)))
            .map(|interface| Candidate {
                address,
                kind: interface.kind(),
                speed_mbps: interface.speed_mbps,
            })
            .unwrap_or(Candidate {
                address,
                kind: fallback_kind,
                speed_mbps: None,
            })
    }

    fn rank(&self) -> (LinkKind, Reverse<Option<u32>>) {
        (self.kind, Reverse(self.speed_mbps))
    }

    pub fn is_faster_than(&self, other: &Candidate) -> bool {
        self.rank() < other.rank()
    }
}

pub fn ranked(addresses: &[SocketAddr], interfaces: &[LocalInterface]) -> Vec<Candidate> {
    let candidates: Vec<Candidate> = addresses
        .iter()
        .map(|address| Candidate::for_address(*address, interfaces))
        .collect();
    let deduplicated: Vec<Candidate> = candidates
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            !candidates[..*index]
                .iter()
                .any(|earlier| earlier.address == candidate.address)
        })
        .map(|(_, candidate)| *candidate)
        .collect();
    sorted_by_rank(deduplicated)
}

fn sorted_by_rank(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut ordered = candidates;
    ordered.sort_by_key(Candidate::rank);
    ordered
}
