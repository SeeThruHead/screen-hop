use std::pin::Pin;
use std::sync::Arc;

use futures::{Sink, Stream, StreamExt, TryStreamExt};
use hop_policy::MachineKey;
use snow::{HandshakeState, StatelessTransportState};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::message::{Message, decode, encode};

const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"screen-hop/1";
const NOISE_MAX: usize = 65535;
const TAG: usize = 16;
const CHUNK: usize = NOISE_MAX - TAG - 1;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MORE: u8 = 1;
const LAST: u8 = 0;

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("connection failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("encryption failed: {0}")]
    Noise(#[from] snow::Error),
    #[error("peer sent a message this version cannot read: {0}")]
    Decode(#[from] postcard::Error),
    #[error("peer did not present a usable machine key")]
    NoRemoteKey,
    #[error("peer sent a message over {MAX_MESSAGE_BYTES} bytes")]
    TooLarge,
    #[error("peer sent a malformed record")]
    Malformed,
}

pub struct Identity {
    private: [u8; 32],
    public: MachineKey,
}

impl Identity {
    pub fn generate() -> Result<Identity, ProtoError> {
        let keypair = snow::Builder::new(params()).generate_keypair()?;
        let private = <[u8; 32]>::try_from(keypair.private.as_slice())
            .map_err(|_| ProtoError::NoRemoteKey)?;
        let public = MachineKey::from_slice(&keypair.public).ok_or(ProtoError::NoRemoteKey)?;
        Ok(Identity { private, public })
    }

    pub fn from_parts(private: [u8; 32], public: MachineKey) -> Identity {
        Identity { private, public }
    }

    pub fn public(&self) -> MachineKey {
        self.public
    }

    pub fn private_bytes(&self) -> &[u8; 32] {
        &self.private
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Initiator,
    Responder,
}

pub type Incoming = Pin<Box<dyn Stream<Item = Result<Message, ProtoError>> + Send>>;
pub type Outgoing = Pin<Box<dyn Sink<Message, Error = ProtoError> + Send>>;

type ReadMessage<'a, R> =
    Pin<Box<dyn Future<Output = Result<(Message, R, u64), ProtoError>> + Send + 'a>>;

pub struct Session {
    pub remote: MachineKey,
    pub handshake_hash: Vec<u8>,
    pub incoming: Incoming,
    pub outgoing: Outgoing,
}

fn params() -> snow::params::NoiseParams {
    NOISE_PARAMS
        .parse()
        .unwrap_or_else(|_| unreachable!("constant noise parameters parse"))
}

pub async fn secure<S>(io: S, identity: &Identity, role: Role) -> Result<Session, ProtoError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (reader, writer) = tokio::io::split(io);
    let builder = snow::Builder::new(params())
        .prologue(PROLOGUE)?
        .local_private_key(&identity.private)?;
    let state = match role {
        Role::Initiator => builder.build_initiator()?,
        Role::Responder => builder.build_responder()?,
    };
    let (state, reader, writer) = run_handshake(state, role, reader, writer).await?;
    let remote = state
        .get_remote_static()
        .and_then(MachineKey::from_slice)
        .ok_or(ProtoError::NoRemoteKey)?;
    let handshake_hash = state.get_handshake_hash().to_vec();
    let transport = Arc::new(state.into_stateless_transport_mode()?);
    Ok(Session {
        remote,
        handshake_hash,
        incoming: incoming(reader, Arc::clone(&transport)),
        outgoing: outgoing(writer, transport),
    })
}

enum Step {
    Send,
    Receive,
}

async fn run_handshake<R, W>(
    state: HandshakeState,
    role: Role,
    reader: R,
    writer: W,
) -> Result<(HandshakeState, R, W), ProtoError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let steps = match role {
        Role::Initiator => [Step::Send, Step::Receive, Step::Send],
        Role::Responder => [Step::Receive, Step::Send, Step::Receive],
    };
    futures::stream::iter(steps)
        .map(Ok)
        .try_fold(
            (state, reader, writer),
            |(state, reader, writer), step| async move {
                match step {
                    Step::Send => send_handshake(state, writer)
                        .await
                        .map(|(state, writer)| (state, reader, writer)),
                    Step::Receive => receive_handshake(state, reader)
                        .await
                        .map(|(state, reader)| (state, reader, writer)),
                }
            },
        )
        .await
}

async fn send_handshake<W: AsyncWrite + Unpin>(
    mut state: HandshakeState,
    writer: W,
) -> Result<(HandshakeState, W), ProtoError> {
    let mut record = vec![0u8; NOISE_MAX];
    let length = state.write_message(&[], &mut record)?;
    let writer = write_record(writer, &record[..length]).await?;
    Ok((state, writer))
}

async fn receive_handshake<R: AsyncRead + Unpin>(
    mut state: HandshakeState,
    reader: R,
) -> Result<(HandshakeState, R), ProtoError> {
    let (record, reader) = read_record(reader).await?;
    let mut payload = vec![0u8; NOISE_MAX];
    state.read_message(&record, &mut payload)?;
    Ok((state, reader))
}

async fn write_record<W: AsyncWrite + Unpin>(
    mut writer: W,
    record: &[u8],
) -> Result<W, ProtoError> {
    let length = u16::try_from(record.len()).map_err(|_| ProtoError::TooLarge)?;
    writer.write_all(&length.to_be_bytes()).await?;
    writer.write_all(record).await?;
    Ok(writer)
}

async fn read_record<R: AsyncRead + Unpin>(mut reader: R) -> Result<(Vec<u8>, R), ProtoError> {
    let length = reader.read_u16().await?;
    let mut record = vec![0u8; usize::from(length)];
    reader.read_exact(&mut record).await?;
    Ok((record, reader))
}

fn incoming<R>(reader: R, transport: Arc<StatelessTransportState>) -> Incoming
where
    R: AsyncRead + Unpin + Send + 'static,
{
    Box::pin(futures::stream::try_unfold(
        (reader, 0u64, transport),
        |(reader, nonce, transport)| async move {
            match read_message(reader, &transport, nonce, Vec::new()).await {
                Ok((message, reader, nonce)) => Ok(Some((message, (reader, nonce, transport)))),
                Err(ProtoError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        },
    ))
}

fn read_message<R>(
    reader: R,
    transport: &StatelessTransportState,
    nonce: u64,
    assembled: Vec<Vec<u8>>,
) -> ReadMessage<'_, R>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    Box::pin(async move {
        let (record, reader) = read_record(reader).await?;
        let mut plain = vec![0u8; record.len()];
        let length = transport.read_message(nonce, &record, &mut plain)?;
        let (flag, chunk) = plain[..length].split_first().ok_or(ProtoError::Malformed)?;
        let assembled: Vec<Vec<u8>> = assembled.into_iter().chain([chunk.to_vec()]).collect();
        if assembled.iter().map(Vec::len).sum::<usize>() > MAX_MESSAGE_BYTES {
            return Err(ProtoError::TooLarge);
        }
        match *flag {
            LAST => Ok((decode(&assembled.concat())?, reader, nonce + 1)),
            MORE => read_message(reader, transport, nonce + 1, assembled).await,
            _ => Err(ProtoError::Malformed),
        }
    })
}

fn outgoing<W>(writer: W, transport: Arc<StatelessTransportState>) -> Outgoing
where
    W: AsyncWrite + Unpin + Send + 'static,
{
    Box::pin(futures::sink::unfold(
        (writer, 0u64, transport),
        |(writer, nonce, transport), message: Message| async move {
            let (writer, nonce) = write_message(writer, &transport, nonce, &message).await?;
            Ok::<_, ProtoError>((writer, nonce, transport))
        },
    ))
}

async fn write_message<W: AsyncWrite + Unpin>(
    writer: W,
    transport: &StatelessTransportState,
    nonce: u64,
    message: &Message,
) -> Result<(W, u64), ProtoError> {
    let bytes = encode(message)?;
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(ProtoError::TooLarge);
    }
    let chunks: Vec<&[u8]> = match bytes.is_empty() {
        true => vec![&bytes[..]],
        false => bytes.chunks(CHUNK).collect(),
    };
    let last = chunks.len() - 1;
    let (mut writer, nonce) = futures::stream::iter(chunks.into_iter().enumerate())
        .map(Ok)
        .try_fold(
            (writer, nonce),
            |(writer, nonce), (index, chunk)| async move {
                let flag = if index == last { LAST } else { MORE };
                let plain: Vec<u8> = [&[flag][..], chunk].concat();
                let mut record = vec![0u8; plain.len() + TAG];
                let length = transport.write_message(nonce, &plain, &mut record)?;
                let writer = write_record(writer, &record[..length]).await?;
                Ok::<_, ProtoError>((writer, nonce + 1))
            },
        )
        .await?;
    writer.flush().await?;
    Ok((writer, nonce))
}
