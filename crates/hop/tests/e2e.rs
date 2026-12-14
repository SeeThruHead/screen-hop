#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::Value;

struct Machine {
    home: tempfile::TempDir,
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
        };
        let init = machine.hop(&["init", "--name", name]);
        assert!(
            init.status.success(),
            "init failed: {}",
            String::from_utf8_lossy(&init.stderr)
        );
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
        let address_file = self.state().join("hopd.addr");
        let _ = std::fs::remove_file(&address_file);
        let child = Command::new(env!("CARGO_BIN_EXE_hopd"))
            .arg("--config-dir")
            .arg(self.config())
            .arg("--state-dir")
            .arg(self.state())
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--notifier")
            .arg("silent")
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
