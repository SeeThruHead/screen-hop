use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures::StreamExt;
use hop_policy::MachineName;
use hop_proto::SteerOutcome;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

use crate::steer::{Hop, action_name, target};

const APP_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const APP_WAIT: Duration = Duration::from_secs(25);
const APP_STALE_AFTER: Duration = Duration::from_secs(5);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteerForApp {
    pub id: u64,
    pub action: String,
    pub machine: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppOutcome {
    Shown,
    WentBack,
    NothingToGoBackTo,
    Failed,
}

struct AppSteer {
    id: u64,
    hop: Hop,
    queued_at: Instant,
    answer: oneshot::Sender<SteerOutcome>,
}

pub struct AppSteers {
    queue: mpsc::Sender<AppSteer>,
    taken: tokio::sync::Mutex<mpsc::Receiver<AppSteer>>,
    waiting: watch::Sender<usize>,
    answers: Mutex<HashMap<u64, oneshot::Sender<SteerOutcome>>>,
    next_id: AtomicU64,
}

impl Default for AppSteers {
    fn default() -> Self {
        let (queue, taken) = mpsc::channel(16);
        AppSteers {
            queue,
            taken: tokio::sync::Mutex::new(taken),
            waiting: watch::Sender::new(0),
            answers: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }
}

struct Waiting<'a>(&'a watch::Sender<usize>);

impl<'a> Waiting<'a> {
    fn start(waiting: &'a watch::Sender<usize>) -> Waiting<'a> {
        waiting.send_modify(|count| *count += 1);
        Waiting(waiting)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl AppSteers {
    pub(crate) async fn hand_over(&self, me: &MachineName, hop: Hop) -> SteerOutcome {
        if *self.waiting.borrow() == 0 {
            return SteerOutcome::Failed {
                reason: format!("the screen-hop app is not running on {me}"),
            };
        }
        let (answer, answered) = oneshot::channel();
        let steer = AppSteer {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            hop,
            queued_at: Instant::now(),
            answer,
        };
        if self.queue.try_send(steer).is_err() {
            return SteerOutcome::Failed {
                reason: format!("the screen-hop app on {me} is busy"),
            };
        }
        match tokio::time::timeout(APP_ANSWER_TIMEOUT + APP_STALE_AFTER, answered).await {
            Ok(Ok(outcome)) => outcome,
            _ => SteerOutcome::Failed {
                reason: format!("the screen-hop app on {me} did not answer"),
            },
        }
    }

    pub async fn take(&self) -> Option<SteerForApp> {
        let _waiting = Waiting::start(&self.waiting);
        let mut taken = self.taken.lock().await;
        let fresh = tokio::time::timeout(APP_WAIT, next_fresh(&mut taken))
            .await
            .ok()
            .flatten()?;
        let for_app = SteerForApp {
            id: fresh.id,
            action: action_name(&fresh.hop.action()).to_owned(),
            machine: target(&fresh.hop.action()),
        };
        locked(&self.answers).insert(fresh.id, fresh.answer);
        Some(for_app)
    }

    pub fn answered(&self, id: u64, outcome: AppOutcome, detail: Option<String>) -> bool {
        let answer = locked(&self.answers).remove(&id);
        let outcome = match outcome {
            AppOutcome::Shown => SteerOutcome::Shown,
            AppOutcome::WentBack => SteerOutcome::WentBack,
            AppOutcome::NothingToGoBackTo => SteerOutcome::NothingToGoBackTo,
            AppOutcome::Failed => SteerOutcome::Failed {
                reason: detail.unwrap_or_else(|| "the screen-hop app could not do it".to_owned()),
            },
        };
        answer.is_some_and(|answer| answer.send(outcome).is_ok())
    }
}

async fn next_fresh(taken: &mut mpsc::Receiver<AppSteer>) -> Option<AppSteer> {
    futures::stream::unfold(taken, |taken| async move {
        let steer = taken.recv().await?;
        Some((steer, taken))
    })
    .filter(|steer| std::future::ready(steer.queued_at.elapsed() < APP_STALE_AFTER))
    .boxed()
    .next()
    .await
}
