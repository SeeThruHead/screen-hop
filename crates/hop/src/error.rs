use std::path::PathBuf;

use hop_policy::MachineName;

#[derive(Debug, thiserror::Error)]
pub enum HopError {
    #[error("no identity at {0}; run `hop init --name <this-machine>` first")]
    NoIdentity(PathBuf),
    #[error("identity file {0} is unreadable: {1}")]
    BadIdentity(PathBuf, String),
    #[error(
        "an identity already exists at {0}; remove it only if you mean to re-pair every machine"
    )]
    IdentityExists(PathBuf),
    #[error("policy {0}: {1}")]
    Policy(PathBuf, hop_policy::PolicyError),
    #[error(
        "{0} is not in this machine's policy, or the policy does not let it receive wake-ups from here"
    )]
    WakeupNotAllowed(MachineName),
    #[error(
        "no machine in this policy may receive wake-ups from here; add a rule with `send: [wakeup]`"
    )]
    NoWakeupRecipients,
    #[error("hopd is not running (no socket at {0})")]
    DaemonDown(PathBuf),
    #[error("the viewer is not running (no socket at {0})")]
    ViewerDown(PathBuf),
    #[error("cannot start hop-viewer: {0}")]
    ViewerMissing(String),
    #[error("hopd sent an answer this version cannot read: {0}")]
    BadAnswer(String),
    #[error("bench: {0}")]
    Bench(String),
    #[error("cannot listen on {0}: {1}; pass --listen with a free address")]
    Listen(String, std::io::Error),
    #[error(transparent)]
    Machine(#[from] hop_policy::MachineError),
    #[error(transparent)]
    WakeText(#[from] hop_wakeup::WakeTextError),
    #[error(transparent)]
    Store(#[from] hop_store::StoreError),
    #[error(transparent)]
    Proto(#[from] hop_proto::ProtoError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
