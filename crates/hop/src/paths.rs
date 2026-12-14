use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Paths {
    pub fn resolve(config: Option<PathBuf>, state: Option<PathBuf>) -> Paths {
        Paths {
            config: config.unwrap_or_else(|| xdg("XDG_CONFIG_HOME", ".config")),
            state: state.unwrap_or_else(|| xdg("XDG_STATE_HOME", ".local/state")),
        }
    }

    pub fn identity(&self) -> PathBuf {
        self.config.join("identity.json")
    }

    pub fn policy(&self) -> PathBuf {
        self.config.join("policy.yaml")
    }

    pub fn database(&self) -> PathBuf {
        self.state.join("hop.db")
    }

    pub fn socket(&self) -> PathBuf {
        self.state.join("hopd.sock")
    }

    pub fn frames(&self) -> PathBuf {
        self.state.join("frames.sock")
    }

    pub fn viewer(&self) -> PathBuf {
        self.state.join("viewer.sock")
    }

    pub fn metrics(&self) -> PathBuf {
        self.state.join("metrics.jsonl")
    }

    pub fn listening(&self) -> PathBuf {
        self.state.join("hopd.addr")
    }
}

fn xdg(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(fallback)))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("screen-hop")
}
