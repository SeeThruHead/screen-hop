use std::net::SocketAddr;

use futures::{FutureExt, StreamExt};
use hop_policy::Policy;
use hop_proto::Role;
use hop_store::Store;
use hop_transport::{Candidate, InterfaceSource, SystemInterfaces};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

use crate::context::{Context, ContextParts, Shared};
use crate::discovery::{self, BeaconOptions};
use crate::error::HopError;
use crate::input_watch::{self, InputWatch};
use crate::metrics::{Event, Metrics};
use crate::notifier::Notifier;
use crate::paths::Paths;
use crate::session::{self, Route};
use crate::steer::ViewerBackend;
use crate::{control, frames, identity, inbox, outbox, peers};

pub struct DaemonOptions {
    pub paths: Paths,
    pub listen: String,
    pub notifier: Notifier,
    pub beacon: BeaconOptions,
    pub viewer: ViewerBackend,
    pub input_watch: InputWatch,
}

pub fn load_policy(paths: &Paths) -> Result<Policy, HopError> {
    let text = std::fs::read_to_string(paths.policy()).unwrap_or_default();
    Policy::parse(&text).map_err(|error| HopError::Policy(paths.policy(), error))
}

pub async fn run(options: DaemonOptions) -> Result<(), HopError> {
    let paths = options.paths;
    std::fs::create_dir_all(&paths.state)?;
    let me = identity::load(&paths.identity())?;
    let policy = load_policy(&paths)?;
    let store = Store::open(&paths.database())?;
    let listener = TcpListener::bind(&options.listen)
        .await
        .map_err(|error| HopError::Listen(options.listen.clone(), error))?;
    let bound_address = listener.local_addr()?;
    let bound = bound_address.to_string();
    std::fs::write(paths.listening(), &bound)?;
    let control_listener = control::bind(&paths.socket())?;
    let frames_listener = frames::bind(&paths.frames())?;
    let context = Context::new(ContextParts {
        me,
        policy,
        store,
        metrics: Metrics::to_file(paths.metrics()),
        notifier: options.notifier,
        listen: bound.clone(),
        viewer: options.viewer,
    });
    context.metrics.emit(Event::DaemonStarted { listen: bound });
    let services = [
        accept_forever(context.clone(), listener).boxed(),
        control::serve_forever(context.clone(), control_listener).boxed(),
        frames::serve_forever(context.clone(), frames_listener).boxed(),
        outbox::deliver_forever(context.clone()).boxed(),
        inbox::show_forever(context.clone()).boxed(),
        discovery::run(context.clone(), options.beacon, bound_address.port()).boxed(),
        input_watch::run(context.clone(), options.input_watch).boxed(),
    ];
    let peer_links = peers::wanted(&context)
        .into_iter()
        .map(|peer| peers::hold(context.clone(), peer).boxed());
    let tasks: JoinSet<()> = services.into_iter().chain(peer_links).collect();
    tokio::select! {
        _ = tasks.join_all() => Ok(()),
        () = shutdown_signal() => Ok(()),
    }
}

async fn shutdown_signal() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(_) => futures::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        () = terminate => {},
    }
}

async fn accept_forever(context: Shared, listener: TcpListener) {
    futures::stream::repeat(())
        .then(|()| listener.accept())
        .filter_map(|accepted| futures::future::ready(accepted.ok()))
        .for_each(|(stream, remote)| {
            let _ = stream.set_nodelay(true);
            let route = inbound_route(remote);
            tokio::spawn(session::run(
                context.clone(),
                stream,
                Role::Responder,
                route,
            ));
            futures::future::ready(())
        })
        .await;
}

fn inbound_route(remote: SocketAddr) -> Route {
    let candidate = Candidate::for_address(remote, &SystemInterfaces.interfaces());
    Route {
        kind: candidate.kind.to_string(),
        address: remote.to_string(),
    }
}
