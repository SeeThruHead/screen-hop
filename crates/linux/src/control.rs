use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use hop::control::Request;

const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Reporter(Sender<Request>);

impl Reporter {
    pub fn start(socket: PathBuf) -> Reporter {
        let (sender, requests) = channel::<Request>();
        std::thread::spawn(move || {
            requests.iter().for_each(|request| {
                let _ = ask(&socket, &request);
            })
        });
        Reporter(sender)
    }

    pub fn report(&self, request: Request) {
        let _ = self.0.send(request);
    }
}

pub fn ask(socket: &Path, request: &Request) -> std::io::Result<String> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(CONTROL_TIMEOUT))?;
    stream.set_write_timeout(Some(CONTROL_TIMEOUT))?;
    let text = serde_json::to_string(request).map_err(std::io::Error::other)?;
    (&stream).write_all(format!("{text}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(&stream).read_line(&mut answer)?;
    Ok(answer)
}
