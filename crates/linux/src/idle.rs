use std::io::Write;
use std::process::ExitCode;

use clap::Parser;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};

const INPUT_IDLE_SINCE: u32 = 2;

#[derive(Parser)]
#[command(
    name = "hop-idle",
    version,
    about = "Print `idle` after this long without keyboard or mouse input and `active` when input comes back, ignoring idle inhibitors"
)]
struct Options {
    #[arg(long, default_value_t = 1000)]
    idle_after_ms: u32,
}

struct Watcher;

pub fn main() -> ExitCode {
    match run(Options::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hop-idle: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<Watcher>(&connection).map_err(|error| error.to_string())?;
    let qh = queue.handle();
    let seat: WlSeat = globals
        .bind(&qh, 1..=9, ())
        .map_err(|_| "the compositor has no wl_seat".to_owned())?;
    let notifier: ExtIdleNotifierV1 = globals
        .bind(&qh, 1..=INPUT_IDLE_SINCE, ())
        .map_err(|_| "the compositor has no ext_idle_notifier_v1".to_owned())?;
    let _notification = match notifier.version() >= INPUT_IDLE_SINCE {
        true => notifier.get_input_idle_notification(options.idle_after_ms, &seat, &qh, ()),
        false => notifier.get_idle_notification(options.idle_after_ms, &seat, &qh, ()),
    };
    std::iter::repeat(()).try_for_each(|()| {
        queue
            .blocking_dispatch(&mut Watcher)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
}

fn say(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

impl Dispatch<ExtIdleNotificationV1, ()> for Watcher {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => say("idle"),
            ext_idle_notification_v1::Event::Resumed => say("active"),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Watcher {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Watcher: ignore WlSeat);
delegate_noop!(Watcher: ExtIdleNotifierV1);
