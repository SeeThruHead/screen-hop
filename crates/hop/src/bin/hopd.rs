use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use hop::daemon::{DaemonOptions, run};
use hop::notifier::Notifier;
use hop::paths::Paths;

#[derive(Clone, Copy, ValueEnum)]
enum NotifierKind {
    Desktop,
    Silent,
}

#[derive(Parser)]
#[command(
    name = "hopd",
    about = "The screen-hop daemon: links, policy, wake-ups"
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
    #[arg(long, env = "HOP_ON_CLICK")]
    on_click: Option<String>,
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let options = Options::parse();
    let notifier = match options.notifier {
        NotifierKind::Desktop => Notifier::Desktop {
            on_click: options.on_click,
        },
        NotifierKind::Silent => Notifier::Silent,
    };
    let daemon = DaemonOptions {
        paths: Paths::resolve(options.config_dir, options.state_dir),
        listen: options.listen,
        notifier,
    };
    match run(daemon).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hopd: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
