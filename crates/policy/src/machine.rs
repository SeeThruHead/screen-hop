use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MachineError {
    #[error(
        "machine name {0:?} must be 1 to 32 characters of a-z, 0-9 and '-', starting with a letter"
    )]
    BadName(String),
    #[error("machine key {0:?} is not a base64url Curve25519 public key (43 characters, 32 bytes)")]
    BadKey(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MachineName(String);

impl MachineName {
    pub fn parse(text: &str) -> Result<MachineName, MachineError> {
        is_well_formed_name(text)
            .then(|| MachineName(text.to_owned()))
            .ok_or_else(|| MachineError::BadName(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_well_formed_name(text: &str) -> bool {
    if !(1..=32).contains(&text.len()) {
        return false;
    }
    if !text.starts_with(|c: char| c.is_ascii_lowercase()) {
        return false;
    }
    text.chars().all(is_name_char)
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
}

impl TryFrom<String> for MachineName {
    type Error = MachineError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        MachineName::parse(&text)
    }
}

impl From<MachineName> for String {
    fn from(name: MachineName) -> Self {
        name.0
    }
}

impl std::fmt::Display for MachineName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MachineKey([u8; 32]);

impl MachineKey {
    pub fn from_bytes(bytes: [u8; 32]) -> MachineKey {
        MachineKey(bytes)
    }

    pub fn from_slice(bytes: &[u8]) -> Option<MachineKey> {
        <[u8; 32]>::try_from(bytes).ok().map(MachineKey)
    }

    pub fn parse(text: &str) -> Result<MachineKey, MachineError> {
        URL_SAFE_NO_PAD
            .decode(text.trim())
            .ok()
            .and_then(|bytes| MachineKey::from_slice(&bytes))
            .ok_or_else(|| MachineError::BadKey(text.to_owned()))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    pub fn fingerprint(&self) -> String {
        self.encode().chars().take(8).collect()
    }
}

impl std::fmt::Debug for MachineKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MachineKey({})", self.encode())
    }
}

impl std::fmt::Display for MachineKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.encode())
    }
}

impl TryFrom<String> for MachineKey {
    type Error = MachineError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        MachineKey::parse(&text)
    }
}

impl From<MachineKey> for String {
    fn from(key: MachineKey) -> Self {
        key.encode()
    }
}
