use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hop_policy::{Agreed, MachineName, Policy};
use hop_proto::{Message, MonoMicros, SteerOutcome};
use hop_store::{Store, StoreError};
use hop_wakeup::{UnixMillis, Wakeup};
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::app_steer::AppSteers;
use crate::identity::Me;
use crate::input::{CaptureInput, InputSender};
use crate::metrics::Metrics;
use crate::notifier::Notifier;
use crate::pixels::{Captured, Shown};
use crate::presence::LocalPresence;
use crate::steer::{SteerSender, ViewerBackend};

#[derive(Clone)]
pub struct WakeupSender(mpsc::Sender<Message>);

impl WakeupSender {
    pub fn open(agreed: Agreed, outgoing: &mpsc::Sender<Message>) -> Option<WakeupSender> {
        agreed
            .may_send(hop_policy::Channel::Wakeup)
            .then(|| WakeupSender(outgoing.clone()))
    }

    pub fn send(&self, wakeup: Wakeup) -> bool {
        self.0.try_send(Message::Wakeup(wakeup)).is_ok()
    }
}

#[derive(Clone)]
pub struct LinkHandle {
    pub id: u64,
    pub kind: String,
    pub address: String,
    pub agreed: Agreed,
    pub wakeup: Option<WakeupSender>,
    pub input: Option<InputSender>,
    pub steer: Option<SteerSender>,
    pub since: UnixMillis,
}

pub type ScreenFeed = watch::Sender<Option<Arc<Captured>>>;
pub type ViewFeed = watch::Sender<Option<Arc<Shown>>>;

pub struct Context {
    pub me: Me,
    pub policy: Policy,
    pub store: Mutex<Store>,
    pub metrics: Metrics,
    pub notifier: Notifier,
    pub links: Mutex<HashMap<MachineName, LinkHandle>>,
    pub links_changed: watch::Sender<u64>,
    pub outbox_due: Notify,
    pub inbox_changed: Notify,
    pub listen: String,
    pub screen: ScreenFeed,
    pub capture_input: Mutex<Option<CaptureInput>>,
    pub views: Mutex<HashMap<MachineName, ViewFeed>>,
    pub viewers: watch::Sender<HashMap<MachineName, usize>>,
    pub watched_links: watch::Sender<BTreeSet<u64>>,
    pub input_markers: Mutex<HashMap<u64, MonoMicros>>,
    pub discovered: Mutex<HashMap<MachineName, HashMap<SocketAddr, Instant>>>,
    pub presence: watch::Sender<LocalPresence>,
    pub peer_presence: Mutex<HashMap<MachineName, PeerPresence>>,
    pub steers_asked: Mutex<HashMap<(MachineName, u64), oneshot::Sender<SteerOutcome>>>,
    pub viewer: ViewerBackend,
    pub app: AppSteers,
    next_id: AtomicU64,
    next_steer: AtomicU64,
}

#[derive(Debug, Clone, Copy)]
pub struct PeerPresence {
    pub link_id: u64,
    pub last_input: Option<Instant>,
}

pub type Shared = Arc<Context>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Context {
    pub fn new(parts: ContextParts) -> Shared {
        Arc::new(Context {
            me: parts.me,
            policy: parts.policy,
            store: Mutex::new(parts.store),
            metrics: parts.metrics,
            notifier: parts.notifier,
            links: Mutex::new(HashMap::new()),
            links_changed: watch::Sender::new(0),
            outbox_due: Notify::new(),
            inbox_changed: Notify::new(),
            listen: parts.listen,
            screen: watch::Sender::new(None),
            capture_input: Mutex::new(None),
            views: Mutex::new(HashMap::new()),
            viewers: watch::Sender::new(HashMap::new()),
            watched_links: watch::Sender::new(BTreeSet::new()),
            input_markers: Mutex::new(HashMap::new()),
            discovered: Mutex::new(HashMap::new()),
            presence: watch::Sender::new(LocalPresence::default()),
            peer_presence: Mutex::new(HashMap::new()),
            steers_asked: Mutex::new(HashMap::new()),
            viewer: parts.viewer,
            app: AppSteers::default(),
            next_id: AtomicU64::new(1),
            next_steer: AtomicU64::new(1),
        })
    }

    pub fn next_link_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn next_steer_id(&self) -> u64 {
        self.next_steer.fetch_add(1, Ordering::Relaxed)
    }

    pub fn steer_asked(&self, seat: &MachineName, id: u64, answer: oneshot::Sender<SteerOutcome>) {
        locked(&self.steers_asked).insert((seat.clone(), id), answer);
    }

    pub fn steer_forgotten(&self, seat: &MachineName, id: u64) {
        locked(&self.steers_asked).remove(&(seat.clone(), id));
    }

    pub fn steer_answered(&self, seat: &MachineName, id: u64, outcome: SteerOutcome) {
        let answer = locked(&self.steers_asked).remove(&(seat.clone(), id));
        let _ = answer.map(|answer| answer.send(outcome));
    }

    pub fn peer_presence_heard(
        &self,
        peer: &MachineName,
        link_id: u64,
        last_input: Option<Instant>,
    ) {
        locked(&self.peer_presence).insert(
            peer.clone(),
            PeerPresence {
                link_id,
                last_input,
            },
        );
    }

    pub fn peer_presence_snapshot(&self) -> Vec<(MachineName, Option<Instant>)> {
        locked(&self.peer_presence)
            .iter()
            .map(|(peer, presence)| (peer.clone(), presence.last_input))
            .collect()
    }

    fn forget_presence_of_link(&self, peer: &MachineName, link_id: u64) {
        let mut presence = locked(&self.peer_presence);
        if presence
            .get(peer)
            .is_some_and(|heard| heard.link_id == link_id)
        {
            presence.remove(peer);
        }
    }

    pub fn with_store<T>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        work(&mut locked(&self.store))
    }

    pub fn link_to(&self, peer: &MachineName) -> Option<LinkHandle> {
        locked(&self.links).get(peer).cloned()
    }

    pub fn links_snapshot(&self) -> HashMap<MachineName, LinkHandle> {
        locked(&self.links).clone()
    }

    pub fn register(&self, peer: &MachineName, link: LinkHandle) {
        locked(&self.links).insert(peer.clone(), link);
        self.links_changed.send_modify(|version| *version += 1);
    }

    pub fn unregister(&self, peer: &MachineName, link_id: u64) {
        self.forget_presence_of_link(peer, link_id);
        let removed = {
            let mut links = locked(&self.links);
            let current = links.get(peer).is_some_and(|link| link.id == link_id);
            current.then(|| links.remove(peer)).flatten()
        };
        if removed.is_some() {
            self.links_changed.send_modify(|version| *version += 1);
        }
    }

    pub fn view_of(&self, peer: &MachineName) -> ViewFeed {
        locked(&self.views)
            .entry(peer.clone())
            .or_insert_with(|| watch::Sender::new(None))
            .clone()
    }

    pub fn capture_input(&self) -> Option<CaptureInput> {
        locked(&self.capture_input).clone()
    }

    pub fn attach_capture(&self, input: CaptureInput) {
        *locked(&self.capture_input) = Some(input);
    }

    pub fn detach_capture(&self, id: u64) {
        let mut current = locked(&self.capture_input);
        if current.as_ref().is_some_and(|input| input.id == id) {
            *current = None;
        }
    }

    pub fn viewer_attached(&self, peer: &MachineName) {
        self.viewers
            .send_modify(|viewers| *viewers.entry(peer.clone()).or_default() += 1);
    }

    pub fn viewer_detached(&self, peer: &MachineName) {
        self.viewers.send_modify(|viewers| {
            let remaining = viewers.get(peer).copied().unwrap_or(0).saturating_sub(1);
            match remaining {
                0 => viewers.remove(peer),
                still_attached => viewers.insert(peer.clone(), still_attached),
            };
        });
    }

    pub fn peer_watches_link(&self, link_id: u64, watching: bool) -> bool {
        self.watched_links.send_if_modified(|links| match watching {
            true => links.insert(link_id),
            false => links.remove(&link_id),
        })
    }

    pub fn link_is_watched(&self, link_id: u64) -> bool {
        self.watched_links.borrow().contains(&link_id)
    }

    pub fn marker_sent(&self, marker: u64, at: MonoMicros) {
        let mut markers = locked(&self.input_markers);
        if markers.len() >= MARKERS_KEPT {
            markers.clear();
        }
        markers.insert(marker, at);
    }

    pub fn marker_echoed(&self, marker: u64) -> Option<MonoMicros> {
        locked(&self.input_markers).remove(&marker)
    }

    pub fn learn_addresses(
        &self,
        peer: &MachineName,
        addresses: &[SocketAddr],
        lifetime: Duration,
    ) -> Vec<SocketAddr> {
        let now = Instant::now();
        let mut discovered = locked(&self.discovered);
        let known = discovered.entry(peer.clone()).or_default();
        known.retain(|_, until| *until > now);
        let new: Vec<SocketAddr> = addresses
            .iter()
            .filter(|address| !known.contains_key(address))
            .copied()
            .collect();
        known.extend(addresses.iter().map(|address| (*address, now + lifetime)));
        new
    }

    pub fn discovered_addresses(&self, peer: &MachineName) -> Vec<SocketAddr> {
        let now = Instant::now();
        locked(&self.discovered)
            .get(peer)
            .map(|known| {
                known
                    .iter()
                    .filter(|(_, until)| **until > now)
                    .map(|(address, _)| *address)
                    .collect()
            })
            .unwrap_or_default()
    }
}

const MARKERS_KEPT: usize = 256;

pub struct ContextParts {
    pub me: Me,
    pub policy: Policy,
    pub store: Store,
    pub metrics: Metrics,
    pub notifier: Notifier,
    pub listen: String,
    pub viewer: ViewerBackend,
}
