mod beacon;
mod dial;
mod link;
mod system;

pub use beacon::{
    BEACON_BYTES, BEACON_PORT, Beacon, BeaconRoute, KeyFingerprint, announces_on, beacon_routes,
};
pub use dial::{Backend, DialError, Tcp, dial_best, dial_faster, resolve};
pub use link::{Candidate, LinkKind, LocalInterface, classify, is_tailnet_address, ranked};
pub use system::{FixedInterfaces, InterfaceSource, SystemInterfaces};
