use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use hop_policy::MachineName;
use serde_json::Value;

pub const VIEWER_WORKSPACE: &str = "screen-hop";

const SOCKET_TIMEOUT: Duration = Duration::from_secs(1);

pub trait Hyprland {
    fn ask(&self, command: &str) -> std::io::Result<String>;
}

pub struct HyprSocket {
    path: PathBuf,
}

impl HyprSocket {
    pub fn from_env() -> Option<HyprSocket> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let path = PathBuf::from(runtime)
            .join("hypr")
            .join(instance)
            .join(".socket.sock");
        path.exists().then_some(HyprSocket { path })
    }
}

impl Hyprland for HyprSocket {
    fn ask(&self, command: &str) -> std::io::Result<String> {
        let mut stream = UnixStream::connect(&self.path)?;
        stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        stream.write_all(command.as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer)
    }
}

pub fn window_title(peer: &MachineName) -> String {
    format!("screen-hop {peer}")
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    pub window: Option<String>,
    pub window_pid: Option<u32>,
    pub workspace: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Returned {
    Window,
    Workspace,
    Nowhere,
}

impl Returned {
    pub fn returned(self) -> bool {
        self != Returned::Nowhere
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Window(String),
    WorkspaceId(i64),
    WorkspaceNamed(&'static str),
    ViewerOf(MachineName),
}

impl Focus {
    fn lua(&self) -> String {
        let target = match self {
            Focus::Window(address) => format!("window = \"address:{address}\""),
            Focus::WorkspaceId(id) => format!("workspace = \"{id}\""),
            Focus::WorkspaceNamed(name) => format!("workspace = \"name:{name}\""),
            Focus::ViewerOf(peer) => format!("window = \"title:^{}$\"", window_title(peer)),
        };
        format!("dispatch hl.dsp.focus({{ {target} }})")
    }

    fn legacy(&self) -> String {
        match self {
            Focus::Window(address) => format!("dispatch focuswindow address:{address}"),
            Focus::WorkspaceId(id) => format!("dispatch workspace {id}"),
            Focus::WorkspaceNamed(name) => format!("dispatch workspace name:{name}"),
            Focus::ViewerOf(peer) => {
                format!("dispatch focuswindow title:^{}$", window_title(peer))
            }
        }
    }
}

pub fn focus(hyprland: &dyn Hyprland, target: &Focus) -> bool {
    let answer = hyprland.ask(&target.lua()).unwrap_or_default();
    let lua_refused = answer.trim_start().starts_with("error");
    match lua_refused {
        false => answer.trim() == "ok",
        true => hyprland
            .ask(&target.legacy())
            .is_ok_and(|answer| answer.trim() == "ok"),
    }
}

pub fn where_focus_is(hyprland: &dyn Hyprland) -> Place {
    let window = json(hyprland, "j/activewindow");
    let workspace = json(hyprland, "j/activeworkspace");
    Place {
        window: window["address"].as_str().map(str::to_owned),
        window_pid: window["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok()),
        workspace: workspace["id"].as_i64(),
    }
}

pub fn remember_unless_ours(
    hyprland: &dyn Hyprland,
    own_pid: u32,
    previous: Option<Place>,
) -> Option<Place> {
    let current = where_focus_is(hyprland);
    match current.window_pid == Some(own_pid) {
        true => previous,
        false => Some(current),
    }
}

pub fn go_back(hyprland: &dyn Hyprland, place: &Place) -> Returned {
    let open_window = place
        .window
        .as_ref()
        .filter(|address| window_exists(hyprland, address));
    let back_to_window =
        open_window.is_some_and(|address| focus(hyprland, &Focus::Window(address.clone())));
    if back_to_window {
        return Returned::Window;
    }
    let back_to_workspace = place
        .workspace
        .is_some_and(|id| focus(hyprland, &Focus::WorkspaceId(id)));
    match back_to_workspace {
        true => Returned::Workspace,
        false => Returned::Nowhere,
    }
}

pub fn bring_forward(hyprland: &dyn Hyprland, peer: &MachineName, window_open: bool) -> bool {
    let on_workspace = focus(hyprland, &Focus::WorkspaceNamed(VIEWER_WORKSPACE));
    match window_open {
        true => focus(hyprland, &Focus::ViewerOf(peer.clone())),
        false => on_workspace,
    }
}

fn window_exists(hyprland: &dyn Hyprland, address: &str) -> bool {
    json(hyprland, "j/clients")
        .as_array()
        .is_some_and(|clients| clients.iter().any(|client| client["address"] == address))
}

fn json(hyprland: &dyn Hyprland, command: &str) -> Value {
    hyprland
        .ask(command)
        .ok()
        .and_then(|answer| serde_json::from_str(&answer).ok())
        .unwrap_or(Value::Null)
}
