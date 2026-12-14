use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::EventQueue;

pub struct Mailbox<T> {
    sender: Sender<T>,
    bell: Arc<UnixStream>,
}

impl<T> Clone for Mailbox<T> {
    fn clone(&self) -> Self {
        Mailbox {
            sender: self.sender.clone(),
            bell: Arc::clone(&self.bell),
        }
    }
}

pub struct Mail<T> {
    receiver: Receiver<T>,
    bell: UnixStream,
}

pub fn mailbox<T>() -> std::io::Result<(Mailbox<T>, Mail<T>)> {
    let (ring, hear) = UnixStream::pair()?;
    ring.set_nonblocking(true)?;
    hear.set_nonblocking(true)?;
    let (sender, receiver) = channel();
    Ok((
        Mailbox {
            sender,
            bell: Arc::new(ring),
        },
        Mail {
            receiver,
            bell: hear,
        },
    ))
}

impl<T> Mailbox<T> {
    pub fn post(&self, item: T) -> bool {
        let sent = self.sender.send(item).is_ok();
        let _ = (&*self.bell).write(&[1]);
        sent
    }
}

impl<T> Mail<T> {
    pub fn take(&self) -> Vec<T> {
        let mut scratch = [0u8; 256];
        let _ = std::iter::repeat_with(|| (&self.bell).read(&mut scratch))
            .take_while(|read| matches!(read, Ok(count) if *count > 0))
            .count();
        self.receiver.try_iter().collect()
    }
}

pub fn wait_for_events<State>(
    queue: &EventQueue<State>,
    mail: &Mail<impl Sized>,
    timeout: Option<Duration>,
) -> std::io::Result<()> {
    flush(queue)?;
    let Some(guard) = queue.prepare_read() else {
        return Ok(());
    };
    let timeout = timeout.map(|timeout| Timespec {
        tv_sec: i64::try_from(timeout.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(timeout.subsec_nanos()),
    });
    let wayland_ready = {
        let wayland = guard.connection_fd();
        let mut watched = [
            PollFd::new(&wayland, PollFlags::IN),
            PollFd::new(&mail.bell, PollFlags::IN),
        ];
        match poll(&mut watched, timeout.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        !watched[0].revents().is_empty()
    };
    match wayland_ready {
        true => read_ready(guard),
        false => Ok(()),
    }
}

fn flush<State>(queue: &EventQueue<State>) -> std::io::Result<()> {
    match queue.flush() {
        Ok(()) => Ok(()),
        Err(wayland_client::backend::WaylandError::Io(error))
            if error.kind() == ErrorKind::WouldBlock =>
        {
            Ok(())
        }
        Err(error) => Err(std::io::Error::other(error.to_string())),
    }
}

fn read_ready(guard: wayland_client::backend::ReadEventsGuard) -> std::io::Result<()> {
    match guard.read() {
        Ok(_) => Ok(()),
        Err(wayland_client::backend::WaylandError::Io(error))
            if error.kind() == ErrorKind::WouldBlock =>
        {
            Ok(())
        }
        Err(error) => Err(std::io::Error::other(error.to_string())),
    }
}
