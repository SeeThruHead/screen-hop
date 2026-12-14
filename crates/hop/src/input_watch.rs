use std::time::Duration;

use crate::context::Shared;
use crate::metrics::Event;

pub const IDLE_AFTER: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputWatch {
    Auto,
    Off,
}

pub async fn run(context: Shared, watch: InputWatch) {
    match watch {
        InputWatch::Off => {
            context.metrics.emit(Event::InputWatch {
                source: "off".to_owned(),
                running: false,
                reason: "turned off with --input-watch off".to_owned(),
            });
            futures::future::pending::<()>().await
        }
        InputWatch::Auto => platform::watch(context).await,
    }
}

pub fn idle_from_ioreg(output: &str) -> Option<Duration> {
    output
        .lines()
        .find_map(|line| line.split_once("\"HIDIdleTime\" = "))
        .map(|(_, nanos)| nanos)
        .and_then(|nanos| nanos.trim().parse::<u64>().ok())
        .map(Duration::from_nanos)
}

#[cfg(target_os = "macos")]
mod platform {
    use std::time::{Duration, Instant};

    use futures::StreamExt;
    use tokio::process::Command;

    use super::{TICK, idle_from_ioreg};
    use crate::context::Shared;
    use crate::seat;

    const IOREG_TIMEOUT: Duration = Duration::from_secs(5);

    pub async fn watch(context: Shared) {
        tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(TICK))
            .then(|_| hid_idle_time())
            .for_each(|idle| {
                if let Some(input_at) = idle.and_then(|idle| Instant::now().checked_sub(idle)) {
                    seat::observed_local_input(&context, input_at);
                }
                futures::future::ready(())
            })
            .await;
    }

    async fn hid_idle_time() -> Option<Duration> {
        let output = tokio::time::timeout(
            IOREG_TIMEOUT,
            Command::new("ioreg")
                .args(["-c", "IOHIDSystem", "-d", "4"])
                .kill_on_drop(true)
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        idle_from_ioreg(&String::from_utf8_lossy(&output.stdout))
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use futures::StreamExt;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::{Child, ChildStdout, Command};
    use tokio::sync::watch;

    use super::{IDLE_AFTER, TICK};
    use crate::context::Shared;
    use crate::metrics::Event;
    use crate::seat;

    const RESTART_AFTER: Duration = Duration::from_secs(5);
    const IDLE_BINARY: &str = "hop-idle";

    pub async fn watch(context: Shared) {
        futures::stream::repeat(())
            .then(|()| watch_idle_lines(context.clone()))
            .take_while(|restart| futures::future::ready(*restart))
            .for_each(|_| tokio::time::sleep(RESTART_AFTER))
            .await;
        futures::future::pending::<()>().await
    }

    async fn watch_idle_lines(context: Shared) -> bool {
        let Some((source, mut child)) = spawn_idle_watcher() else {
            context.metrics.emit(Event::InputWatch {
                source: "none".to_owned(),
                running: false,
                reason: format!("neither {IDLE_BINARY} nor swayidle could start"),
            });
            return false;
        };
        let Some(stdout) = child.stdout.take() else {
            return false;
        };
        context.metrics.emit(Event::InputWatch {
            source: source.clone(),
            running: true,
            reason: "started".to_owned(),
        });
        let active = watch::Sender::new(false);
        tokio::select! {
            () = follow_lines(&context, &active, stdout) => {},
            () = tick_while_active(&context, &active) => {},
        }
        let _ = child.kill().await;
        context.metrics.emit(Event::InputWatch {
            source,
            running: false,
            reason: "the idle watcher exited".to_owned(),
        });
        true
    }

    fn spawn_idle_watcher() -> Option<(String, Child)> {
        let ours = sibling(IDLE_BINARY).map(|path| {
            Command::new(path)
                .arg("--idle-after-ms")
                .arg(IDLE_AFTER.as_millis().to_string())
                .stdout(Stdio::piped())
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map(|child| (IDLE_BINARY.to_owned(), child))
        });
        let swayidle = || {
            Command::new("swayidle")
                .args([
                    "-w",
                    "timeout",
                    &IDLE_AFTER.as_secs().to_string(),
                    "echo idle",
                    "resume",
                    "echo active",
                ])
                .stdout(Stdio::piped())
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map(|child| ("swayidle".to_owned(), child))
        };
        ours.and_then(Result::ok).or_else(|| swayidle().ok())
    }

    async fn follow_lines(context: &Shared, active: &watch::Sender<bool>, stdout: ChildStdout) {
        futures::stream::unfold(BufReader::new(stdout).lines(), |mut lines| async move {
            let line = lines.next_line().await.ok().flatten()?;
            Some((line, lines))
        })
        .for_each(|line| {
            heard(context, active, line.trim());
            futures::future::ready(())
        })
        .await;
    }

    fn heard(context: &Shared, active: &watch::Sender<bool>, line: &str) {
        let now = Instant::now();
        match line {
            "active" => {
                active.send_replace(true);
                seat::observed_local_input(context, now);
            }
            "idle" => {
                active.send_replace(false);
                if let Some(last_input) = now.checked_sub(IDLE_AFTER) {
                    seat::observed_local_input(context, last_input);
                }
            }
            _ => {}
        }
    }

    async fn tick_while_active(context: &Shared, active: &watch::Sender<bool>) {
        tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(TICK))
            .for_each(|_| {
                if *active.borrow() {
                    seat::observed_local_input(context, Instant::now());
                }
                futures::future::ready(())
            })
            .await;
    }

    fn sibling(binary: &str) -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(binary)))
            .filter(|path| path.exists())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_idle_time_is_read_from_ioreg_in_nanoseconds() {
        let output = "    | |   \"HIDIdleTime\" = 2500000000\n    | |   \"Other\" = 1\n";
        assert_eq!(idle_from_ioreg(output), Some(Duration::from_millis(2500)));
        assert_eq!(idle_from_ioreg("nothing here"), None);
    }
}
