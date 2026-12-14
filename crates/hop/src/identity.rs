use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hop_policy::{MachineKey, MachineName};
use hop_proto::Identity;
use serde::{Deserialize, Serialize};

use crate::error::HopError;

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    name: MachineName,
    public: MachineKey,
    private: String,
}

pub struct Me {
    pub name: MachineName,
    pub identity: Identity,
}

pub fn load(path: &Path) -> Result<Me, HopError> {
    let text =
        std::fs::read_to_string(path).map_err(|_| HopError::NoIdentity(path.to_path_buf()))?;
    let file: IdentityFile = serde_json::from_str(&text)
        .map_err(|e| HopError::BadIdentity(path.to_path_buf(), e.to_string()))?;
    let private = URL_SAFE_NO_PAD
        .decode(&file.private)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or_else(|| HopError::BadIdentity(path.to_path_buf(), "private key".to_owned()))?;
    Ok(Me {
        name: file.name,
        identity: Identity::from_parts(private, file.public),
    })
}

pub fn create(path: &Path, name: MachineName) -> Result<Me, HopError> {
    if path.exists() {
        return Err(HopError::IdentityExists(path.to_path_buf()));
    }
    let identity = Identity::generate()?;
    let file = IdentityFile {
        name: name.clone(),
        public: identity.public(),
        private: URL_SAFE_NO_PAD.encode(identity.private_bytes()),
    };
    let text = serde_json::to_string_pretty(&file)
        .map_err(|e| HopError::BadIdentity(path.to_path_buf(), e.to_string()))?;
    path.parent().map(std::fs::create_dir_all).transpose()?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut handle| handle.write_all(text.as_bytes()))?;
    Ok(Me { name, identity })
}
