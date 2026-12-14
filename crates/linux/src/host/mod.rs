pub mod inject;
pub mod pixels;

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use hop::frames::wire::{CapturedFrame, ClientMessage, DaemonMessage, LocalInput, RoleRequest};
use hop::paths::Paths;
use rustix::time::{ClockId, clock_gettime};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_keyboard, wl_output, wl_registry, wl_seat, wl_shm, wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::canvas::Size;
use crate::events::{Mail, mailbox, wait_for_events};
use crate::frames::{self, FrameClientError};
use crate::latest::Latest;
use crate::shm::shared_file;
use inject::Injection;
use pixels::Shape;

const RETRY_CAPTURE_AFTER: Duration = Duration::from_millis(100);
const IDLE_WAKE: Duration = Duration::from_secs(1);
const WAIT_FOR_HOPD: Duration = Duration::from_secs(60);
const XKB_V1: u32 = 1;

#[derive(Parser)]
#[command(
    name = "hop-host",
    version,
    about = "Show this Wayland desktop to machines the policy allows, and take their input"
)]
struct Cli {
    #[arg(long, env = "HOP_CONFIG_DIR")]
    config_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_STATE_DIR")]
    state_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_OUTPUT")]
    output: Option<String>,
    #[arg(long)]
    cursor: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Frames(#[from] FrameClientError),
    #[error("Wayland: {0}")]
    Wayland(String),
    #[error("the compositor offers no {0}")]
    Missing(&'static str),
    #[error("no output named {0}")]
    NoOutput(String),
    #[error("hopd closed the frame socket: {0}")]
    Closed(String),
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(HostError::Closed(reason)) => {
            eprintln!(
                "hop-host: hopd closed the frame socket ({reason}); the service starts a fresh attachment"
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("hop-host: {error}");
            ExitCode::FAILURE
        }
    }
}

enum Incoming {
    Input(LocalInput),
    Demand(bool),
    Closed(String),
}

impl Incoming {
    fn from_hopd(message: DaemonMessage) -> Option<Incoming> {
        match message {
            DaemonMessage::Input(input) => Some(Incoming::Input(input)),
            DaemonMessage::Demand { wanted } => Some(Incoming::Demand(wanted)),
            _ => None,
        }
    }
}

fn run(cli: Cli) -> Result<(), HostError> {
    let paths = Paths::resolve(cli.config_dir, cli.state_dir);
    let attached = frames::attach_when_up(&paths.frames(), &RoleRequest::Capture, WAIT_FOR_HOPD)?;
    let connection =
        Connection::connect_to_env().map_err(|error| HostError::Wayland(error.to_string()))?;
    let (globals, mut queue) = registry_queue_init::<Host>(&connection)
        .map_err(|error| HostError::Wayland(error.to_string()))?;
    let (mailbox, mail) = mailbox::<Incoming>()?;
    let latest = Arc::new(Latest::<CapturedFrame>::default());
    let reader = attached.reader;
    let inputs = mailbox.clone();
    std::thread::spawn(move || {
        let ended =
            std::iter::repeat_with(|| frames::read_message(&reader)).try_for_each(|message| {
                message.map(|message| {
                    if let Some(incoming) = Incoming::from_hopd(message) {
                        inputs.post(incoming);
                    }
                })
            });
        inputs.post(Incoming::Closed(
            ended
                .err()
                .map_or_else(String::new, |error| error.to_string()),
        ));
    });
    let writer = attached.writer;
    let frames_out = Arc::clone(&latest);
    let closed = mailbox.clone();
    std::thread::spawn(move || {
        let ended = std::iter::repeat_with(|| frames_out.take_when_filled())
            .flatten()
            .try_for_each(|frame| frames::write_message(&writer, &ClientMessage::Frame(frame)));
        closed.post(Incoming::Closed(
            ended
                .err()
                .map_or_else(String::new, |error| error.to_string()),
        ));
    });
    let mut host = Host::new(&globals, &queue.handle(), latest, cli.cursor)?;
    queue
        .roundtrip(&mut host)
        .map_err(|error| HostError::Wayland(error.to_string()))?;
    host.choose_output(cli.output.as_deref())?;
    serve(&mut queue, &mail, &mut host)
}

fn serve(
    queue: &mut EventQueue<Host>,
    mail: &Mail<Incoming>,
    host: &mut Host,
) -> Result<(), HostError> {
    std::iter::repeat(()).try_for_each(|()| {
        wait_for_events(queue, mail, Some(host.next_wake()))?;
        queue
            .dispatch_pending(host)
            .map_err(|error| HostError::Wayland(error.to_string()))?;
        mail.take()
            .into_iter()
            .try_for_each(|incoming| match incoming {
                Incoming::Input(input) => inject(queue, host, input),
                Incoming::Demand(wanted) => {
                    host.demanded(wanted);
                    Ok(())
                }
                Incoming::Closed(reason) => Err(HostError::Closed(reason)),
            })?;
        host.tick(&queue.handle());
        Ok(())
    })
}

fn inject(
    queue: &mut EventQueue<Host>,
    host: &mut Host,
    input: LocalInput,
) -> Result<(), HostError> {
    let sync = |queue: &mut EventQueue<Host>, host: &mut Host| {
        queue
            .roundtrip(host)
            .map(|_| ())
            .map_err(|error| HostError::Wayland(error.to_string()))
    };
    if host.needs_keymap(&input) {
        host.ask_for_keymap(&queue.handle());
        sync(queue, host)?;
    }
    host.inject(&queue.handle(), input);
    match input.marker {
        Some(marker) => {
            sync(queue, host)?;
            host.injected(marker);
            Ok(())
        }
        None => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spec {
    format: wl_shm::Format,
    shape: Shape,
}

struct CaptureBuffer {
    spec: Spec,
    file: File,
    pool: WlShmPool,
    buffer: WlBuffer,
}

struct Pending {
    id: u64,
    frame: ZwlrScreencopyFrameV1,
    echo: Option<u64>,
    with_damage: bool,
    spec: Option<Spec>,
    upside_down: bool,
}

struct Output {
    output: wl_output::WlOutput,
    name: Option<String>,
}

struct Devices {
    pointer_manager: Option<ZwlrVirtualPointerManagerV1>,
    keyboard_manager: Option<ZwpVirtualKeyboardManagerV1>,
    pointer: Option<ZwlrVirtualPointerV1>,
    keyboard: Option<ZwpVirtualKeyboardV1>,
    seat_keyboard: Option<wl_keyboard::WlKeyboard>,
    keymap: Option<(OwnedFd, u32)>,
    seat_has_keyboard: bool,
}

pub struct Host {
    shm: WlShm,
    screencopy: ZwlrScreencopyManagerV1,
    seat: Option<wl_seat::WlSeat>,
    outputs: Vec<Output>,
    output: Option<wl_output::WlOutput>,
    devices: Devices,
    pending: Option<Pending>,
    buffer: Option<CaptureBuffer>,
    next_id: u64,
    retry_at: Option<Instant>,
    frame_size: Option<Size>,
    echo: Option<u64>,
    immediate_next: bool,
    frames_wanted: bool,
    seq: u64,
    latest: Arc<Latest<CapturedFrame>>,
    cursor: bool,
    started: Instant,
}

impl Host {
    fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Host>,
        latest: Arc<Latest<CapturedFrame>>,
        cursor: bool,
    ) -> Result<Host, HostError> {
        let outputs = globals.contents().with_list(|list| {
            list.iter()
                .filter(|global| global.interface == "wl_output")
                .map(|global| Output {
                    output: globals.registry().bind(
                        global.name,
                        global.version.min(4),
                        qh,
                        global.name,
                    ),
                    name: None,
                })
                .collect::<Vec<_>>()
        });
        Ok(Host {
            shm: globals
                .bind(qh, 1..=1, ())
                .map_err(|_| HostError::Missing("wl_shm"))?,
            screencopy: globals
                .bind(qh, 1..=3, ())
                .map_err(|_| HostError::Missing("wlr-screencopy"))?,
            seat: globals.bind(qh, 1..=9, ()).ok(),
            outputs,
            output: None,
            devices: Devices {
                pointer_manager: globals.bind(qh, 1..=2, ()).ok(),
                keyboard_manager: globals.bind(qh, 1..=1, ()).ok(),
                pointer: None,
                keyboard: None,
                seat_keyboard: None,
                keymap: None,
                seat_has_keyboard: false,
            },
            pending: None,
            buffer: None,
            next_id: 1,
            retry_at: None,
            frame_size: None,
            echo: None,
            immediate_next: true,
            frames_wanted: false,
            seq: 0,
            latest,
            cursor,
            started: Instant::now(),
        })
    }

    fn choose_output(&mut self, wanted: Option<&str>) -> Result<(), HostError> {
        let chosen = self
            .outputs
            .iter()
            .find(|output| wanted.is_none_or(|wanted| output.name.as_deref() == Some(wanted)))
            .map(|output| output.output.clone());
        match chosen {
            Some(output) => {
                self.output = Some(output);
                Ok(())
            }
            None => Err(HostError::NoOutput(wanted.unwrap_or("at all").to_owned())),
        }
    }

    fn next_wake(&self) -> Duration {
        self.retry_at
            .map_or(IDLE_WAKE, |at| at.saturating_duration_since(Instant::now()))
    }

    fn demanded(&mut self, wanted: bool) {
        let starting = wanted && !self.frames_wanted;
        self.immediate_next = self.immediate_next || starting;
        self.frames_wanted = wanted;
    }

    fn tick(&mut self, qh: &QueueHandle<Host>) {
        let waiting = self.retry_at.is_some_and(|at| at > Instant::now());
        if !self.frames_wanted || self.pending.is_some() || waiting {
            return;
        }
        let Some(output) = &self.output else {
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        self.retry_at = None;
        let frame = self
            .screencopy
            .capture_output(i32::from(self.cursor), output, qh, id);
        self.pending = Some(Pending {
            id,
            frame,
            echo: self.echo,
            with_damage: !std::mem::take(&mut self.immediate_next),
            spec: None,
            upside_down: false,
        });
    }

    fn captured(&mut self, update: FrameUpdate<'_>) {
        let FrameUpdate {
            id,
            version,
            event,
            qh,
        } = update;
        let Some(pending) = self.pending.as_mut().filter(|pending| pending.id == id) else {
            return;
        };
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                pending.spec = Some(Spec {
                    format,
                    shape: Shape {
                        width,
                        height,
                        stride,
                    },
                });
                if version < 3 {
                    self.copy(qh);
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => self.copy(qh),
            zwlr_screencopy_frame_v1::Event::Flags { flags } => {
                pending.upside_down = flags
                    .into_result()
                    .is_ok_and(|flags| flags.contains(zwlr_screencopy_frame_v1::Flags::YInvert));
            }
            zwlr_screencopy_frame_v1::Event::Ready {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                let presented = (u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo)) * 1_000_000
                    + u64::from(tv_nsec) / 1_000;
                self.publish(presented);
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                self.finish();
                self.retry_at = Some(Instant::now() + RETRY_CAPTURE_AFTER);
            }
            _ => {}
        }
    }

    fn copy(&mut self, qh: &QueueHandle<Host>) {
        let Some(spec) = self.pending.as_ref().and_then(|pending| pending.spec) else {
            return;
        };
        let Some(buffer) = self.buffer_for(spec, qh) else {
            return self.finish();
        };
        let Some(pending) = &self.pending else {
            return;
        };
        match pending.with_damage {
            true => pending.frame.copy_with_damage(&buffer),
            false => pending.frame.copy(&buffer),
        }
    }

    fn buffer_for(&mut self, spec: Spec, qh: &QueueHandle<Host>) -> Option<WlBuffer> {
        let reusable = self
            .buffer
            .as_ref()
            .is_some_and(|buffer| buffer.spec == spec);
        if !reusable {
            let fresh = CaptureBuffer::new(&self.shm, spec, qh).ok()?;
            self.buffer
                .replace(fresh)
                .into_iter()
                .for_each(CaptureBuffer::destroy);
        }
        self.buffer.as_ref().map(|buffer| buffer.buffer.clone())
    }

    fn publish(&mut self, presented_micros: u64) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        pending.frame.destroy();
        let Some(spec) = pending.spec else {
            return;
        };
        let Some(order) = pixels::order_of(spec.format) else {
            return;
        };
        let Some(read) = self
            .buffer
            .as_ref()
            .map(|buffer| read_all(&buffer.file, spec.shape))
        else {
            return;
        };
        let Ok(raw) = read else {
            return;
        };
        let shape = spec.shape;
        self.frame_size = Some(Size::new(shape.width, shape.height));
        self.seq += 1;
        let now = monotonic_micros();
        self.latest.replace(CapturedFrame {
            seq: self.seq,
            age_micros: now.saturating_sub(presented_micros),
            echoes_marker: pending.echo,
            width: shape.width,
            height: shape.height,
            stride: shape.stride,
            pixels: pixels::to_bgra(raw, shape, order, pending.upside_down),
        });
    }

    fn finish(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.frame.destroy();
        }
    }

    fn needs_keymap(&self, input: &LocalInput) -> bool {
        let is_key = matches!(input.kind, hop_proto::InputKind::Key { .. });
        is_key && self.devices.keyboard.is_none() && self.devices.keymap.is_none()
    }

    fn ask_for_keymap(&mut self, qh: &QueueHandle<Host>) {
        let from_seat = self.devices.seat_has_keyboard && self.devices.seat_keyboard.is_none();
        match (from_seat, &self.seat) {
            (true, Some(seat)) => self.devices.seat_keyboard = Some(seat.get_keyboard(qh, ())),
            _ => self.devices.keymap = compiled_keymap().ok(),
        }
    }

    fn inject(&mut self, qh: &QueueHandle<Host>, input: LocalInput) {
        let Some(frame) = self.frame_size else {
            return;
        };
        let time =
            u32::try_from(self.started.elapsed().as_millis() % u128::from(u32::MAX)).unwrap_or(0);
        inject::plan(input.kind, frame)
            .into_iter()
            .for_each(|step| self.perform(qh, step, time));
    }

    fn injected(&mut self, marker: u64) {
        self.echo = Some(marker);
        self.immediate_next = true;
        let waiting_for_damage = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.with_damage);
        if waiting_for_damage {
            self.finish();
        }
    }

    fn perform(&mut self, qh: &QueueHandle<Host>, step: Injection, time: u32) {
        match step {
            Injection::Key { evdev, pressed } => {
                if let Some(keyboard) = self.virtual_keyboard(qh) {
                    keyboard.key(time, evdev, u32::from(pressed));
                }
            }
            Injection::Modifiers { depressed, locked } => {
                if let Some(keyboard) = self.virtual_keyboard(qh) {
                    keyboard.modifiers(depressed, 0, locked, 0);
                }
            }
            pointer_step => {
                if let Some(pointer) = self.virtual_pointer(qh) {
                    point(&pointer, pointer_step, time);
                }
            }
        }
    }

    fn virtual_pointer(&mut self, qh: &QueueHandle<Host>) -> Option<ZwlrVirtualPointerV1> {
        if self.devices.pointer.is_none() {
            let manager = self.devices.pointer_manager.as_ref()?;
            let pointer = match (manager.version() >= 2, &self.output) {
                (true, Some(output)) => manager.create_virtual_pointer_with_output(
                    self.seat.as_ref(),
                    Some(output),
                    qh,
                    (),
                ),
                _ => manager.create_virtual_pointer(self.seat.as_ref(), qh, ()),
            };
            self.devices.pointer = Some(pointer);
        }
        self.devices.pointer.clone()
    }

    fn virtual_keyboard(&mut self, qh: &QueueHandle<Host>) -> Option<ZwpVirtualKeyboardV1> {
        if self.devices.keyboard.is_none() {
            let manager = self.devices.keyboard_manager.as_ref()?;
            let seat = self.seat.as_ref()?;
            let (keymap, size) = self.devices.keymap.as_ref()?;
            let keyboard = manager.create_virtual_keyboard(seat, qh, ());
            keyboard.keymap(XKB_V1, keymap.as_fd(), *size);
            self.devices.keyboard = Some(keyboard);
        }
        self.devices.keyboard.clone()
    }
}

fn point(pointer: &ZwlrVirtualPointerV1, step: Injection, time: u32) {
    use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
    let axis = |vertical: bool| match vertical {
        true => Axis::VerticalScroll,
        false => Axis::HorizontalScroll,
    };
    match step {
        Injection::PointerTo { x, y, extent } => {
            pointer.motion_absolute(time, x, y, extent.width, extent.height)
        }
        Injection::Button { evdev, pressed } => pointer.button(
            time,
            evdev,
            match pressed {
                true => ButtonState::Pressed,
                false => ButtonState::Released,
            },
        ),
        Injection::Wheel { vertical, notches } => {
            pointer.axis_source(AxisSource::Wheel);
            pointer.axis_discrete(
                time,
                axis(vertical),
                Injection::wheel_value(notches),
                notches,
            );
        }
        Injection::Smooth { vertical, pixels } => {
            pointer.axis_source(AxisSource::Finger);
            pointer.axis(time, axis(vertical), pixels);
        }
        Injection::PointerFrame => pointer.frame(),
        Injection::Key { .. } | Injection::Modifiers { .. } => {}
    }
}

fn read_all(file: &File, shape: Shape) -> std::io::Result<Vec<u8>> {
    let mut pixels = vec![0u8; shape.stride as usize * shape.height as usize];
    file.read_exact_at(&mut pixels, 0)?;
    Ok(pixels)
}

fn monotonic_micros() -> u64 {
    let now = clock_gettime(ClockId::Monotonic);
    u64::try_from(now.tv_sec).unwrap_or(0) * 1_000_000
        + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000
}

fn compiled_keymap() -> std::io::Result<(OwnedFd, u32)> {
    let output = std::process::Command::new("xkbcli")
        .args(["compile-keymap", "--layout", "us"])
        .output()?;
    let text = [output.stdout.as_slice(), &[0]].concat();
    let file = shared_file(text.len())?;
    (&file).write_all(&text)?;
    Ok((
        OwnedFd::from(file),
        u32::try_from(text.len()).unwrap_or(u32::MAX),
    ))
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Host {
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

delegate_noop!(Host: ignore WlShm);
delegate_noop!(Host: ignore WlShmPool);
delegate_noop!(Host: ignore WlBuffer);
delegate_noop!(Host: ignore ZwlrScreencopyManagerV1);
delegate_noop!(Host: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Host: ignore ZwlrVirtualPointerV1);
delegate_noop!(Host: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Host: ignore ZwpVirtualKeyboardV1);

impl Dispatch<wl_output::WlOutput, u32> for Host {
    fn event(
        host: &mut Self,
        output: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            host.outputs
                .iter_mut()
                .filter(|known| known.output == *output)
                .for_each(|known| known.name = Some(name.clone()));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Host {
    fn event(
        host: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            host.devices.seat_has_keyboard = capabilities.contains(wl_seat::Capability::Keyboard);
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Host {
    fn event(
        host: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { fd, size, .. } = event {
            host.devices.keymap = Some((fd, size));
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, u64> for Host {
    fn event(
        host: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        id: &u64,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        host.captured(FrameUpdate {
            id: *id,
            version: frame.version(),
            event,
            qh,
        });
    }
}

struct FrameUpdate<'a> {
    id: u64,
    version: u32,
    event: zwlr_screencopy_frame_v1::Event,
    qh: &'a QueueHandle<Host>,
}

impl CaptureBuffer {
    fn new(shm: &WlShm, spec: Spec, qh: &QueueHandle<Host>) -> std::io::Result<CaptureBuffer> {
        let shape = spec.shape;
        let byte_len = shape.stride as usize * shape.height as usize;
        let file = shared_file(byte_len)?;
        let pool = shm.create_pool(
            file.as_fd(),
            i32::try_from(byte_len).map_err(std::io::Error::other)?,
            qh,
            (),
        );
        let signed = |value: u32| i32::try_from(value).unwrap_or(0);
        let buffer = pool.create_buffer(
            0,
            signed(shape.width),
            signed(shape.height),
            signed(shape.stride),
            spec.format,
            qh,
            (),
        );
        Ok(CaptureBuffer {
            spec,
            file,
            pool,
            buffer,
        })
    }

    fn destroy(self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}
