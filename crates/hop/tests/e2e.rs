#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use hop::frames::wire::{
    CapturedFrame, ClientMessage, DaemonMessage, LocalInput, RoleRequest, TileBatch, body_length,
    length_prefix,
};
use hop_codec::{ChangedTile, Frame, Picture};
use hop_proto::InputKind;
use serde_json::Value;

struct Machine {
    home: tempfile::TempDir,
    notifier: &'static str,
}

struct Daemon {
    child: Child,
    port: u16,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Machine {
    fn new(name: &str) -> Machine {
        let machine = Machine {
            home: tempfile::tempdir().unwrap(),
            notifier: "silent",
        };
        let init = machine.hop(&["init", "--name", name]);
        assert!(
            init.status.success(),
            "init failed: {}",
            String::from_utf8_lossy(&init.stderr)
        );
        machine
    }

    fn notified_by_app(self) -> Machine {
        Machine {
            notifier: "app",
            ..self
        }
    }

    fn ask(&self, request: Value) -> Value {
        let mut stream = UnixStream::connect(self.state().join("hopd.sock")).unwrap();
        stream.write_all(format!("{request}\n").as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        serde_json::from_str(answer.trim()).unwrap()
    }

    fn config(&self) -> PathBuf {
        self.home.path().join("config")
    }

    fn state(&self) -> PathBuf {
        self.home.path().join("state")
    }

    fn hop(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_hop"))
            .arg("--config-dir")
            .arg(self.config())
            .arg("--state-dir")
            .arg(self.state())
            .args(args)
            .output()
            .unwrap()
    }

    fn hop_json(&self, args: &[&str]) -> Value {
        let output = self.hop(args);
        assert!(
            output.status.success(),
            "hop {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn key(&self) -> String {
        self.hop_json(&["pair", "--json"])["key"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn write_policy(&self, policy: &str) {
        std::fs::write(self.config().join("policy.yaml"), policy).unwrap();
    }

    fn start(&self, port: u16) -> Daemon {
        self.start_with_beacons(port, free_udp_port(), &[])
    }

    fn start_with_beacons(&self, port: u16, beacon_port: u16, beacon_to: &[u16]) -> Daemon {
        let address_file = self.state().join("hopd.addr");
        let _ = std::fs::remove_file(&address_file);
        let beacon_targets: Vec<String> = beacon_to
            .iter()
            .flat_map(|port| ["--beacon-to".to_owned(), format!("127.0.0.1:{port}")])
            .collect();
        let child = Command::new(env!("CARGO_BIN_EXE_hopd"))
            .arg("--config-dir")
            .arg(self.config())
            .arg("--state-dir")
            .arg(self.state())
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--notifier")
            .arg(self.notifier)
            .arg("--input-watch")
            .arg("off")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .arg("--beacon-port")
            .arg(beacon_port.to_string())
            .args(beacon_targets)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        assert!(eventually(
            || address_file.exists() && self.state().join("hopd.sock").exists()
        ));
        let bound = std::fs::read_to_string(&address_file).unwrap();
        Daemon {
            child,
            port: bound.rsplit(':').next().unwrap().parse().unwrap(),
        }
    }

    fn inbox(&self) -> Vec<Value> {
        self.hop_json(&["inbox", "--json"])
            .as_array()
            .unwrap()
            .clone()
    }

    fn status(&self) -> Value {
        self.hop_json(&["status", "--json"])
    }

    fn pending(&self) -> usize {
        self.status()["pending"].as_array().unwrap().len()
    }

    fn link_to(&self, peer: &str) -> Option<Value> {
        self.status()["daemon"]["links"]
            .as_array()
            .and_then(|links| links.iter().find(|link| link["peer"] == peer).cloned())
    }

    fn wake(&self, to: &str, text: &str) -> Output {
        self.hop(&["wake", "--to", to, text])
    }
}

fn eventually(condition: impl Fn() -> bool) -> bool {
    (0..150).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        condition()
    })
}

fn texts(inbox: &[Value]) -> Vec<String> {
    inbox
        .iter()
        .map(|entry| entry["text"].as_str().unwrap().to_owned())
        .collect()
}

fn reach(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

fn kill(daemon: Daemon) {
    drop(daemon);
}

#[test]
fn an_allowed_pair_delivers_each_wakeup_exactly_once_across_restarts() {
    let work = Machine::new("work-mac");
    let home = Machine::new("mac-mini");
    home.write_policy(&format!(
        "machines:\n  work-mac: {}\nallow:\n  - with: [work-mac]\n    receive: [pixels, wakeup]\n    send: [input]\n",
        work.key()
    ));
    let home_daemon = home.start(0);
    let home_port = home_daemon.port;
    work.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n    send: [pixels, wakeup]\n    receive: [input]\n",
        home.key(),
        reach(home_port)
    ));
    let work_daemon = work.start(0);

    let first = "Work Mac is waiting for you to solve a CAPTCHA";
    assert!(work.wake("mac-mini", first).status.success());
    assert!(
        eventually(|| home.inbox().len() == 1),
        "first wake-up never arrived"
    );
    assert!(
        eventually(|| work.pending() == 0),
        "first wake-up was never acked"
    );
    let link = work.link_to("mac-mini").unwrap();
    assert_eq!(link["sends"], serde_json::json!(["pixels", "wakeup"]));
    assert_eq!(link["receives"], serde_json::json!(["input"]));

    kill(home_daemon);
    let second = "Build failed on the work Mac";
    assert!(work.wake("mac-mini", second).status.success());
    assert!(eventually(|| work.pending() == 1));
    kill(work_daemon);

    let _home_daemon = home.start(home_port);
    let _work_daemon = work.start(0);
    assert!(
        eventually(|| home.inbox().len() == 2),
        "queued wake-up was lost across the restart"
    );
    assert!(eventually(|| work.pending() == 0));
    std::thread::sleep(Duration::from_secs(2));
    let inbox = home.inbox();
    assert_eq!(texts(&inbox), vec![first.to_owned(), second.to_owned()]);
    assert_ne!(inbox[0]["id"], inbox[1]["id"]);
    assert!(home.state().join("metrics.jsonl").exists());
}

#[test]
fn a_pair_whose_receiver_denies_wakeups_gets_nothing() {
    let sender = Machine::new("work-mac");
    let receiver = Machine::new("sthdev");
    receiver.write_policy(&format!(
        "machines:\n  work-mac: {}\nallow:\n  - with: [work-mac]\n    receive: [pixels]\n",
        sender.key()
    ));
    let receiver_daemon = receiver.start(0);
    sender.write_policy(&format!(
        "machines:\n  sthdev: {}\nreach:\n  sthdev: [\"{}\"]\nallow:\n  - with: [sthdev]\n    send: [pixels, wakeup]\n",
        receiver.key(),
        reach(receiver_daemon.port)
    ));
    let _sender_daemon = sender.start(0);

    assert!(sender.wake("sthdev", "let me through").status.success());
    assert!(
        eventually(|| sender.link_to("sthdev").is_some()),
        "link never came up"
    );
    let link = sender.link_to("sthdev").unwrap();
    assert_eq!(link["sends"], serde_json::json!(["pixels"]));
    std::thread::sleep(Duration::from_secs(3));
    assert!(receiver.inbox().is_empty());
    assert_eq!(sender.pending(), 1);
}

#[test]
fn a_machine_missing_from_the_receivers_policy_never_gets_a_link() {
    let stranger = Machine::new("stranger");
    let receiver = Machine::new("sthdev");
    let receiver_daemon = receiver.start(0);
    stranger.write_policy(&format!(
        "machines:\n  sthdev: {}\nreach:\n  sthdev: [\"{}\"]\nallow:\n  - with: [sthdev]\n    send: [wakeup]\n",
        receiver.key(),
        reach(receiver_daemon.port)
    ));
    let _stranger_daemon = stranger.start(0);
    assert!(stranger.wake("sthdev", "hello?").status.success());
    std::thread::sleep(Duration::from_secs(3));
    assert!(stranger.link_to("sthdev").is_none());
    assert!(receiver.inbox().is_empty());
    let metrics = std::fs::read_to_string(receiver.state().join("metrics.jsonl")).unwrap();
    assert!(metrics.contains("peer_refused"));
}

#[test]
fn the_cli_refuses_a_recipient_its_own_policy_does_not_allow() {
    let lonely = Machine::new("sthdev");
    let refused = lonely.wake("mac-mini", "hi");
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("mac-mini"));
    let too_long = lonely.hop(&["wake", &"x".repeat(1001)]);
    assert!(!too_long.status.success());
}

struct FrameClient {
    stream: UnixStream,
}

impl FrameClient {
    fn connect(machine: &Machine, role: RoleRequest) -> (FrameClient, DaemonMessage) {
        FrameClient::connect_speaking(machine, 1, role)
    }

    fn connect_speaking(
        machine: &Machine,
        version: u16,
        role: RoleRequest,
    ) -> (FrameClient, DaemonMessage) {
        let stream = UnixStream::connect(machine.state().join("frames.sock")).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut client = FrameClient { stream };
        client.send(&ClientMessage::Hello { version, role });
        let reply = client.receive();
        (client, reply)
    }

    fn send(&mut self, message: &ClientMessage) {
        let body = message.encode();
        self.stream.write_all(&length_prefix(&body)).unwrap();
        self.stream.write_all(&body).unwrap();
    }

    fn receive(&mut self) -> DaemonMessage {
        let mut prefix = [0u8; 4];
        self.stream.read_exact(&mut prefix).unwrap();
        let mut body = vec![0u8; body_length(prefix).unwrap()];
        self.stream.read_exact(&mut body).unwrap();
        DaemonMessage::decode(&body).unwrap()
    }

    fn next_batch(&mut self) -> TileBatch {
        std::iter::repeat_with(|| self.receive())
            .find_map(|message| match message {
                DaemonMessage::Tiles(batch) => Some(batch),
                _ => None,
            })
            .unwrap()
    }

    fn next_demand(&mut self) -> bool {
        std::iter::repeat_with(|| self.receive())
            .find_map(|message| match message {
                DaemonMessage::Demand { wanted } => Some(wanted),
                _ => None,
            })
            .unwrap()
    }

    fn next_input(&mut self) -> LocalInput {
        std::iter::repeat_with(|| self.receive())
            .find_map(|message| match message {
                DaemonMessage::Input(input) => Some(input),
                _ => None,
            })
            .unwrap()
    }
}

type Screen = HashMap<(u32, u32), Vec<u8>>;

fn tiles_of(frame: &Frame) -> Screen {
    applied(
        Screen::new(),
        &Picture::from_frame(frame).changed_since(None),
    )
}

fn applied(screen: Screen, tiles: &[ChangedTile]) -> Screen {
    screen
        .into_iter()
        .chain(
            tiles
                .iter()
                .map(|tile| ((tile.rect.x, tile.rect.y), tile.bytes.to_vec())),
        )
        .collect()
}

fn watch_until(
    viewer: &mut FrameClient,
    screen: Screen,
    done: impl Fn(&Screen, &TileBatch) -> bool,
) -> (Screen, TileBatch) {
    std::iter::repeat_with(|| viewer.next_batch())
        .scan(screen, |screen, batch| {
            *screen = applied(std::mem::take(screen), &batch.tiles);
            Some((screen.clone(), batch))
        })
        .find(|(screen, batch)| done(screen, batch))
        .unwrap()
}

const SCREEN_WIDTH: u32 = 300;
const SCREEN_HEIGHT: u32 = 130;
const STRIDE: u32 = SCREEN_WIDTH * 4 + 16;

fn synthetic(seed: u32) -> Frame {
    let pixels: Vec<u8> = (0..SCREEN_HEIGHT)
        .flat_map(|y| (0..SCREEN_WIDTH).map(move |x| (x, y)))
        .flat_map(|(x, y)| match (y / 20 + seed) % 2 {
            0 => [40, 40, 40, 255],
            _ => (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed).to_le_bytes(),
        })
        .collect();
    Frame::new(SCREEN_WIDTH, SCREEN_HEIGHT, pixels).unwrap()
}

fn padded(frame: &Frame) -> Vec<u8> {
    frame
        .pixels()
        .chunks(SCREEN_WIDTH as usize * 4)
        .flat_map(|row| row.iter().copied().chain([0xEE; 16]))
        .collect()
}

fn capture_message(frame: &Frame, seq: u64, echoes_marker: Option<u64>) -> ClientMessage {
    ClientMessage::Frame(CapturedFrame {
        seq,
        age_micros: 250,
        echoes_marker,
        width: frame.width(),
        height: frame.height(),
        stride: STRIDE,
        pixels: padded(frame),
    })
}

fn with_square(frame: &Frame) -> Frame {
    let pixels: Vec<u8> = frame
        .pixels()
        .chunks(4)
        .enumerate()
        .flat_map(|(index, pixel)| {
            let (x, y) = (index as u32 % SCREEN_WIDTH, index as u32 / SCREEN_WIDTH);
            match (10..30).contains(&x) && (10..30).contains(&y) {
                true => vec![0, 0, 255, 255],
                false => pixel.to_vec(),
            }
        })
        .collect();
    Frame::new(SCREEN_WIDTH, SCREEN_HEIGHT, pixels).unwrap()
}

fn metrics_of(machine: &Machine) -> String {
    std::fs::read_to_string(machine.state().join("metrics.jsonl")).unwrap_or_default()
}

fn viewer_and_host(home_receives: &str) -> (Machine, Machine, Daemon, Daemon) {
    let work = Machine::new("work-mac");
    let home = Machine::new("mac-mini");
    home.write_policy(&format!(
        "machines:\n  work-mac: {}\nallow:\n  - with: [work-mac]\n    receive: [{home_receives}]\n    send: [input]\n",
        work.key()
    ));
    let home_daemon = home.start(0);
    work.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n    send: [pixels, wakeup]\n    receive: [input]\n",
        home.key(),
        reach(home_daemon.port)
    ));
    let work_daemon = work.start(0);
    assert!(
        eventually(|| work.link_to("mac-mini").is_some()),
        "link never came up"
    );
    (work, home, work_daemon, home_daemon)
}

#[test]
fn a_captured_screen_reaches_the_viewer_bit_exact_and_input_comes_back() {
    let (work, home, _work_daemon, _home_daemon) = viewer_and_host("pixels, wakeup");
    let (mut viewer, welcome) = FrameClient::connect(
        &home,
        RoleRequest::Viewer {
            peer: "work-mac".to_owned(),
        },
    );
    assert!(matches!(welcome, DaemonMessage::Welcome { version: 1, .. }));
    let (mut capture, welcome) = FrameClient::connect(&work, RoleRequest::Capture);
    assert!(matches!(welcome, DaemonMessage::Welcome { .. }));

    let first = synthetic(1);
    capture.send(&capture_message(&first, 1, None));
    let (screen, batch) = watch_until(&mut viewer, Screen::new(), |screen, _| {
        *screen == tiles_of(&first)
    });
    assert_eq!(batch.seq, 1);
    assert!(batch.full);
    assert_eq!((batch.width, batch.height), (SCREEN_WIDTH, SCREEN_HEIGHT));

    let key = InputKind::Key {
        code: 0x41,
        down: true,
        modifiers: 0,
    };
    viewer.send(&ClientMessage::Input(LocalInput {
        marker: Some(42),
        kind: key,
    }));
    let injected = capture.next_input();
    assert_eq!(injected.marker, Some(42));
    assert_eq!(injected.kind, key);

    let second = with_square(&first);
    capture.send(&capture_message(&second, 2, Some(42)));
    let (_, batch) = watch_until(&mut viewer, screen, |screen, batch| {
        batch.echoes_marker == Some(42) && *screen == tiles_of(&second)
    });
    assert_eq!(batch.seq, 2);
    assert!(!batch.full);
    assert_eq!(batch.tiles.len(), 1);

    assert!(eventually(|| metrics_of(&home).contains("input_echoed")));
    assert!(metrics_of(&work).contains("input_delivered"));
}

fn frames_sent(machine: &Machine) -> Vec<u64> {
    metrics_of(machine)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event"] == "frame_sent")
        .filter_map(|event| event["seq"].as_u64())
        .collect()
}

#[test]
fn a_link_encodes_the_screen_only_while_the_peer_has_a_viewer_attached() {
    let (work, home, _work_daemon, _home_daemon) = viewer_and_host("pixels, wakeup");
    let (mut capture, welcome) = FrameClient::connect_speaking(&work, 2, RoleRequest::Capture);
    assert!(matches!(welcome, DaemonMessage::Welcome { version: 2, .. }));
    assert!(
        !capture.next_demand(),
        "capture was asked for frames nobody watches"
    );

    let unwatched = synthetic(1);
    capture.send(&capture_message(&synthetic(9), 30, None));
    capture.send(&capture_message(&unwatched, 60, None));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(frames_sent(&work), Vec::<u64>::new());
    assert!(!metrics_of(&home).contains("frame_received"));

    let (mut viewer, _) = FrameClient::connect(
        &home,
        RoleRequest::Viewer {
            peer: "work-mac".to_owned(),
        },
    );
    assert!(capture.next_demand(), "capture was not asked for frames");
    let (screen, first) = watch_until(&mut viewer, Screen::new(), |screen, _| {
        *screen == tiles_of(&unwatched)
    });
    assert_eq!(first.seq, 60);
    assert!(first.full);
    let watched = with_square(&unwatched);
    capture.send(&capture_message(&watched, 90, None));
    watch_until(&mut viewer, screen, |screen, _| {
        *screen == tiles_of(&watched)
    });
    assert!(metrics_of(&work).contains("peer_watching"));

    drop(viewer);
    assert!(
        !capture.next_demand(),
        "capture kept being asked after the viewer left"
    );
    capture.send(&capture_message(&synthetic(4), 120, None));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(frames_sent(&work), vec![60, 90]);
    assert!(!metrics_of(&home).contains("protocol_violation"));
}

#[test]
fn a_pair_without_the_pixels_grant_never_opens_the_channel() {
    let (work, home, _work_daemon, _home_daemon) = viewer_and_host("wakeup");
    let link = work.link_to("mac-mini").unwrap();
    assert_eq!(link["sends"], serde_json::json!(["wakeup"]));
    assert_eq!(link["receives"], serde_json::json!(["input"]));

    let (_, refused) = FrameClient::connect(
        &home,
        RoleRequest::Viewer {
            peer: "work-mac".to_owned(),
        },
    );
    assert!(matches!(refused, DaemonMessage::Refused { .. }));
    let (_, refused) = FrameClient::connect(
        &work,
        RoleRequest::Viewer {
            peer: "mac-mini".to_owned(),
        },
    );
    assert!(matches!(refused, DaemonMessage::Refused { .. }));

    let (mut capture, welcome) = FrameClient::connect(&work, RoleRequest::Capture);
    assert!(matches!(welcome, DaemonMessage::Welcome { .. }));
    capture.send(&capture_message(&synthetic(2), 30, None));
    capture.send(&capture_message(&synthetic(3), 60, Some(7)));
    std::thread::sleep(Duration::from_secs(2));
    assert!(!metrics_of(&work).contains("frame_sent"));
    assert!(!metrics_of(&home).contains("frame_received"));
    assert!(!metrics_of(&home).contains("protocol_violation"));
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wakeups_with(machine: &str, key: &str) -> String {
    format!(
        "machines:\n  {machine}: {key}\nallow:\n  - with: [{machine}]\n    channels: [wakeup]\n"
    )
}

#[test]
fn machines_with_no_reach_entries_find_each_other_by_beacon() {
    let mini = Machine::new("mac-mini");
    let sthdev = Machine::new("sthdev");
    mini.write_policy(&wakeups_with("sthdev", &sthdev.key()));
    sthdev.write_policy(&wakeups_with("mac-mini", &mini.key()));
    let (mini_beacons, sthdev_beacons) = (free_udp_port(), free_udp_port());
    let _mini_daemon = mini.start_with_beacons(0, mini_beacons, &[sthdev_beacons]);
    let _sthdev_daemon = sthdev.start_with_beacons(0, sthdev_beacons, &[mini_beacons]);
    assert!(
        eventually(|| mini.link_to("sthdev").is_some() && sthdev.link_to("mac-mini").is_some()),
        "beacons never brought the link up"
    );
    let heard = format!("{}{}", metrics_of(&mini), metrics_of(&sthdev));
    assert!(heard.contains("\"via\":\"beacon\""));
    assert!(sthdev.wake("mac-mini", "found you").status.success());
    assert!(eventually(|| mini.inbox().len() == 1));
}

#[test]
fn beacons_from_machines_outside_the_policy_are_ignored() {
    let mini = Machine::new("mac-mini");
    let sthdev = Machine::new("sthdev");
    let stranger = Machine::new("stranger");
    mini.write_policy(&wakeups_with("sthdev", &sthdev.key()));
    stranger.write_policy(&wakeups_with("mac-mini", &mini.key()));
    let mini_beacons = free_udp_port();
    let _mini_daemon = mini.start_with_beacons(0, mini_beacons, &[]);
    let _stranger_daemon = stranger.start_with_beacons(0, free_udp_port(), &[mini_beacons]);
    std::thread::sleep(Duration::from_secs(5));
    assert!(!metrics_of(&mini).contains("peer_discovered"));
    assert!(mini.link_to("stranger").is_none());
}

#[test]
fn the_mac_app_takes_each_wakeup_once_and_reports_the_click_and_the_view() {
    let work = Machine::new("work-mac");
    let home = Machine::new("mac-mini").notified_by_app();
    home.write_policy(&format!(
        "machines:\n  work-mac: {}\nallow:\n  - with: [work-mac]\n    receive: [pixels, wakeup]\n    send: [input]\n",
        work.key()
    ));
    let home_daemon = home.start(0);
    work.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n    send: [pixels, wakeup]\n    receive: [input]\n",
        home.key(),
        reach(home_daemon.port)
    ));
    let _work_daemon = work.start(0);
    assert!(work.wake("mac-mini", "CAPTCHA waiting").status.success());
    assert!(eventually(|| home.inbox().len() == 1));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(home.inbox()[0]["shown"], false, "hopd showed it itself");

    let taken = home.ask(serde_json::json!({"request": "take_wakeups"}));
    let wakeups = taken["wakeups"].as_array().unwrap().clone();
    assert_eq!(wakeups.len(), 1);
    assert_eq!(wakeups[0]["from"], "work-mac");
    assert_eq!(wakeups[0]["text"], "CAPTCHA waiting");
    let again = home.ask(serde_json::json!({"request": "take_wakeups"}));
    assert_eq!(again["wakeups"], serde_json::json!([]));

    let id = wakeups[0]["id"].as_str().unwrap();
    let click = home.ask(serde_json::json!({"request": "clicked", "from": "work-mac", "id": id}));
    assert_eq!(
        click,
        serde_json::json!({"answer": "recorded", "known": true})
    );
    let stranger =
        home.ask(serde_json::json!({"request": "clicked", "from": "work-mac", "id": "00"}));
    assert_eq!(stranger["known"], false);
    home.ask(serde_json::json!({"request": "view_shown", "peer": "work-mac", "open_to_picture_micros": 1200}));
    home.ask(serde_json::json!({"request": "back_done", "back_micros": 800, "returned": true}));

    assert_eq!(home.inbox()[0]["clicked"], true);
    let metrics = metrics_of(&home);
    ["wake_shown", "wake_clicked", "view_shown", "back_done"]
        .iter()
        .for_each(|event| {
            assert!(
                metrics.contains(&format!("\"event\":\"{event}\"")),
                "{event} missing"
            )
        });
}

struct FakeViewer {
    heard: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

impl FakeViewer {
    fn listen(machine: &Machine) -> FakeViewer {
        let listener =
            std::os::unix::net::UnixListener::bind(machine.state().join("viewer.sock")).unwrap();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = heard.clone();
        std::thread::spawn(move || {
            listener
                .incoming()
                .filter_map(Result::ok)
                .for_each(|stream| {
                    let mut line = String::new();
                    std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line)
                        .unwrap();
                    let request: Value = serde_json::from_str(line.trim()).unwrap();
                    let answer = match request.get("back") {
                        Some(_) => serde_json::json!({"back": "went_back"}),
                        None => serde_json::json!({"accepted": true}),
                    };
                    recorder.lock().unwrap().push(request);
                    (&stream)
                        .write_all(format!("{answer}\n").as_bytes())
                        .unwrap();
                })
        });
        FakeViewer { heard }
    }

    fn heard(&self) -> Vec<Value> {
        self.heard.lock().unwrap().clone()
    }
}

fn home_pair(mac_mini_grants: &str, sthdev_grants: &str) -> (Machine, Machine, Daemon, Daemon) {
    let mac_mini = Machine::new("mac-mini");
    let sthdev = Machine::new("sthdev");
    mac_mini.write_policy(&format!(
        "machines:\n  sthdev: {}\nallow:\n  - with: [sthdev]\n{mac_mini_grants}",
        sthdev.key()
    ));
    let mac_mini_daemon = mac_mini.start(0);
    sthdev.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n{sthdev_grants}",
        mac_mini.key(),
        reach(mac_mini_daemon.port)
    ));
    let sthdev_daemon = sthdev.start(0);
    assert!(
        eventually(|| sthdev.link_to("mac-mini").is_some()),
        "link never came up"
    );
    (mac_mini, sthdev, mac_mini_daemon, sthdev_daemon)
}

const EVERYTHING_AND_STEER: &str = "    channels: [pixels, input, wakeup, steer]\n";

fn real_input(machine: &Machine, idle_micros: u64) {
    let answer =
        machine.ask(serde_json::json!({"request": "local_input", "idle_micros": idle_micros}));
    assert_eq!(answer["known"], true);
}

fn hop_json(machine: &Machine, args: &[&str]) -> (i32, Value) {
    let output = machine.hop(args);
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "hop {args:?} printed no JSON: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code().unwrap(), report)
}

fn seat_seen_from(machine: &Machine) -> Value {
    hop_json(machine, &["seat", "--json"]).1["seat"].clone()
}

#[test]
fn an_agent_on_any_machine_hops_the_screen_the_user_is_sitting_at() {
    let (mac_mini, sthdev, _mac_mini_daemon, _sthdev_daemon) =
        home_pair(EVERYTHING_AND_STEER, EVERYTHING_AND_STEER);
    let viewer = FakeViewer::listen(&mac_mini);
    assert_eq!(
        sthdev.link_to("mac-mini").unwrap()["sends"],
        serde_json::json!(["pixels", "input", "wakeup", "steer"])
    );

    let (unknown_code, unknown) = hop_json(&sthdev, &["to", "mac-mini", "--json"]);
    assert_eq!(
        (unknown_code, unknown["outcome"].as_str()),
        (3, Some("no_seat"))
    );
    assert_eq!(sthdev.hop(&["seat"]).status.code(), Some(3));

    real_input(&sthdev, 30_000_000);
    real_input(&mac_mini, 0);
    assert!(
        eventually(|| seat_seen_from(&sthdev) == "mac-mini"),
        "sthdev never learned the user sits at the mac mini"
    );
    assert_eq!(seat_seen_from(&mac_mini), "mac-mini");

    let (dry_code, dry) = hop_json(&sthdev, &["to", "sthdev", "--json", "--dry-run"]);
    assert_eq!((dry_code, dry["outcome"].as_str()), (0, Some("would_hop")));
    assert!(viewer.heard().is_empty(), "a dry run reached the viewer");

    let (code, shown) = hop_json(&sthdev, &["to", "sthdev", "--json"]);
    assert_eq!(code, 0, "{shown}");
    assert_eq!(shown["outcome"], "shown");
    assert_eq!(shown["seat"], "mac-mini");
    let heard = viewer.heard();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0]["peer"], "sthdev");
    assert_eq!(heard[0]["reason"], "command");

    let (here_code, here) = hop_json(&sthdev, &["to", "mac-mini", "--json"]);
    assert_eq!(
        (here_code, here["outcome"].as_str()),
        (0, Some("already_there"))
    );

    let plain = sthdev.hop(&["back"]);
    assert_eq!(plain.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&plain.stdout).trim(),
        "mac-mini went back to what was in front before"
    );
    let heard = viewer.heard();
    assert_eq!(heard.len(), 2);
    assert!(heard[1]["back"]["requested_at_micros"].as_u64().unwrap() > 0);

    let (local_code, local) = hop_json(&mac_mini, &["to", "sthdev", "--json"]);
    assert_eq!((local_code, local["outcome"].as_str()), (0, Some("shown")));
    assert_eq!(
        viewer.heard().len(),
        3,
        "the seat itself hops through its own viewer"
    );

    let metrics = metrics_of(&sthdev);
    assert!(metrics.contains("\"event\":\"hop_asked\""));
    let seat_metrics = metrics_of(&mac_mini);
    assert!(seat_metrics.contains("\"event\":\"steer_done\",\"from\":\"sthdev\""));
}

#[test]
fn the_seat_follows_real_input_but_not_input_screen_hop_injected() {
    let (mac_mini, sthdev, _mac_mini_daemon, _sthdev_daemon) =
        home_pair(EVERYTHING_AND_STEER, EVERYTHING_AND_STEER);
    real_input(&mac_mini, 5_000_000);
    real_input(&sthdev, 0);
    assert!(eventually(|| seat_seen_from(&mac_mini) == "sthdev"));
    real_input(&mac_mini, 0);
    assert!(eventually(|| seat_seen_from(&sthdev) == "mac-mini"));

    let (mut capture, _) = FrameClient::connect(&sthdev, RoleRequest::Capture);
    let (mut viewer, _) = FrameClient::connect(
        &mac_mini,
        RoleRequest::Viewer {
            peer: "sthdev".to_owned(),
        },
    );
    std::thread::sleep(Duration::from_millis(300));
    viewer.send(&ClientMessage::Input(LocalInput {
        marker: None,
        kind: InputKind::Move { x: 1, y: 1 },
    }));
    capture.next_input();
    real_input(&sthdev, 0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        seat_seen_from(&mac_mini),
        "mac-mini",
        "input the mac mini injected into sthdev moved the seat to sthdev"
    );
}

#[test]
fn hopping_needs_steer_from_both_policies() {
    let without_steer = "    channels: [pixels, input, wakeup]\n";
    let (mac_mini, sthdev, _mac_mini_daemon, _sthdev_daemon) =
        home_pair(EVERYTHING_AND_STEER, without_steer);
    let viewer = FakeViewer::listen(&mac_mini);
    real_input(&mac_mini, 0);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        seat_seen_from(&sthdev),
        Value::Null,
        "a machine that may not steer the mac mini learned its input time"
    );
    real_input(&sthdev, 60_000_000);
    let (code, report) = hop_json(&mac_mini, &["to", "sthdev", "--json"]);
    assert_eq!((code, report["outcome"].as_str()), (0, Some("shown")));
    let (_, from_sthdev) = hop_json(&mac_mini, &["seat", "--json"]);
    assert_eq!(from_sthdev["seat"], "mac-mini");
    let sthdev_seat = hop_json(&sthdev, &["seat", "--json"]).1;
    assert_eq!(sthdev_seat["seat"], "sthdev", "{sthdev_seat}");
    let (back_code, back) = hop_json(&sthdev, &["back", "--json"]);
    assert_eq!(back["seat"], "sthdev");
    assert_ne!(back_code, 2, "{back}");
    assert_eq!(
        viewer.heard().len(),
        1,
        "only the mac mini's own hop reached its viewer"
    );
}

#[test]
fn the_seat_refuses_to_show_a_machine_its_policy_does_not_let_it_watch() {
    let steer_only = "    channels: [steer, input]\n";
    let (mac_mini, sthdev, _mac_mini_daemon, _sthdev_daemon) =
        home_pair(steer_only, EVERYTHING_AND_STEER);
    let viewer = FakeViewer::listen(&mac_mini);
    real_input(&mac_mini, 0);
    assert!(eventually(|| seat_seen_from(&sthdev) == "mac-mini"));
    let (code, refused) = hop_json(&sthdev, &["to", "sthdev", "--json"]);
    assert_eq!(
        (code, refused["outcome"].as_str()),
        (2, Some("refused")),
        "{refused}"
    );
    assert!(viewer.heard().is_empty());
}

#[test]
fn the_mac_app_takes_a_hop_and_reports_what_it_did() {
    let mac_mini = Machine::new("mac-mini").notified_by_app();
    let sthdev = Machine::new("sthdev");
    mac_mini.write_policy(&format!(
        "machines:\n  sthdev: {}\nallow:\n  - with: [sthdev]\n{EVERYTHING_AND_STEER}",
        sthdev.key()
    ));
    let mac_mini_daemon = mac_mini.start(0);
    sthdev.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n{EVERYTHING_AND_STEER}",
        mac_mini.key(),
        reach(mac_mini_daemon.port)
    ));
    let _sthdev_daemon = sthdev.start(0);
    assert!(eventually(|| sthdev.link_to("mac-mini").is_some()));
    real_input(&mac_mini, 0);
    assert!(eventually(|| seat_seen_from(&sthdev) == "mac-mini"));

    let (code, no_app) = hop_json(&sthdev, &["to", "sthdev", "--json"]);
    assert_eq!((code, no_app["outcome"].as_str()), (1, Some("failed")));
    assert!(
        no_app["message"]
            .as_str()
            .unwrap()
            .contains("app is not running")
    );

    let state = mac_mini.state();
    let app = std::thread::spawn(move || {
        let ask = |request: Value| {
            let mut stream = UnixStream::connect(state.join("hopd.sock")).unwrap();
            stream.write_all(format!("{request}\n").as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            serde_json::from_str::<Value>(answer.trim()).unwrap()
        };
        let taken = ask(serde_json::json!({"request": "take_steer"}));
        let steer = taken["steer"].clone();
        let recorded =
            ask(serde_json::json!({"request": "steered", "id": steer["id"], "outcome": "shown"}));
        (steer, recorded)
    });
    std::thread::sleep(Duration::from_millis(300));
    let (code, shown) = hop_json(&sthdev, &["to", "sthdev", "--json"]);
    let (steer, recorded) = app.join().unwrap();
    assert_eq!(
        (code, shown["outcome"].as_str()),
        (0, Some("shown")),
        "{shown}"
    );
    assert_eq!(steer["action"], "to");
    assert_eq!(steer["machine"], "sthdev");
    assert_eq!(recorded["known"], true);
}

#[test]
fn a_hop_reaches_the_restarted_mac_app_not_the_one_that_quit() {
    let mac_mini = Machine::new("mac-mini").notified_by_app();
    let sthdev = Machine::new("sthdev");
    mac_mini.write_policy(&format!(
        "machines:\n  sthdev: {}\nallow:\n  - with: [sthdev]\n{EVERYTHING_AND_STEER}",
        sthdev.key()
    ));
    let mac_mini_daemon = mac_mini.start(0);
    sthdev.write_policy(&format!(
        "machines:\n  mac-mini: {}\nreach:\n  mac-mini: [\"{}\"]\nallow:\n  - with: [mac-mini]\n{EVERYTHING_AND_STEER}",
        mac_mini.key(),
        reach(mac_mini_daemon.port)
    ));
    let _sthdev_daemon = sthdev.start(0);
    assert!(eventually(|| sthdev.link_to("mac-mini").is_some()));
    real_input(&mac_mini, 0);
    assert!(eventually(|| seat_seen_from(&sthdev) == "mac-mini"));

    let socket = mac_mini.state().join("hopd.sock");
    let quit_app = UnixStream::connect(&socket).unwrap();
    (&quit_app)
        .write_all(format!("{}\n", serde_json::json!({"request": "take_steer"})).as_bytes())
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(quit_app);
    std::thread::sleep(Duration::from_millis(300));

    let app = std::thread::spawn(move || {
        let ask = |request: Value| {
            let mut stream = UnixStream::connect(&socket).unwrap();
            stream.write_all(format!("{request}\n").as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            serde_json::from_str::<Value>(answer.trim()).unwrap()
        };
        let taken = ask(serde_json::json!({"request": "take_steer"}));
        ask(
            serde_json::json!({"request": "steered", "id": taken["steer"]["id"], "outcome": "shown"}),
        )
    });
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let (code, shown) = hop_json(&sthdev, &["to", "sthdev", "--json"]);
    let recorded = app.join().unwrap();
    assert_eq!(
        (code, shown["outcome"].as_str()),
        (0, Some("shown")),
        "{shown}"
    );
    assert_eq!(recorded["known"], true);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn hop_mcp_lists_the_three_tools_and_answers_the_seat() {
    let (mac_mini, _sthdev, _mac_mini_daemon, _sthdev_daemon) =
        home_pair(EVERYTHING_AND_STEER, EVERYTHING_AND_STEER);
    real_input(&mac_mini, 0);
    let mut child = Command::new(env!("CARGO_BIN_EXE_hop"))
        .arg("--config-dir")
        .arg(mac_mini.config())
        .arg("--state-dir")
        .arg(mac_mini.state())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "hop_seat", "arguments": {}}}),
    ];
    let input: String = requests
        .iter()
        .map(|request| format!("{request}\n"))
        .collect();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        replies.len(),
        3,
        "a notification got an answer: {replies:?}"
    );
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "screen-hop");
    let tools: Vec<&str> = replies[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(tools, vec!["hop_to", "hop_back", "hop_seat"]);
    assert_eq!(
        replies[2]["result"]["structuredContent"]["seat"],
        "mac-mini"
    );
    assert_eq!(replies[2]["result"]["isError"], false);
}
