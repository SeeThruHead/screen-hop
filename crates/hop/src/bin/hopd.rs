use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use hop::daemon::{DaemonOptions, run};
use hop::discovery::BeaconOptions;
use hop::input_watch::InputWatch;
use hop::notifier::Notifier;
use hop::paths::Paths;
use hop::steer::ViewerBackend;
use hop_transport::BEACON_PORT;

#[derive(Clone, Copy, ValueEnum)]
enum NotifierKind {
    Desktop,
    App,
    Silent,
}

#[derive(Clone, Copy, ValueEnum)]
enum ViewerKind {
    Launcher,
    App,
}

#[derive(Clone, Copy, ValueEnum)]
enum InputWatchKind {
    Auto,
    Off,
}

#[derive(Parser)]
#[command(
    name = "hopd",
    version,
    about = "The screen-hop daemon: links, policy, wake-ups, pixels and input"
)]
struct Options {
    #[arg(long, env = "HOP_CONFIG_DIR")]
    config_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_STATE_DIR")]
    state_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_LISTEN", default_value = "0.0.0.0:49380")]
    listen: String,
    #[arg(long, value_enum, default_value = "desktop")]
    notifier: NotifierKind,
    #[arg(long, value_enum)]
    viewer: Option<ViewerKind>,
    #[arg(long, value_enum, env = "HOP_INPUT_WATCH", default_value = "auto")]
    input_watch: InputWatchKind,
    #[arg(long, env = "HOP_ON_CLICK")]
    on_click: Option<String>,
    #[arg(long, env = "HOP_BEACON_PORT", default_value_t = BEACON_PORT)]
    beacon_port: u16,
    #[arg(long, hide = true)]
    beacon_to: Vec<SocketAddr>,
}

fn viewer_for(options: &Options, paths: &Paths) -> ViewerBackend {
    let chosen = options.viewer.unwrap_or(match options.notifier {
        NotifierKind::App => ViewerKind::App,
        NotifierKind::Desktop | NotifierKind::Silent => ViewerKind::Launcher,
    });
    match chosen {
        ViewerKind::Launcher => ViewerBackend::Launcher(paths.clone()),
        ViewerKind::App => ViewerBackend::App,
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let options = Options::parse();
    let paths = Paths::resolve(options.config_dir.clone(), options.state_dir.clone());
    let viewer = viewer_for(&options, &paths);
    let notifier = match options.notifier {
        NotifierKind::Desktop => Notifier::Desktop {
            on_click: options.on_click,
            paths: paths.clone(),
        },
        NotifierKind::Silent => Notifier::Silent,
        NotifierKind::App => Notifier::App,
    };
    let daemon = DaemonOptions {
        paths,
        listen: options.listen,
        notifier,
        beacon: BeaconOptions {
            port: options.beacon_port,
            also_to: options.beacon_to,
        },
        viewer,
        input_watch: match options.input_watch {
            InputWatchKind::Auto => InputWatch::Auto,
            InputWatchKind::Off => InputWatch::Off,
        },
    };
    match run(daemon).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hopd: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
