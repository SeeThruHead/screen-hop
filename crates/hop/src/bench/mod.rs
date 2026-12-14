pub mod events;
pub mod reference;
pub mod report;
pub mod sharpness;
pub mod usage;
pub mod watch;

use std::collections::BTreeMap;
use std::time::Duration;

use futures::{StreamExt, TryStreamExt};
use hop_wakeup::UnixMillis;

use crate::control::{self, Answer, Request};
use crate::error::HopError;
use crate::identity;
use crate::paths::Paths;
use crate::view::{self, ViewReason, ViewRequest};
use events::Recorded;
use report::{
    FrameSize, Measured, Measurements, Report, SCHEMA, Samples, Supporting, TextSharpness,
};
use sharpness::Sharpness;
use usage::{Process, Sampler, Usage};
use watch::{WatchPlan, Watched};

const EVENTS_SETTLE: Duration = Duration::from_millis(600);
const VIEW_SETTLE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub peer: String,
    pub duration: Duration,
    pub runs: usize,
    pub marker_every: Duration,
    pub send_input: bool,
    pub open_view: bool,
    pub wakes: usize,
    pub processes: Vec<Process>,
    pub commit: String,
    pub notes: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct Run {
    watched: Watched,
    sharpness: Option<Sharpness>,
    usage: Usage,
    recorded: Recorded,
}

pub async fn run(paths: &Paths, options: &BenchOptions) -> Result<Report, HopError> {
    let machine = identity::load(&paths.identity())?.name.to_string();
    let started_at = UnixMillis::now();
    let transport = transport_to(paths, &options.peer).await;
    let runs = sequential_runs(paths, options).await?;
    Ok(report(Outcome {
        machine,
        transport,
        started_at,
        options,
        runs: &runs,
    }))
}

async fn sequential_runs(paths: &Paths, options: &BenchOptions) -> Result<Vec<Run>, HopError> {
    futures::stream::iter(0..options.runs)
        .then(|_| one_run(paths, options))
        .try_collect()
        .await
}

async fn one_run(paths: &Paths, options: &BenchOptions) -> Result<Run, HopError> {
    let from = UnixMillis::now();
    let sampler = Sampler::start(&options.processes);
    open_view_if_asked(paths, options).await;
    send_wakes(paths, options).await?;
    let watched = watch_for(paths, options).await?;
    let usage = sampler.finish();
    tokio::time::sleep(EVENTS_SETTLE).await;
    let recorded = events::since(&paths.metrics(), from.0, &options.peer)?;
    let sharpness = sharpness::against_reference(&watched.canvas);
    Ok(Run {
        watched,
        sharpness,
        usage,
        recorded,
    })
}

async fn transport_to(paths: &Paths, peer: &str) -> Option<String> {
    match control::ask(&paths.socket(), &Request::Status).await {
        Ok(Answer::Status(status)) => status
            .links
            .into_iter()
            .find(|link| link.peer == peer)
            .map(|link| link.kind),
        _ => None,
    }
}

async fn open_view_if_asked(paths: &Paths, options: &BenchOptions) {
    if !options.open_view {
        return;
    }
    let request = ViewRequest::now(&options.peer, ViewReason::Click);
    if let Err(error) = view::show(paths, &request).await {
        eprintln!("hop bench: could not open the view: {error}");
    }
    tokio::time::sleep(VIEW_SETTLE).await;
}

async fn send_wakes(paths: &Paths, options: &BenchOptions) -> Result<(), HopError> {
    futures::stream::iter(0..options.wakes)
        .then(|index| {
            crate::cli::queue_wake(
                paths,
                std::slice::from_ref(&options.peer),
                format!("hop bench wake-up {} (no action needed)", index + 1),
            )
        })
        .try_collect::<Vec<_>>()
        .await
        .map(|_| ())
}

async fn watch_for(paths: &Paths, options: &BenchOptions) -> Result<Watched, HopError> {
    let frames = paths.frames();
    let plan = WatchPlan {
        peer: options.peer.clone(),
        duration: options.duration,
        marker_every: options.marker_every,
        send_input: options.send_input,
    };
    tokio::task::spawn_blocking(move || watch::watch(&frames, &plan))
        .await
        .map_err(|error| HopError::Bench(error.to_string()))?
        .map_err(|error| HopError::Bench(error.to_string()))
}

struct Outcome<'a> {
    machine: String,
    transport: Option<String>,
    started_at: UnixMillis,
    options: &'a BenchOptions,
    runs: &'a [Run],
}

fn per_run(runs: &[Run], take: impl Fn(&Run) -> Vec<f64>) -> Samples {
    Samples::of_runs(runs.iter().map(take).collect())
}

fn one(value: Option<f64>) -> Vec<f64> {
    value.into_iter().collect()
}

fn millis(micros: &[u64]) -> Vec<f64> {
    micros
        .iter()
        .map(|micros| *micros as f64 / 1000.0)
        .collect()
}

fn report(outcome: Outcome<'_>) -> Report {
    let runs = outcome.runs;
    Report {
        schema: SCHEMA.to_owned(),
        machine: outcome.machine,
        peer: outcome.options.peer.clone(),
        transport: outcome.transport,
        commit: outcome.options.commit.clone(),
        notes: outcome.options.notes.clone(),
        started_at_millis: outcome.started_at.0,
        seconds_per_run: outcome.options.duration.as_secs_f64(),
        runs: runs.len(),
        frame: runs
            .iter()
            .find_map(|run| run.watched.frame())
            .map(|size| FrameSize {
                width: size.width,
                height: size.height,
            }),
        measurements: measurements(runs, outcome.options),
        supporting: supporting(runs),
    }
}

fn measurements(runs: &[Run], options: &BenchOptions) -> Measurements {
    Measurements {
        input_to_photon_ms: per_run(runs, |run| millis(&run.watched.echoes_micros)).measured(
            "no marked input was echoed: the link does not carry input from here, or the host does not inject it yet (macOS needs Accessibility)",
        ),
        frame_rate_fps: per_run(runs, |run| one(run.watched.full_frames_per_second())).measured(
            "the source never changed the whole screen twice: show hop-pattern --scroll (or other full-screen motion) on the host",
        ),
        text_sharpness: text_sharpness(runs),
        click_to_screen_ms: per_run(runs, |run| run.recorded.view_shown_ms.clone()).measured(
            match options.open_view {
                true => "the viewer reported no view_shown: is hop-viewer (or the Mac app) running?",
                false => "no view was opened during the run: pass --open-view, or click a wake-up at the desk",
            },
        ),
        back_ms: back(runs),
        cpu_percent: cpu(runs, options),
        gpu_percent: per_run(runs, |run| one(run.usage.gpu_percent))
            .measured("the OS reported no GPU busy figure"),
    }
}

fn text_sharpness(runs: &[Run]) -> TextSharpness {
    let waiting =
        "the reference text pattern was not on the source screen: run hop-pattern on the host";
    let lossless = runs.iter().any(|run| run.sharpness.is_some())
        && runs
            .iter()
            .filter_map(|run| run.sharpness)
            .all(|found| found.mean_squared_error == 0.0);
    TextSharpness {
        ssim: per_run(runs, |run| one(run.sharpness.map(|found| found.ssim))).measured(waiting),
        psnr_db: match lossless {
            true => Measured::Lossless,
            false => per_run(runs, |run| {
                one(run.sharpness.and_then(|found| found.psnr_db()))
            })
            .measured(waiting),
        },
        mean_squared_error: per_run(runs, |run| {
            one(run.sharpness.map(|found| found.mean_squared_error))
        })
        .measured(waiting),
    }
}

fn back(runs: &[Run]) -> Measured {
    let not_returned: usize = runs.iter().map(|run| run.recorded.back_not_returned).sum();
    let waiting = match not_returned {
        0 => "no back action during the run: press Ctrl+Alt+Super+B (or ⌃⌥⌘B) in the viewer at the desk".to_owned(),
        count => format!(
            "{count} back actions ran but none returned to a window (no Hyprland or macOS desktop behind the viewer)"
        ),
    };
    per_run(runs, |run| run.recorded.back_returned_ms.clone()).measured(&waiting)
}

fn cpu(runs: &[Run], options: &BenchOptions) -> BTreeMap<String, Measured> {
    options
        .processes
        .iter()
        .map(|process| {
            let label = process.label.clone();
            let measured = per_run(runs, |run| one(run.usage.cpu_percent.get(&label).copied()))
                .measured("the process was not running or its CPU time was unreadable");
            (label, measured)
        })
        .collect()
}

fn supporting(runs: &[Run]) -> Supporting {
    Supporting {
        hopd_input_echoed_ms: per_run(runs, |run| run.recorded.hopd_input_echoed_ms.clone())
            .measured("hopd recorded no input_echoed for this peer"),
        viewer_presented_fps: per_run(runs, |run| run.recorded.view_rate_fps.clone())
            .measured("no viewer reported view_rate for this peer"),
        batches_per_second: per_run(runs, |run| one(run.watched.batches_per_second()))
            .measured("fewer than two tile batches arrived after the first picture"),
        attach_to_first_picture_ms: per_run(runs, |run| {
            one(run
                .watched
                .attach_to_first_picture
                .map(|elapsed| elapsed.as_secs_f64() * 1000.0))
        })
        .measured("no picture arrived after attaching"),
        link_round_trip_ms: per_run(runs, |run| run.recorded.round_trip_ms.clone())
            .measured("hopd recorded no round trip to this peer"),
        wake_enqueue_to_ack_ms: per_run(runs, |run| run.recorded.wake_ack_ms.clone())
            .measured("no wake-up was acked during the run: pass --wakes"),
    }
}
