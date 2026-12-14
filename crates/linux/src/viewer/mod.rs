mod button;
mod damage;
pub mod seat;
mod window;

pub use damage::DamageLog;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use hop::control::Request;
use hop::frames::wire::{
    ClientMessage, DaemonMessage, LinkState, LocalInput, RoleRequest, TileBatch,
};
use hop::paths::Paths;
use hop::view::{BackOutcome, ViewReason, ViewRequest, unix_micros};
use hop_policy::MachineName;
use hop_proto::InputKind;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{self, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::canvas::{Canvas, damage_of};
use crate::control::Reporter;
use crate::events::{Mailbox, mailbox, wait_for_events};
use crate::frames;
use crate::hyprland::{self, HyprSocket, Place};
use crate::keys::PIXELS_PER_NOTCH;
use crate::launcher;
use seat::{Action, Seat, SeatEvent};
use window::{BufferTag, Globals, SurfaceTag, Window};

const RETRY_AFTER: Duration = Duration::from_secs(1);
const RATE_EVERY: Duration = Duration::from_secs(5);
const MARKERS_KEPT: usize = 256;
const WHEEL_UNITS_PER_NOTCH: i32 = 120;

#[derive(Parser)]
#[command(
    name = "hop-viewer",
    version,
    about = "Show another machine's screen on this Wayland desktop"
)]
struct Cli {
    #[arg(long, env = "HOP_CONFIG_DIR", global = true)]
    config_dir: Option<PathBuf>,
    #[arg(long, env = "HOP_STATE_DIR", global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long)]
        warm: Vec<String>,
    },
    Show {
        peer: String,
        #[arg(long)]
        requested_at_micros: Option<u64>,
        #[arg(long, value_enum, default_value = "command")]
        reason: ReasonArg,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ReasonArg {
    Click,
    Command,
}

#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("cannot reach the Wayland compositor: {0}")]
    Wayland(String),
    #[error("{0} is not a machine name")]
    BadPeer(String),
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    let paths = Paths::resolve(cli.config_dir, cli.state_dir);
    let outcome = match cli.command {
        Command::Serve { warm } => serve(&paths, vec![], &warm),
        Command::Show {
            peer,
            requested_at_micros,
            reason,
        } => {
            let request = ViewRequest {
                peer,
                requested_at_micros: requested_at_micros.unwrap_or_else(unix_micros),
                reason: match reason {
                    ReasonArg::Click => ViewReason::Click,
                    ReasonArg::Command => ViewReason::Command,
                },
            };
            show(&paths, request)
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hop-viewer: {error}");
            ExitCode::FAILURE
        }
    }
}

fn show(paths: &Paths, request: ViewRequest) -> Result<(), ViewerError> {
    match launcher::ask(&paths.viewer(), &request) {
        Ok(_) => Ok(()),
        Err(_) => serve(paths, vec![request], &[]),
    }
}

fn serve(paths: &Paths, initial: Vec<ViewRequest>, warm: &[String]) -> Result<(), ViewerError> {
    std::fs::create_dir_all(&paths.state)?;
    let Some(listener) = launcher::bind_unless_running(&paths.viewer())? else {
        initial
            .iter()
            .try_for_each(|request| launcher::ask(&paths.viewer(), request).map(|_| ()))?;
        return Ok(());
    };
    let (mailbox, mail) = mailbox::<Incoming>()?;
    let shows = mailbox.clone();
    launcher::serve(listener, move |call| {
        shows.post(match call {
            launcher::Call::Show(request) => Incoming::Show(request),
            launcher::Call::Back(outcome) => Incoming::Back(outcome),
        });
    });
    let connection =
        Connection::connect_to_env().map_err(|error| ViewerError::Wayland(error.to_string()))?;
    let (globals, mut queue) = registry_queue_init::<Viewer>(&connection)
        .map_err(|error| ViewerError::Wayland(error.to_string()))?;
    let qh = queue.handle();
    let mut viewer = Viewer::new(paths, &globals, &qh, mailbox.clone())?;
    warm.iter().try_for_each(|peer| {
        MachineName::parse(peer)
            .map(|peer| viewer.view(&peer).map(|_| ()).unwrap_or(()))
            .map_err(|_| ViewerError::BadPeer(peer.clone()))
    })?;
    initial.into_iter().for_each(|request| {
        mailbox.post(Incoming::Show(request));
    });
    run(&mut queue, &mail, &mut viewer)
}

fn run(
    queue: &mut EventQueue<Viewer>,
    mail: &crate::events::Mail<Incoming>,
    viewer: &mut Viewer,
) -> Result<(), ViewerError> {
    std::iter::repeat(()).try_for_each(|()| {
        wait_for_events(queue, mail, Some(viewer.next_wake()))?;
        queue
            .dispatch_pending(viewer)
            .map_err(|error| ViewerError::Wayland(error.to_string()))?;
        mail.take()
            .into_iter()
            .for_each(|incoming| viewer.handle(incoming));
        viewer.tick();
        Ok(())
    })
}

pub enum Incoming {
    Show(ViewRequest),
    Back(Sender<BackOutcome>),
    Attached {
        peer: MachineName,
        input: Sender<LocalInput>,
    },
    Message {
        peer: MachineName,
        message: DaemonMessage,
    },
    Detached {
        peer: MachineName,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attachment {
    Connecting,
    Attached,
    RetryAt(Instant),
}

struct Echo {
    marker: u64,
    sent: Instant,
    generation: u64,
}

struct Rate {
    since: Instant,
    presented: u64,
    batches: u64,
}

struct View {
    canvas: Canvas,
    damage: DamageLog,
    link: LinkState,
    attachment: Attachment,
    input: Option<Sender<LocalInput>>,
    window: Option<Window>,
    awaiting_shown: Option<ViewRequest>,
    markers: HashMap<u64, Instant>,
    echoes: Vec<Echo>,
    rate: Rate,
}

pub struct Viewer {
    paths: Paths,
    globals: Globals,
    qh: QueueHandle<Viewer>,
    mailbox: Mailbox<Incoming>,
    reporter: Reporter,
    hyprland: Option<HyprSocket>,
    back_to: Option<Place>,
    seat: Seat,
    cursor: Option<WpCursorShapeDeviceV1>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    views: BTreeMap<MachineName, View>,
    next_marker: u64,
}

impl Viewer {
    fn new(
        paths: &Paths,
        globals: &GlobalList,
        qh: &QueueHandle<Viewer>,
        mailbox: Mailbox<Incoming>,
    ) -> Result<Viewer, ViewerError> {
        let missing = |name: &str| ViewerError::Wayland(format!("the compositor has no {name}"));
        let viewer_globals = Globals {
            compositor: globals
                .bind(qh, 4..=6, ())
                .map_err(|_| missing("wl_compositor"))?,
            subcompositor: globals
                .bind(qh, 1..=1, ())
                .map_err(|_| missing("wl_subcompositor"))?,
            shm: globals.bind(qh, 1..=1, ()).map_err(|_| missing("wl_shm"))?,
            wm_base: globals
                .bind(qh, 1..=5, ())
                .map_err(|_| missing("xdg_wm_base"))?,
            viewporter: globals.bind::<WpViewporter, _, _>(qh, 1..=1, ()).ok(),
            fractional: globals
                .bind::<WpFractionalScaleManagerV1, _, _>(qh, 1..=1, ())
                .ok(),
            inhibit: globals
                .bind::<ZwpKeyboardShortcutsInhibitManagerV1, _, _>(qh, 1..=1, ())
                .ok(),
            cursor_shape: globals
                .bind::<WpCursorShapeManagerV1, _, _>(qh, 1..=1, ())
                .ok(),
            seat: globals.bind(qh, 5..=9, ()).ok(),
        };
        Ok(Viewer {
            paths: paths.clone(),
            globals: viewer_globals,
            qh: qh.clone(),
            mailbox,
            reporter: Reporter::start(paths.socket()),
            hyprland: HyprSocket::from_env(),
            back_to: None,
            seat: Seat::default(),
            cursor: None,
            pointer: None,
            keyboard: None,
            views: BTreeMap::new(),
            next_marker: unix_micros().max(1),
        })
    }

    fn view(&mut self, peer: &MachineName) -> Option<&mut View> {
        if !self.views.contains_key(peer) {
            attach_in_background(&self.paths, peer.clone(), self.mailbox.clone());
            self.views.insert(peer.clone(), View::new());
        }
        self.views.get_mut(peer)
    }

    fn handle(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Show(request) => self.show(request),
            Incoming::Back(outcome) => {
                let _ = outcome.send(self.back_when_asked());
            }
            Incoming::Attached { peer, input } => {
                if let Some(view) = self.views.get_mut(&peer) {
                    view.input = Some(input);
                    view.attachment = Attachment::Attached;
                }
            }
            Incoming::Message { peer, message } => self.receive(&peer, message),
            Incoming::Detached { peer, reason } => {
                eprintln!("hop-viewer: frame socket for {peer}: {reason}");
                if let Some(view) = self.views.get_mut(&peer) {
                    view.input = None;
                    view.link = LinkState {
                        up: false,
                        pixels: false,
                        input: false,
                    };
                    view.attachment = Attachment::RetryAt(Instant::now() + RETRY_AFTER);
                }
            }
        }
    }

    fn show(&mut self, request: ViewRequest) {
        let Ok(peer) = MachineName::parse(&request.peer) else {
            return eprintln!("hop-viewer: {} is not a machine name", request.peer);
        };
        let window_open = self
            .views
            .get(&peer)
            .is_some_and(|view| view.window.is_some());
        if let Some(hyprland) = &self.hyprland {
            self.back_to =
                hyprland::remember_unless_ours(hyprland, std::process::id(), self.back_to.take());
            hyprland::bring_forward(hyprland, &peer, window_open);
        }
        if self.view(&peer).is_none() {
            return;
        }
        let globals = &self.globals;
        let qh = &self.qh;
        let Some(view) = self.views.get_mut(&peer) else {
            return;
        };
        let window = view
            .window
            .get_or_insert_with(|| Window::open(globals, qh, &peer));
        window.present_soon();
        view.awaiting_shown = Some(request);
    }

    fn receive(&mut self, peer: &MachineName, message: DaemonMessage) {
        let Some(view) = self.views.get_mut(peer) else {
            return;
        };
        match message {
            DaemonMessage::Link(link) => view.link = link,
            DaemonMessage::Tiles(batch) => view.apply(peer, &batch),
            _ => {}
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let retries: Vec<MachineName> = self
            .views
            .iter()
            .filter(|(_, view)| matches!(view.attachment, Attachment::RetryAt(at) if at <= now))
            .map(|(peer, _)| peer.clone())
            .collect();
        retries.into_iter().for_each(|peer| {
            if let Some(view) = self.views.get_mut(&peer) {
                view.attachment = Attachment::Connecting;
            }
            attach_in_background(&self.paths, peer, self.mailbox.clone());
        });
        let qh = self.qh.clone();
        let shm = self.globals.shm.clone();
        let reporter = self.reporter.clone();
        self.views
            .iter_mut()
            .for_each(|(peer, view)| view.present(peer, &qh, &shm, &reporter));
    }

    fn next_wake(&self) -> Duration {
        let now = Instant::now();
        self.views
            .values()
            .filter_map(|view| match view.attachment {
                Attachment::RetryAt(at) => Some(at.saturating_duration_since(now)),
                _ => None,
            })
            .fold(RATE_EVERY, Duration::min)
    }

    fn seat_event(&mut self, event: SeatEvent) {
        let (seat, actions) = std::mem::take(&mut self.seat).step(event);
        self.seat = seat;
        actions.into_iter().for_each(|action| self.act(action));
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Back { .. } => {
                self.go_back();
            }
            Action::Send { peer, kind, marked } => self.send(&peer, kind, marked),
            Action::Point { peer, x, y, marked } => {
                if let Some(kind) = self.pointer_move(&peer, x, y) {
                    self.send(&peer, kind, marked);
                }
            }
            Action::Scroll {
                peer,
                wheel120,
                smooth,
            } => {
                let kind = self.scroll_in_frame_pixels(&peer, wheel120, smooth);
                self.send(&peer, kind, false);
            }
        }
    }

    fn pointer_move(&mut self, peer: &MachineName, x: f64, y: f64) -> Option<InputKind> {
        let view = self.views.get_mut(peer)?;
        let window = view.window.as_mut()?;
        let (physical_x, physical_y) = window.point_at(x, y);
        let picture_arrived = view.canvas.size().width > 0;
        picture_arrived.then(|| {
            let (x, y) = window
                .layout(&view.canvas)
                .to_canvas(physical_x, physical_y);
            InputKind::Move { x, y }
        })
    }

    fn scroll_in_frame_pixels(
        &self,
        peer: &MachineName,
        wheel120: (i32, i32),
        smooth: (f64, f64),
    ) -> InputKind {
        let scale = self
            .views
            .get(peer)
            .and_then(|view| view.window.as_ref())
            .map_or(1.0, Window::physical_scale);
        let pixels = |wheel: i32, smooth: f64| match wheel {
            0 => (smooth * scale).round() as i32,
            notches => notches * PIXELS_PER_NOTCH / WHEEL_UNITS_PER_NOTCH,
        };
        InputKind::Scroll {
            dx: pixels(wheel120.0, smooth.0),
            dy: pixels(wheel120.1, smooth.1),
        }
    }

    fn send(&mut self, peer: &MachineName, kind: InputKind, marked: bool) {
        let marker = marked.then(|| {
            self.next_marker += 1;
            self.next_marker
        });
        let Some(view) = self.views.get_mut(peer) else {
            return;
        };
        if let Some(marker) = marker {
            view.remember_marker(marker);
        }
        if let Some(input) = &view.input {
            let _ = input.send(LocalInput { marker, kind });
        }
    }

    fn go_back(&mut self) -> bool {
        let started = Instant::now();
        let returned = match (&self.hyprland, &self.back_to) {
            (Some(hyprland), Some(place)) => hyprland::go_back(hyprland, place).returned(),
            _ => false,
        };
        self.reporter.report(Request::BackDone {
            back_micros: micros(started.elapsed()),
            returned,
        });
        returned
    }

    fn back_when_asked(&mut self) -> BackOutcome {
        let viewer_in_front = self.hyprland.as_ref().is_some_and(|hyprland| {
            hyprland::where_focus_is(hyprland).window_pid == Some(std::process::id())
        });
        let somewhere_to_return = self.back_to.is_some();
        if !viewer_in_front || !somewhere_to_return {
            return BackOutcome::NothingToGoBackTo;
        }
        match self.go_back() {
            true => BackOutcome::WentBack,
            false => BackOutcome::NothingToGoBackTo,
        }
    }

    fn surface_tag(surface: &wl_surface::WlSurface) -> Option<SurfaceTag> {
        surface.data::<SurfaceTag>().cloned()
    }
}

impl View {
    fn new() -> View {
        View {
            canvas: Canvas::default(),
            damage: DamageLog::default(),
            link: LinkState {
                up: false,
                pixels: false,
                input: false,
            },
            attachment: Attachment::Connecting,
            input: None,
            window: None,
            awaiting_shown: None,
            markers: HashMap::new(),
            echoes: vec![],
            rate: Rate {
                since: Instant::now(),
                presented: 0,
                batches: 0,
            },
        }
    }

    fn remember_marker(&mut self, marker: u64) {
        if self.markers.len() >= MARKERS_KEPT {
            self.markers.clear();
        }
        self.markers.insert(marker, Instant::now());
    }

    fn apply(&mut self, peer: &MachineName, batch: &TileBatch) {
        match std::mem::take(&mut self.canvas).apply(batch) {
            Ok(canvas) => {
                self.canvas = canvas;
                self.damage = std::mem::take(&mut self.damage).record(damage_of(batch));
                self.rate.batches += 1;
            }
            Err(error) => {
                eprintln!("hop-viewer: dropped a bad batch from {peer}: {error}");
                return;
            }
        }
        let echoed = batch
            .echoes_marker
            .and_then(|marker| self.markers.remove(&marker).map(|sent| (marker, sent)));
        if let Some((marker, sent)) = echoed {
            self.echoes.push(Echo {
                marker,
                sent,
                generation: self.damage.generation(),
            });
        }
    }

    fn present(
        &mut self,
        peer: &MachineName,
        qh: &QueueHandle<Viewer>,
        shm: &wayland_client::protocol::wl_shm::WlShm,
        reporter: &Reporter,
    ) {
        let Some(window) = self.window.as_mut() else {
            return;
        };
        let presented = match window.paint(&self.canvas, &self.damage, qh, shm) {
            Ok(presented) => presented,
            Err(error) => {
                eprintln!("hop-viewer: cannot paint {peer}: {error}");
                None
            }
        };
        if let Some(presented) = presented {
            self.rate.presented += 1;
            self.report_shown(peer, presented.had_picture, reporter);
            self.report_echoes(peer, presented.generation, reporter);
        }
        self.report_rate(peer, reporter);
    }

    fn report_shown(&mut self, peer: &MachineName, had_picture: bool, reporter: &Reporter) {
        if !had_picture {
            return;
        }
        let Some(request) = self.awaiting_shown.take() else {
            return;
        };
        reporter.report(Request::ViewShown {
            peer: peer.to_string(),
            open_to_picture_micros: unix_micros().saturating_sub(request.requested_at_micros),
        });
    }

    fn report_echoes(&mut self, peer: &MachineName, generation: u64, reporter: &Reporter) {
        let (painted, waiting): (Vec<Echo>, Vec<Echo>) = std::mem::take(&mut self.echoes)
            .into_iter()
            .partition(|echo| echo.generation <= generation);
        self.echoes = waiting;
        painted.into_iter().for_each(|echo| {
            reporter.report(Request::InputPainted {
                peer: peer.to_string(),
                marker: echo.marker,
                input_to_paint_micros: micros(echo.sent.elapsed()),
            })
        });
    }

    fn report_rate(&mut self, peer: &MachineName, reporter: &Reporter) {
        let elapsed = self.rate.since.elapsed();
        if elapsed < RATE_EVERY {
            return;
        }
        if self.rate.presented > 0 {
            reporter.report(Request::ViewRate {
                peer: peer.to_string(),
                presented: self.rate.presented,
                batches: self.rate.batches,
                over_micros: micros(elapsed),
            });
        }
        self.rate = Rate {
            since: Instant::now(),
            presented: 0,
            batches: 0,
        };
    }
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

fn attach_in_background(paths: &Paths, peer: MachineName, mailbox: Mailbox<Incoming>) {
    let socket = paths.frames();
    std::thread::spawn(move || {
        let role = RoleRequest::Viewer {
            peer: peer.to_string(),
        };
        let attached = match frames::attach(&socket, role) {
            Ok(attached) => attached,
            Err(error) => {
                mailbox.post(Incoming::Detached {
                    peer,
                    reason: error.to_string(),
                });
                return;
            }
        };
        let (input, inputs) = channel::<LocalInput>();
        let writer = attached.writer;
        std::thread::spawn(move || {
            inputs
                .iter()
                .try_for_each(|input| frames::write_message(&writer, &ClientMessage::Input(input)))
        });
        mailbox.post(Incoming::Attached {
            peer: peer.clone(),
            input,
        });
        let ended = std::iter::repeat_with(|| frames::read_message(&attached.reader)).try_for_each(
            |message| {
                message.map(|message| {
                    mailbox.post(Incoming::Message {
                        peer: peer.clone(),
                        message,
                    });
                })
            },
        );
        let reason = ended
            .err()
            .map_or_else(String::new, |error| error.to_string());
        mailbox.post(Incoming::Detached { peer, reason });
    });
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Viewer {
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

delegate_noop!(Viewer: ignore wayland_client::protocol::wl_compositor::WlCompositor);
delegate_noop!(Viewer: ignore wayland_client::protocol::wl_subcompositor::WlSubcompositor);
delegate_noop!(Viewer: ignore wayland_client::protocol::wl_subsurface::WlSubsurface);
delegate_noop!(Viewer: ignore wayland_client::protocol::wl_shm::WlShm);
delegate_noop!(Viewer: ignore wayland_client::protocol::wl_shm_pool::WlShmPool);
delegate_noop!(Viewer: ignore WpViewporter);
delegate_noop!(Viewer: ignore WpViewport);
delegate_noop!(Viewer: ignore WpFractionalScaleManagerV1);
delegate_noop!(Viewer: ignore ZwpKeyboardShortcutsInhibitManagerV1);
delegate_noop!(Viewer: ignore ZwpKeyboardShortcutsInhibitorV1);
delegate_noop!(Viewer: ignore WpCursorShapeManagerV1);
delegate_noop!(Viewer: ignore WpCursorShapeDeviceV1);

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Viewer {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<wl_surface::WlSurface, SurfaceTag> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &wl_surface::WlSurface,
        event: wl_surface::Event,
        tag: &SurfaceTag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            viewer.window_of(&tag.peer, |window| window.set_integer_scale(factor));
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, MachineName> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        peer: &MachineName,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            viewer.window_of(peer, |window| window.configure(serial));
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, MachineName> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        peer: &MachineName,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                viewer.window_of(peer, |window| window.propose_size(width, height));
            }
            xdg_toplevel::Event::Close => {
                let closed = viewer
                    .views
                    .get_mut(peer)
                    .and_then(|view| view.window.take());
                closed.into_iter().for_each(Window::close);
            }
            _ => {}
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, MachineName> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        peer: &MachineName,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            viewer.window_of(peer, |window| window.set_scale120(scale));
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, BufferTag> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        tag: &BufferTag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            viewer.window_of(&tag.peer, |window| window.released(tag));
        }
    }
}

impl Dispatch<wl_callback::WlCallback, MachineName> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        peer: &MachineName,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            viewer.window_of(peer, Window::frame_done);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Viewer {
    fn event(
        viewer: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        else {
            return;
        };
        let wants_pointer = capabilities.contains(wl_seat::Capability::Pointer);
        if wants_pointer && viewer.pointer.is_none() {
            let pointer = seat.get_pointer(qh, ());
            viewer.cursor = viewer
                .globals
                .cursor_shape
                .as_ref()
                .map(|manager| manager.get_pointer(&pointer, qh, ()));
            viewer.pointer = Some(pointer);
        }
        let wants_keyboard = capabilities.contains(wl_seat::Capability::Keyboard);
        if wants_keyboard && viewer.keyboard.is_none() {
            viewer.keyboard = Some(seat.get_keyboard(qh, ()));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Viewer {
    fn event(
        viewer: &mut Self,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let seat_event = match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                match &viewer.cursor {
                    Some(cursor) => {
                        cursor.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default)
                    }
                    None => pointer.set_cursor(serial, None, 0, 0),
                }
                Viewer::surface_tag(&surface).map(|tag| SeatEvent::PointerEnter {
                    peer: tag.peer,
                    part: tag.part,
                    x: surface_x,
                    y: surface_y,
                })
            }
            wl_pointer::Event::Leave { .. } => Some(SeatEvent::PointerLeave),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => Some(SeatEvent::Motion {
                x: surface_x,
                y: surface_y,
            }),
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(state),
                ..
            } => Some(SeatEvent::Button {
                evdev: button,
                down: state == wl_pointer::ButtonState::Pressed,
            }),
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => Some(SeatEvent::Smooth {
                horizontal: axis == wl_pointer::Axis::HorizontalScroll,
                value,
            }),
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(axis),
                value120,
            } => Some(SeatEvent::Wheel {
                horizontal: axis == wl_pointer::Axis::HorizontalScroll,
                value120,
            }),
            wl_pointer::Event::Frame => Some(SeatEvent::Frame),
            _ => None,
        };
        seat_event
            .into_iter()
            .for_each(|seat_event| viewer.seat_event(seat_event));
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Viewer {
    fn event(
        viewer: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let seat_event = match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                Viewer::surface_tag(&surface).map(|tag| SeatEvent::KeyboardEnter(tag.peer))
            }
            wl_keyboard::Event::Leave { .. } => Some(SeatEvent::KeyboardLeave),
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(state),
                ..
            } => Some(SeatEvent::Key {
                evdev: key,
                down: state == wl_keyboard::KeyState::Pressed,
            }),
            _ => None,
        };
        seat_event
            .into_iter()
            .for_each(|seat_event| viewer.seat_event(seat_event));
    }
}

impl Viewer {
    fn window_of(&mut self, peer: &MachineName, change: impl FnOnce(&mut Window)) {
        if let Some(window) = self
            .views
            .get_mut(peer)
            .and_then(|view| view.window.as_mut())
        {
            change(window);
        }
    }
}
