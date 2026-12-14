use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct UnixMillis(pub u64);

impl UnixMillis {
    pub fn now() -> UnixMillis {
        UnixMillis(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
                .unwrap_or(0),
        )
    }

    pub fn saturating_sub(self, millis: u64) -> UnixMillis {
        UnixMillis(self.0.saturating_sub(millis))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub interval_millis: u64,
    pub burst: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("too many wake-ups; try again in {retry_after_millis} ms")]
pub struct RateLimited {
    pub retry_after_millis: u64,
}

impl RateLimit {
    pub const WAKEUP: RateLimit = RateLimit {
        interval_millis: 10_000,
        burst: 5,
    };

    pub fn window_millis(self) -> u64 {
        self.interval_millis.saturating_mul(u64::from(self.burst))
    }

    pub fn check(self, admitted_before: &[UnixMillis], now: UnixMillis) -> Result<(), RateLimited> {
        let theoretical_arrival = admitted_before.iter().fold(0u64, |arrival, at| {
            arrival.max(at.0).saturating_add(self.interval_millis)
        });
        let tolerance = self
            .interval_millis
            .saturating_mul(u64::from(self.burst.saturating_sub(1)));
        let earliest = theoretical_arrival.saturating_sub(tolerance);
        match now.0 >= earliest {
            true => Ok(()),
            false => Err(RateLimited {
                retry_after_millis: earliest - now.0,
            }),
        }
    }
}
