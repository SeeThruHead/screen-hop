#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use hop::view::{ViewAnswer, ViewReason, ViewRequest};
use serde_json::Value;

const NOTIFICATION_ID: u32 = 7;

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn eventually<T>(mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(15);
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

struct Machine {
    home: tempfile::TempDir,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let machine = Machine {
            home: tempfile::tempdir().unwrap(),
        };
        assert!(machine.hop(&["init", "--name", name]).status.success());
        machine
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

    fn key(&self) -> String {
        let pair: Value = serde_json::from_slice(&self.hop(&["pair", "--json"]).stdout).unwrap();
        pair["key"].as_str().unwrap().to_owned()
    }

    fn start(&self, bus: &str, notifier: &str) -> (Killed, String) {
        std::fs::create_dir_all(self.state()).unwrap();
        let address_file = self.state().join("hopd.addr");
        let child = Command::new(env!("CARGO_BIN_EXE_hopd"))
            .arg("--config-dir")
            .arg(self.config())
            .arg("--state-dir")
            .arg(self.state())
            .args([
                "--listen",
                "127.0.0.1:0",
                "--beacon-port",
                "0",
                "--notifier",
                notifier,
            ])
            .env("DBUS_SESSION_BUS_ADDRESS", bus)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let address = eventually(|| std::fs::read_to_string(&address_file).ok()).unwrap();
        (Killed(child), address)
    }

    fn metrics(&self) -> String {
        std::fs::read_to_string(self.state().join("metrics.jsonl")).unwrap_or_default()
    }
}

fn private_bus(directory: &Path) -> (Killed, String) {
    let address = format!("unix:path={}", directory.join("bus").display());
    let child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address={address}"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    eventually(|| directory.join("bus").exists().then_some(())).unwrap();
    (Killed(child), address)
}

struct FakeNotifications {
    shown: tokio::sync::mpsc::UnboundedSender<(String, Vec<String>)>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl FakeNotifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app_name: &str,
        _replaces_id: u32,
        _app_icon: &str,
        summary: &str,
        _body: &str,
        actions: Vec<String>,
        _hints: std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let _ = self.shown.send((summary.to_owned(), actions));
        NOTIFICATION_ID
    }
}

fn click_every_notification(bus: String) -> mpsc::Receiver<(String, Vec<String>)> {
    let (seen, notifications) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let (shown, shown_rx) = tokio::sync::mpsc::unbounded_channel();
            let connection = zbus::connection::Builder::address(bus.as_str())
                .unwrap()
                .name("org.freedesktop.Notifications")
                .unwrap()
                .serve_at(
                    "/org/freedesktop/Notifications",
                    FakeNotifications { shown },
                )
                .unwrap()
                .build()
                .await
                .unwrap();
            tokio_stream::wrappers::UnboundedReceiverStream::new(shown_rx)
                .for_each(|notification| {
                    seen.send(notification).unwrap();
                    let connection = connection.clone();
                    async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        connection
                            .emit_signal(
                                None::<&str>,
                                "/org/freedesktop/Notifications",
                                "org.freedesktop.Notifications",
                                "ActionInvoked",
                                &(NOTIFICATION_ID, "view"),
                            )
                            .await
                            .unwrap();
                    }
                })
                .await;
        });
    });
    notifications
}

fn fake_viewer(socket: PathBuf) -> mpsc::Receiver<ViewRequest> {
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    let (asked, requests) = mpsc::channel();
    std::thread::spawn(move || {
        listener.incoming().flatten().for_each(|stream| {
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            asked
                .send(serde_json::from_str(line.trim()).unwrap())
                .unwrap();
            let answer = serde_json::to_string(&ViewAnswer { accepted: true }).unwrap();
            (&stream)
                .write_all(format!("{answer}\n").as_bytes())
                .unwrap();
        })
    });
    requests
}

#[test]
fn clicking_show_on_a_wakeup_notification_brings_up_the_senders_screen() {
    let have_dbus = Command::new("sh")
        .args(["-c", "command -v dbus-daemon"])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !have_dbus {
        eprintln!("skipped: needs dbus-daemon for a private session bus");
        return;
    }
    let bus_directory = tempfile::tempdir().unwrap();
    let (_bus, bus) = private_bus(bus_directory.path());
    let notifications = click_every_notification(bus.clone());

    let sender = Machine::new("mac-mini");
    let receiver = Machine::new("sthdev");
    let view_requests = fake_viewer(receiver.state().join("viewer.sock"));
    std::fs::write(
        receiver.config().join("policy.yaml"),
        format!(
            "machines:\n  mac-mini: {}\nallow:\n  - with: [mac-mini]\n    receive: [wakeup]\n",
            sender.key()
        ),
    )
    .unwrap();
    let (_receiver_daemon, receiver_address) = receiver.start(&bus, "desktop");
    std::fs::write(
        sender.config().join("policy.yaml"),
        format!(
            "machines:\n  sthdev: {}\nreach:\n  sthdev: [\"{receiver_address}\"]\nallow:\n  - with: [sthdev]\n    send: [wakeup]\n",
            receiver.key()
        ),
    )
    .unwrap();
    let (_sender_daemon, _) = sender.start(&bus, "silent");

    assert!(
        sender
            .hop(&["wake", "--to", "sthdev", "Mac mini build finished"])
            .status
            .success()
    );
    let (summary, actions) = notifications
        .recv_timeout(Duration::from_secs(20))
        .expect("no notification reached the session bus");
    assert_eq!(summary, "mac-mini needs you");
    assert_eq!(actions, vec!["view".to_owned(), "Show mac-mini".to_owned()]);

    let request = view_requests
        .recv_timeout(Duration::from_secs(10))
        .expect("the click never asked the viewer for the sender's screen");
    assert_eq!(request.peer, "mac-mini");
    assert_eq!(request.reason, ViewReason::Click);
    let metrics = eventually(|| {
        let metrics = receiver.metrics();
        (metrics.contains("\"event\":\"wake_shown\"")
            && metrics.contains("\"event\":\"wake_clicked\""))
        .then_some(metrics)
    });
    assert!(
        metrics.is_some(),
        "wake_shown and wake_clicked were not both recorded"
    );
}
