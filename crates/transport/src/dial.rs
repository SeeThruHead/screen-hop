use std::net::SocketAddr;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use hop_policy::ReachAddress;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

use crate::link::Candidate;

#[derive(Debug, thiserror::Error)]
pub enum DialError {
    #[error("no address is known for this machine")]
    NoCandidates,
    #[error("every address failed; last tried {address} ({kind}): {reason}")]
    AllFailed {
        address: SocketAddr,
        kind: crate::LinkKind,
        reason: String,
    },
}

pub trait Backend: Send + Sync + 'static {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    fn connect(&self, candidate: Candidate) -> BoxFuture<'static, std::io::Result<Self::Stream>>;
}

#[derive(Debug, Clone, Copy)]
pub struct Tcp {
    pub attempt_timeout: Duration,
}

impl Backend for Tcp {
    type Stream = TcpStream;

    fn connect(&self, candidate: Candidate) -> BoxFuture<'static, std::io::Result<TcpStream>> {
        let attempt_timeout = self.attempt_timeout;
        async move {
            let stream =
                tokio::time::timeout(attempt_timeout, TcpStream::connect(candidate.address))
                    .await
                    .map_err(|_| {
                        std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out")
                    })??;
            stream.set_nodelay(true)?;
            Ok(stream)
        }
        .boxed()
    }
}

pub async fn dial_best<B: Backend>(
    backend: &B,
    candidates: &[Candidate],
) -> Result<(Candidate, B::Stream), DialError> {
    let first_failure: Result<(Candidate, B::Stream), DialError> = Err(DialError::NoCandidates);
    let attempts: Vec<(Candidate, Connecting<B::Stream>)> = candidates
        .iter()
        .map(|candidate| (*candidate, backend.connect(*candidate)))
        .collect();
    futures::stream::iter(attempts)
        .fold(
            first_failure,
            |outcome, (candidate, connecting)| async move {
                match outcome {
                    Ok(connected) => Ok(connected),
                    Err(_) => connecting
                        .await
                        .map(|stream| (candidate, stream))
                        .map_err(|error| DialError::AllFailed {
                            address: candidate.address,
                            kind: candidate.kind,
                            reason: error.to_string(),
                        }),
                }
            },
        )
        .await
}

type Connecting<S> = BoxFuture<'static, std::io::Result<S>>;

pub async fn dial_faster<B: Backend>(
    backend: &B,
    candidates: &[Candidate],
    current: &Candidate,
) -> Option<(Candidate, B::Stream)> {
    let faster: Vec<Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.is_faster_than(current))
        .copied()
        .collect();
    match faster.is_empty() {
        true => None,
        false => dial_best(backend, &faster).await.ok(),
    }
}

pub async fn resolve(reach: &[ReachAddress]) -> Vec<SocketAddr> {
    let lookups = reach
        .iter()
        .map(|address| lookup(address.host().to_owned(), address.port()));
    futures::future::join_all(lookups)
        .await
        .into_iter()
        .flatten()
        .collect()
}

async fn lookup(host: String, port: u16) -> Vec<SocketAddr> {
    tokio::net::lookup_host((host.as_str(), port))
        .await
        .map(Iterator::collect::<Vec<_>>)
        .unwrap_or_default()
}
