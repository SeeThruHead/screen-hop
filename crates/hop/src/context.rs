use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hop_policy::{Agreed, MachineName, Policy};
use hop_proto::Message;
use hop_store::{Store, StoreError};
use hop_wakeup::{UnixMillis, Wakeup};
use tokio::sync::{Notify, mpsc};

use crate::identity::Me;
use crate::metrics::Metrics;
use crate::notifier::Notifier;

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
    pub since: UnixMillis,
}

pub struct Context {
    pub me: Me,
    pub policy: Policy,
    pub store: Mutex<Store>,
    pub metrics: Metrics,
    pub notifier: Notifier,
    pub links: Mutex<HashMap<MachineName, LinkHandle>>,
    pub outbox_due: Notify,
    pub inbox_changed: Notify,
    pub listen: String,
    next_link: AtomicU64,
}

pub type Shared = Arc<Context>;

impl Context {
    pub fn new(parts: ContextParts) -> Shared {
        Arc::new(Context {
            me: parts.me,
            policy: parts.policy,
            store: Mutex::new(parts.store),
            metrics: parts.metrics,
            notifier: parts.notifier,
            links: Mutex::new(HashMap::new()),
            outbox_due: Notify::new(),
            inbox_changed: Notify::new(),
            listen: parts.listen,
            next_link: AtomicU64::new(1),
        })
    }

    pub fn next_link_id(&self) -> u64 {
        self.next_link.fetch_add(1, Ordering::Relaxed)
    }

    pub fn with_store<T>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut store = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        work(&mut store)
    }

    pub fn link_to(&self, peer: &MachineName) -> Option<LinkHandle> {
        self.links_snapshot().get(peer).cloned()
    }

    pub fn links_snapshot(&self) -> HashMap<MachineName, LinkHandle> {
        self.links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn register(&self, peer: &MachineName, link: LinkHandle) {
        self.links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(peer.clone(), link);
    }

    pub fn unregister(&self, peer: &MachineName, link_id: u64) {
        let mut links = self
            .links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if links.get(peer).is_some_and(|link| link.id == link_id) {
            links.remove(peer);
        }
    }
}

pub struct ContextParts {
    pub me: Me,
    pub policy: Policy,
    pub store: Store,
    pub metrics: Metrics,
    pub notifier: Notifier,
    pub listen: String,
}
