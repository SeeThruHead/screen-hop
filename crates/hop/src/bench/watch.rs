use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use hop_proto::InputKind;

use crate::frames::canvas::{Canvas, Size};
use crate::frames::client::{self, FrameClientError};
use crate::frames::wire::{
    ClientMessage, DaemonMessage, LinkState, LocalInput, RoleRequest, TileBatch,
};

const FULL_FRAME_SHARE: f64 = 0.9;

#[derive(Debug, Clone)]
pub struct WatchPlan {
    pub peer: String,
    pub duration: Duration,
    pub marker_every: Duration,
    pub send_input: bool,
}

#[derive(Debug, Clone)]
pub struct Watched {
    pub canvas: Canvas,
    pub link: Option<LinkState>,
    pub echoes_micros: Vec<u64>,
    pub markers_sent: u64,
    pub batches: u64,
    pub full_frames: u64,
    pub painting_for: Duration,
    pub attach_to_first_picture: Option<Duration>,
}

impl Watched {
    pub fn frame(&self) -> Option<Size> {
        let size = self.canvas.size();
        (size.width > 0 && size.height > 0).then_some(size)
    }

    pub fn full_frames_per_second(&self) -> Option<f64> {
        let seconds = self.painting_for.as_secs_f64();
        (self.full_frames >= 2 && seconds > 0.0).then(|| self.full_frames as f64 / seconds)
    }

    pub fn batches_per_second(&self) -> Option<f64> {
        let seconds = self.painting_for.as_secs_f64();
        (self.batches >= 2 && seconds > 0.0).then(|| self.batches as f64 / seconds)
    }
}

#[derive(Debug, Clone)]
struct Watch {
    canvas: Canvas,
    link: Option<LinkState>,
    awaiting_echo: BTreeMap<u64, Instant>,
    echoes_micros: Vec<u64>,
    markers_sent: u64,
    batches: u64,
    full_frames: u64,
    attaching_at: Instant,
    first_picture_at: Option<Instant>,
    next_marker_at: Instant,
}

enum Happening {
    Message(Instant, DaemonMessage),
    MarkerDue(Instant),
    Ended,
}

type Step = ControlFlow<Result<Watch, FrameClientError>, Watch>;

struct Session<'a> {
    plan: &'a WatchPlan,
    writer: UnixStream,
    messages: mpsc::Receiver<(Instant, DaemonMessage)>,
    ends_at: Instant,
}

pub fn watch(frames: &Path, plan: &WatchPlan) -> Result<Watched, FrameClientError> {
    let attaching_at = Instant::now();
    let attached = client::attach(
        frames,
        RoleRequest::Viewer {
            peer: plan.peer.clone(),
        },
    )?;
    let started = Instant::now();
    let session = Session {
        plan,
        writer: attached.writer,
        messages: forward_messages(attached.reader),
        ends_at: started + plan.duration,
    };
    let watched = std::iter::repeat(()).try_fold(Watch::new(attaching_at, started), |watch, ()| {
        let happening = session.next_happening(&watch);
        session.react(watch, happening)
    });
    let watch = match watched {
        ControlFlow::Break(result) => result?,
        ControlFlow::Continue(watch) => watch,
    };
    let _ = session.writer.shutdown(std::net::Shutdown::Both);
    Ok(watch.finished(session.ends_at))
}

fn forward_messages(reader: UnixStream) -> mpsc::Receiver<(Instant, DaemonMessage)> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        std::iter::repeat_with(|| client::read_message(&reader))
            .map_while(Result::ok)
            .try_for_each(|message| sender.send((Instant::now(), message)))
    });
    receiver
}

impl Session<'_> {
    fn next_happening(&self, watch: &Watch) -> Happening {
        let now = Instant::now();
        if now >= self.ends_at {
            return Happening::Ended;
        }
        let wake_at = watch.next_marker_at.min(self.ends_at);
        match self
            .messages
            .recv_timeout(wake_at.saturating_duration_since(now))
        {
            Ok((at, message)) => Happening::Message(at, message),
            Err(RecvTimeoutError::Timeout) if Instant::now() >= self.ends_at => Happening::Ended,
            Err(RecvTimeoutError::Timeout) => Happening::MarkerDue(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => Happening::Ended,
        }
    }

    fn react(&self, watch: Watch, happening: Happening) -> Step {
        match happening {
            Happening::Ended => ControlFlow::Break(Ok(watch)),
            Happening::Message(at, message) => continue_or_fail(watch.observe(at, message)),
            Happening::MarkerDue(at) => {
                self.mark(watch.after_marker(at, self.plan.marker_every), at)
            }
        }
    }

    fn mark(&self, watch: Watch, at: Instant) -> Step {
        let Some(marker) = watch.next_marker(self.plan.send_input) else {
            return ControlFlow::Continue(watch);
        };
        continue_or_fail(send_marker(&self.writer, marker).map(|()| watch.marked(marker, at)))
    }
}

fn continue_or_fail(result: Result<Watch, FrameClientError>) -> Step {
    match result {
        Ok(watch) => ControlFlow::Continue(watch),
        Err(error) => ControlFlow::Break(Err(error)),
    }
}

fn send_marker(writer: &UnixStream, marker: u64) -> Result<(), FrameClientError> {
    let corner = i32::try_from(marker % 2).unwrap_or(0) * 8 + 4;
    client::write_message(
        writer,
        &ClientMessage::Input(LocalInput {
            marker: Some(marker),
            kind: InputKind::Move {
                x: corner,
                y: corner,
            },
        }),
    )?;
    Ok(())
}

impl Watch {
    fn next_marker(&self, send_input: bool) -> Option<u64> {
        let carries_input = self.link.is_some_and(|link| link.up && link.input);
        let painting = self.first_picture_at.is_some();
        (send_input && carries_input && painting).then_some(self.markers_sent + 1)
    }

    fn new(attaching_at: Instant, started: Instant) -> Watch {
        Watch {
            canvas: Canvas::default(),
            link: None,
            awaiting_echo: BTreeMap::new(),
            echoes_micros: Vec::new(),
            markers_sent: 0,
            batches: 0,
            full_frames: 0,
            attaching_at,
            first_picture_at: None,
            next_marker_at: started,
        }
    }

    fn observe(self, at: Instant, message: DaemonMessage) -> Result<Watch, FrameClientError> {
        match message {
            DaemonMessage::Link(link) => Ok(Watch {
                link: Some(link),
                ..self
            }),
            DaemonMessage::Tiles(batch) => self.painted(at, &batch),
            _ => Ok(self),
        }
    }

    fn painted(self, at: Instant, batch: &TileBatch) -> Result<Watch, FrameClientError> {
        let canvas = self
            .canvas
            .apply(batch)
            .map_err(|error| FrameClientError::Io(std::io::Error::other(error.to_string())))?;
        let echoed = batch
            .echoes_marker
            .and_then(|marker| self.awaiting_echo.get(&marker).map(|sent| (marker, *sent)));
        let echoes_micros = match echoed {
            Some((_, sent)) => [
                self.echoes_micros,
                vec![u64::try_from(at.duration_since(sent).as_micros()).unwrap_or(u64::MAX)],
            ]
            .concat(),
            None => self.echoes_micros,
        };
        let awaiting_echo = match echoed {
            Some((marker, _)) => self
                .awaiting_echo
                .into_iter()
                .filter(|(waiting, _)| *waiting > marker)
                .collect(),
            None => self.awaiting_echo,
        };
        let counts = self.first_picture_at.is_some();
        Ok(Watch {
            canvas,
            awaiting_echo,
            echoes_micros,
            batches: self.batches + u64::from(counts),
            full_frames: self.full_frames + u64::from(counts && covers_frame(batch)),
            first_picture_at: self.first_picture_at.or(Some(at)),
            ..self
        })
    }

    fn marked(self, marker: u64, at: Instant) -> Watch {
        Watch {
            awaiting_echo: self
                .awaiting_echo
                .into_iter()
                .chain([(marker, at)])
                .collect(),
            markers_sent: marker,
            ..self
        }
    }

    fn after_marker(self, at: Instant, every: Duration) -> Watch {
        Watch {
            next_marker_at: at + every,
            ..self
        }
    }

    fn finished(self, ends_at: Instant) -> Watched {
        Watched {
            painting_for: self
                .first_picture_at
                .map(|first| ends_at.saturating_duration_since(first))
                .unwrap_or_default(),
            attach_to_first_picture: self
                .first_picture_at
                .map(|first| first.saturating_duration_since(self.attaching_at)),
            canvas: self.canvas,
            link: self.link,
            echoes_micros: self.echoes_micros,
            markers_sent: self.markers_sent,
            batches: self.batches,
            full_frames: self.full_frames,
        }
    }
}

fn covers_frame(batch: &TileBatch) -> bool {
    let frame = u64::from(batch.width) * u64::from(batch.height);
    let covered: u64 = batch
        .tiles
        .iter()
        .map(|tile| u64::from(tile.rect.width) * u64::from(tile.rect.height))
        .sum();
    frame > 0 && covered as f64 >= frame as f64 * FULL_FRAME_SHARE
}
