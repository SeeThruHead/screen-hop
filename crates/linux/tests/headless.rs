#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hop::daemon::{DaemonOptions, run};
use hop::discovery::BeaconOptions;
use hop::frames::wire::{ClientMessage, DaemonMessage, LocalInput, RoleRequest, TileBatch};
use hop::identity;
use hop::notifier::Notifier;
use hop::paths::Paths;
use hop_linux::canvas::{Canvas, Size};
use hop_linux::frames;
use hop_linux::pattern;
use hop_policy::MachineName;
use hop_proto::InputKind;

const SCREEN: Size = Size {
    width: 800,
    height: 600,
};
const BACK_BUTTON: (u32, u32, u32, u32) = (744, 16, 784, 56);

fn have(program: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {program}"))
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn eventually<T>(timeout: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + timeout;
    std::iter::repeat_with(|| {
        let found = probe();
        if found.is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        found
    })
    .take_while(|_| Instant::now() < deadline)
    .flatten()
    .next()
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Sway {
    runtime: tempfile::TempDir,
    _child: Killed,
}

impl Sway {
    fn start() -> Sway {
        let runtime = tempfile::tempdir().unwrap();
        let config = runtime.path().join("sway.conf");
        std::fs::write(
            &config,
            format!(
                "output HEADLESS-1 resolution {}x{}\n",
                SCREEN.width, SCREEN.height
            ),
        )
        .unwrap();
        let child = Command::new("sway")
            .arg("-c")
            .arg(&config)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", runtime.path())
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let socket = runtime.path().join("wayland-1");
        eventually(Duration::from_secs(10), || {
            UnixStream::connect(&socket).ok()
        })
        .expect("headless sway never opened wayland-1");
        Sway {
            runtime,
            _child: Killed(child),
        }
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove("DISPLAY")
            .env_remove("SWAYSOCK")
            .env("XDG_RUNTIME_DIR", self.runtime.path())
            .env("WAYLAND_DISPLAY", "wayland-1")
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        command
    }

    fn spawn(&self, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Killed {
        Killed(self.command(program).args(args).spawn().unwrap())
    }

    fn screenshot(&self) -> Vec<u8> {
        let output = self
            .command("grim")
            .args(["-t", "ppm", "-"])
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success(), "grim failed");
        let header_end = output
            .stdout
            .iter()
            .enumerate()
            .filter(|(_, byte)| **byte == b'\n')
            .nth(2)
            .map(|(at, _)| at + 1)
            .unwrap();
        output.stdout[header_end..].to_vec()
    }
}

struct Machine {
    home: tempfile::TempDir,
    name: MachineName,
    key: String,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(
            Some(home.path().join("config")),
            Some(home.path().join("state")),
        );
        std::fs::create_dir_all(&paths.config).unwrap();
        let me = identity::create(&paths.identity(), MachineName::parse(name).unwrap()).unwrap();
        Machine {
            home,
            name: me.name.clone(),
            key: me.identity.public().encode(),
        }
    }

    fn paths(&self) -> Paths {
        Paths::resolve(
            Some(self.home.path().join("config")),
            Some(self.home.path().join("state")),
        )
    }

    fn dir_args(&self) -> Vec<String> {
        let paths = self.paths();
        vec![
            "--config-dir".to_owned(),
            paths.config.display().to_string(),
            "--state-dir".to_owned(),
            paths.state.display().to_string(),
        ]
    }

    fn write_policy(&self, policy: &str) {
        std::fs::write(self.paths().policy(), policy).unwrap();
    }

    fn start(&self) -> (Daemon, String) {
        let paths = self.paths();
        let _ = std::fs::remove_file(paths.listening());
        let options = DaemonOptions {
            paths: paths.clone(),
            listen: "127.0.0.1:0".to_owned(),
            notifier: Notifier::Silent,
            beacon: BeaconOptions {
                port: 0,
                also_to: vec![],
            },
            viewer: hop::steer::ViewerBackend::Launcher(paths.clone()),
            input_watch: hop::input_watch::InputWatch::Off,
        };
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async {
                tokio::select! {
                    _ = run(options) => {},
                    _ = stopped => {},
                }
            });
        });
        let address = eventually(Duration::from_secs(10), || {
            std::fs::read_to_string(paths.listening()).ok()
        })
        .unwrap();
        eventually(Duration::from_secs(10), || {
            paths.frames().exists().then_some(())
        })
        .unwrap();
        (
            Daemon {
                stop: Some(stop),
                thread: Some(thread),
            },
            address,
        )
    }

    fn metrics(&self) -> String {
        std::fs::read_to_string(self.paths().metrics()).unwrap_or_default()
    }
}

struct Daemon {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.stop.take().map(|stop| stop.send(()));
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

struct Watcher {
    attached: frames::Attached,
    canvas: Canvas,
}

impl Watcher {
    fn attach(machine: &Machine, peer: &MachineName) -> Watcher {
        let attached = eventually(Duration::from_secs(10), || {
            frames::attach(
                &machine.paths().frames(),
                RoleRequest::Viewer {
                    peer: peer.to_string(),
                },
            )
            .ok()
        })
        .expect("hopd never welcomed the watcher");
        attached
            .reader
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        Watcher {
            attached,
            canvas: Canvas::default(),
        }
    }

    fn next_batch(&mut self) -> TileBatch {
        let batch = std::iter::repeat_with(|| frames::read_message(&self.attached.reader).unwrap())
            .find_map(|message| match message {
                DaemonMessage::Tiles(batch) => Some(batch),
                _ => None,
            })
            .unwrap();
        self.canvas = std::mem::take(&mut self.canvas).apply(&batch).unwrap();
        batch
    }

    fn send(&self, marker: u64, kind: InputKind) {
        frames::write_message(
            &self.attached.writer,
            &ClientMessage::Input(LocalInput {
                marker: Some(marker),
                kind,
            }),
        )
        .unwrap();
    }

    fn until_echo(&mut self, marker: u64) {
        let deadline = Instant::now() + Duration::from_secs(15);
        let echoed = std::iter::repeat_with(|| self.next_batch())
            .take_while(|_| Instant::now() < deadline)
            .any(|batch| batch.echoes_marker == Some(marker));
        assert!(echoed, "marker {marker} never came back in a frame");
    }
}

fn rgb_of_bgra(pixels: &[u8]) -> Vec<u8> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[blue, green, red, _]| [*red, *green, *blue])
        .collect()
}

fn outside_back_button(index: usize) -> bool {
    let pixel = index / 3;
    let x = pixel as u32 % SCREEN.width;
    let y = pixel as u32 / SCREEN.width;
    let (left, top, right, bottom) = BACK_BUTTON;
    !(x >= left && x < right && y >= top && y < bottom)
}

fn binary(name: &str) -> PathBuf {
    PathBuf::from(match name {
        "hop-host" => env!("CARGO_BIN_EXE_hop-host"),
        "hop-viewer" => env!("CARGO_BIN_EXE_hop-viewer"),
        _ => env!("CARGO_BIN_EXE_hop-pattern"),
    })
}

fn pair() -> (Machine, Machine) {
    let alpha = Machine::new("alpha");
    let beta = Machine::new("beta");
    alpha.write_policy(&format!(
        "machines:\n  beta: {}\nallow:\n  - with: [beta]\n    send: [pixels]\n    receive: [input]\n",
        beta.key
    ));
    (alpha, beta)
}

fn beta_policy(alpha: &Machine, address: &str) -> String {
    format!(
        "machines:\n  alpha: {}\nreach:\n  alpha: [\"{address}\"]\nallow:\n  - with: [alpha]\n    receive: [pixels]\n    send: [input]\n",
        alpha.key
    )
}

fn wait_for_path(path: &Path) {
    eventually(Duration::from_secs(10), || path.exists().then_some(())).unwrap();
}

#[test]
fn the_linux_host_and_viewer_carry_a_real_screen_and_input_through_hopd() {
    if !have("sway") || !have("grim") {
        eprintln!("skipped: needs sway and grim for headless Wayland sessions");
        return;
    }
    let host_screen = Sway::start();
    let viewer_screen = Sway::start();
    let (alpha, beta) = pair();
    let (_alpha_daemon, alpha_address) = alpha.start();
    beta.write_policy(&beta_policy(&alpha, &alpha_address));
    let (_beta_daemon, _) = beta.start();
    wait_for_path(&beta.paths().frames());

    let _pattern = host_screen.spawn(binary("hop-pattern"), &[]);
    std::thread::sleep(Duration::from_millis(500));
    let host_args = alpha.dir_args();
    let host_args: Vec<&str> = host_args.iter().map(String::as_str).collect();
    let _host = host_screen.spawn(binary("hop-host"), &host_args);

    let mut watcher = Watcher::attach(&beta, &alpha.name);
    let expected = pattern::pixels(SCREEN);
    let deadline = Instant::now() + Duration::from_secs(20);
    let matched = std::iter::repeat_with(|| {
        watcher.next_batch();
        watcher.canvas.pixels() == expected.as_slice()
    })
    .take_while(|_| Instant::now() < deadline)
    .any(|same| same);
    assert!(matched, "the picture on beta never matched alpha's screen");

    watcher.send(4_242, InputKind::Move { x: 400, y: 300 });
    watcher.until_echo(4_242);
    watcher.send(
        4_243,
        InputKind::Button {
            button: 1,
            down: true,
        },
    );
    watcher.until_echo(4_243);
    watcher.send(
        4_244,
        InputKind::Button {
            button: 1,
            down: false,
        },
    );
    watcher.until_echo(4_244);
    watcher.send(
        4_245,
        InputKind::Key {
            code: 0x04,
            down: true,
            modifiers: 0,
        },
    );
    watcher.until_echo(4_245);
    watcher.send(
        4_246,
        InputKind::Key {
            code: 0x04,
            down: false,
            modifiers: 0,
        },
    );
    watcher.until_echo(4_246);
    watcher.send(4_247, InputKind::Scroll { dx: 0, dy: 40 });
    watcher.until_echo(4_247);

    let viewer_args: Vec<String> = beta
        .dir_args()
        .into_iter()
        .chain(["show".to_owned(), "alpha".to_owned()])
        .collect();
    let viewer_args: Vec<&str> = viewer_args.iter().map(String::as_str).collect();
    let _viewer = viewer_screen.spawn(binary("hop-viewer"), &viewer_args);
    let shown_on_beta = rgb_of_bgra(&expected);
    let painted = eventually(Duration::from_secs(20), || {
        let screen = viewer_screen.screenshot();
        let same = screen.len() == shown_on_beta.len()
            && screen
                .iter()
                .zip(&shown_on_beta)
                .enumerate()
                .all(|(index, (seen, wanted))| seen == wanted || !outside_back_button(index));
        same.then_some(())
    });
    assert!(
        painted.is_some(),
        "hop-viewer never painted alpha's screen 1:1 on beta"
    );
    let metrics = eventually(Duration::from_secs(10), || {
        let metrics = beta.metrics();
        metrics
            .contains("\"event\":\"view_shown\"")
            .then_some(metrics)
    });
    assert!(metrics.is_some(), "the viewer never reported view_shown");
    assert!(alpha.metrics().contains("\"event\":\"input_delivered\""));
}

#[test]
fn hop_idle_says_idle_once_the_compositor_sees_no_input() {
    if !have("sway") {
        eprintln!("skipped: needs sway for a headless Wayland session");
        return;
    }
    let sway = Sway::start();
    let mut watcher = sway.command(env!("CARGO_BIN_EXE_hop-idle"));
    let child = watcher
        .args(["--idle-after-ms", "300"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut watcher = Killed(child);
    let stdout = watcher.0.stdout.take().unwrap();
    let (lines, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        std::io::BufRead::lines(std::io::BufReader::new(stdout))
            .map_while(Result::ok)
            .for_each(|line| {
                let _ = lines.send(line);
            })
    });
    assert_eq!(
        heard.recv_timeout(Duration::from_secs(5)).ok().as_deref(),
        Some("idle")
    );
}
