use std::collections::BTreeMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const GPU_SAMPLE_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub label: String,
    pub pid: u32,
}

impl std::str::FromStr for Process {
    type Err = String;

    fn from_str(text: &str) -> Result<Process, String> {
        let (label, pid) = text
            .split_once('=')
            .ok_or_else(|| format!("{text}: expected label=pid, for example hopd=1234"))?;
        let pid = pid
            .parse()
            .map_err(|_| format!("{text}: {pid} is not a process id"))?;
        Ok(Process {
            label: label.to_owned(),
            pid,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub cpu_percent: BTreeMap<String, f64>,
    pub gpu_percent: Option<f64>,
}

pub struct Sampler {
    started: Instant,
    cpu_at_start: Vec<(Process, Option<Duration>)>,
    stop_gpu: mpsc::Sender<()>,
    gpu: JoinHandle<Vec<f64>>,
}

impl Sampler {
    pub fn start(processes: &[Process]) -> Sampler {
        let (stop_gpu, stopped) = mpsc::channel();
        let gpu = std::thread::spawn(move || {
            std::iter::repeat_with(|| stopped.recv_timeout(GPU_SAMPLE_EVERY))
                .take_while(|waited| matches!(waited, Err(RecvTimeoutError::Timeout)))
                .filter_map(|_| gpu_busy_percent())
                .collect()
        });
        Sampler {
            started: Instant::now(),
            cpu_at_start: processes
                .iter()
                .map(|process| (process.clone(), cpu_time(process.pid)))
                .collect(),
            stop_gpu,
            gpu,
        }
    }

    pub fn finish(self) -> Usage {
        let wall = self.started.elapsed().as_secs_f64();
        let cpu_percent = self
            .cpu_at_start
            .into_iter()
            .filter_map(|(process, before)| {
                let after = cpu_time(process.pid)?;
                let used = after.checked_sub(before?)?.as_secs_f64();
                (wall > 0.0).then(|| (process.label, 100.0 * used / wall))
            })
            .collect();
        let _ = self.stop_gpu.send(());
        let gpu: Vec<f64> = self.gpu.join().unwrap_or_default();
        Usage {
            cpu_percent,
            gpu_percent: (!gpu.is_empty()).then(|| gpu.iter().sum::<f64>() / gpu.len() as f64),
        }
    }
}

#[cfg(target_os = "linux")]
fn cpu_time(pid: u32) -> Option<Duration> {
    const TICKS_PER_SECOND: u64 = 100;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_name = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    let user: u64 = fields.get(11)?.parse().ok()?;
    let system: u64 = fields.get(12)?.parse().ok()?;
    Some(Duration::from_millis(
        (user + system) * 1000 / TICKS_PER_SECOND,
    ))
}

#[cfg(not(target_os = "linux"))]
fn cpu_time(pid: u32) -> Option<Duration> {
    let output = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    parse_ps_time(String::from_utf8_lossy(&output.stdout).trim())
}

pub fn parse_ps_time(text: &str) -> Option<Duration> {
    let seconds = text
        .split(':')
        .map(|part| part.parse::<f64>().ok())
        .try_fold(0.0, |total, part| part.map(|value| total * 60.0 + value))?;
    (!text.is_empty()).then(|| Duration::from_secs_f64(seconds))
}

#[cfg(target_os = "linux")]
fn gpu_busy_percent() -> Option<f64> {
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("card"))
        .filter_map(|entry| {
            std::fs::read_to_string(entry.path().join("device/gpu_busy_percent")).ok()
        })
        .filter_map(|text| text.trim().parse::<f64>().ok())
        .reduce(f64::max)
}

#[cfg(not(target_os = "linux"))]
fn gpu_busy_percent() -> Option<f64> {
    let output = std::process::Command::new("ioreg")
        .args(["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"])
        .output()
        .ok()?;
    device_utilization(&String::from_utf8_lossy(&output.stdout))
}

pub fn device_utilization(ioreg: &str) -> Option<f64> {
    ioreg
        .split("\"Device Utilization %\"=")
        .skip(1)
        .filter_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<f64>().ok()
        })
        .reduce(f64::max)
}
