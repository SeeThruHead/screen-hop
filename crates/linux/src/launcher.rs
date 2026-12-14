use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use hop::view::{BackAnswer, BackOutcome, LauncherRequest, ViewAnswer, ViewRequest};

const LAUNCHER_TIMEOUT: Duration = Duration::from_secs(2);

pub enum Call {
    Show(ViewRequest),
    Back(Sender<BackOutcome>),
}

pub fn ask(socket: &Path, request: &ViewRequest) -> std::io::Result<ViewAnswer> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(LAUNCHER_TIMEOUT))?;
    stream.set_write_timeout(Some(LAUNCHER_TIMEOUT))?;
    let text = serde_json::to_string(request).map_err(std::io::Error::other)?;
    (&stream).write_all(format!("{text}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(&stream).read_line(&mut answer)?;
    serde_json::from_str(answer.trim()).map_err(std::io::Error::other)
}

pub fn bind_unless_running(socket: &Path) -> std::io::Result<Option<UnixListener>> {
    if UnixStream::connect(socket).is_ok() {
        return Ok(None);
    }
    let _ = std::fs::remove_file(socket);
    UnixListener::bind(socket).map(Some)
}

pub fn serve(listener: UnixListener, on_call: impl Fn(Call) + Send + 'static) {
    std::thread::spawn(move || {
        listener
            .incoming()
            .filter_map(Result::ok)
            .for_each(|stream| answer(&stream, &on_call))
    });
}

fn answer(stream: &UnixStream, on_call: &impl Fn(Call)) {
    let _ = stream.set_read_timeout(Some(LAUNCHER_TIMEOUT));
    let _ = stream.set_write_timeout(Some(LAUNCHER_TIMEOUT));
    let mut line = String::new();
    let request = BufReader::new(stream)
        .read_line(&mut line)
        .ok()
        .and_then(|_| serde_json::from_str::<LauncherRequest>(line.trim()).ok());
    let reply = match request {
        Some(LauncherRequest::Show(request)) => {
            on_call(Call::Show(request));
            serde_json::to_string(&ViewAnswer { accepted: true })
        }
        Some(LauncherRequest::Back(_)) => serde_json::to_string(&BackAnswer {
            back: back_through(on_call),
        }),
        None => serde_json::to_string(&ViewAnswer { accepted: false }),
    };
    let _ = (&*stream).write_all(format!("{}\n", reply.unwrap_or_default()).as_bytes());
}

fn back_through(on_call: &impl Fn(Call)) -> BackOutcome {
    let (outcome, went) = channel();
    on_call(Call::Back(outcome));
    went.recv_timeout(LAUNCHER_TIMEOUT)
        .unwrap_or(BackOutcome::NothingToGoBackTo)
}
