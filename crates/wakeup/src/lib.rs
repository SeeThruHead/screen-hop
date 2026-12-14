mod rate;
mod text;

pub use rate::{RateLimit, RateLimited, UnixMillis};
pub use text::{MAX_CHARS, MAX_LINES, WakeText, WakeTextError};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WakeId([u8; 16]);

impl WakeId {
    pub fn random() -> WakeId {
        WakeId(rand::random())
    }

    pub fn parse(text: &str) -> Option<WakeId> {
        let bytes: Option<Vec<u8>> = (0..text.len())
            .step_by(2)
            .map(|index| {
                text.get(index..index + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            })
            .collect();
        bytes
            .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
            .map(WakeId)
    }
}

impl std::fmt::Display for WakeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl TryFrom<String> for WakeId {
    type Error = String;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        WakeId::parse(&text).ok_or_else(|| format!("{text:?} is not a wake-up id"))
    }
}

impl From<WakeId> for String {
    fn from(id: WakeId) -> Self {
        id.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wakeup {
    pub id: WakeId,
    pub text: WakeText,
    pub created_at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admitted(Wakeup);

impl Admitted {
    pub fn admit(
        text: WakeText,
        admitted_before: &[UnixMillis],
        now: UnixMillis,
    ) -> Result<Admitted, RateLimited> {
        RateLimit::WAKEUP.check(admitted_before, now).map(|()| {
            Admitted(Wakeup {
                id: WakeId::random(),
                text,
                created_at: now,
            })
        })
    }

    pub fn wakeup(&self) -> &Wakeup {
        &self.0
    }
}
