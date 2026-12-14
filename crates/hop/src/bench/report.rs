use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SCHEMA: &str = "screen-hop-bench/1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Measured {
    Measured {
        median: f64,
        min: f64,
        max: f64,
        spread: f64,
        per_run: Vec<f64>,
        samples: usize,
    },
    Lossless,
    Waiting {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Samples {
    pub per_run: Vec<Vec<f64>>,
}

impl Samples {
    pub fn of_runs(per_run: Vec<Vec<f64>>) -> Samples {
        Samples { per_run }
    }

    pub fn measured(&self, waiting: &str) -> Measured {
        let run_medians: Vec<f64> = self
            .per_run
            .iter()
            .filter_map(|samples| median(samples))
            .collect();
        let samples = self.per_run.iter().map(Vec::len).sum();
        match median(&run_medians) {
            None => Measured::Waiting {
                reason: waiting.to_owned(),
            },
            Some(middle) => {
                let min = run_medians.iter().copied().fold(f64::INFINITY, f64::min);
                let max = run_medians
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max);
                Measured::Measured {
                    median: round(middle),
                    min: round(min),
                    max: round(max),
                    spread: round(max - min),
                    per_run: run_medians.into_iter().map(round).collect(),
                    samples,
                }
            }
        }
    }
}

pub fn median(samples: &[f64]) -> Option<f64> {
    let sorted: Vec<f64> = {
        let mut copy = samples.to_vec();
        copy.sort_by(f64::total_cmp);
        copy
    };
    let count = sorted.len();
    match count {
        0 => None,
        _ if count % 2 == 1 => Some(sorted[count / 2]),
        _ => Some((sorted[count / 2 - 1] + sorted[count / 2]) / 2.0),
    }
}

fn not_recorded() -> Measured {
    Measured::Waiting {
        reason: "recorded before hop bench measured it".to_owned(),
    }
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextSharpness {
    pub ssim: Measured,
    pub psnr_db: Measured,
    pub mean_squared_error: Measured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measurements {
    pub input_to_photon_ms: Measured,
    pub frame_rate_fps: Measured,
    pub text_sharpness: TextSharpness,
    pub click_to_screen_ms: Measured,
    pub back_ms: Measured,
    pub cpu_percent: BTreeMap<String, Measured>,
    pub gpu_percent: Measured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Supporting {
    pub hopd_input_echoed_ms: Measured,
    pub viewer_presented_fps: Measured,
    pub batches_per_second: Measured,
    #[serde(default = "not_recorded")]
    pub attach_to_first_picture_ms: Measured,
    pub link_round_trip_ms: Measured,
    pub wake_enqueue_to_ack_ms: Measured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub schema: String,
    pub machine: String,
    pub peer: String,
    pub transport: Option<String>,
    pub commit: String,
    pub notes: BTreeMap<String, String>,
    pub started_at_millis: u64,
    pub seconds_per_run: f64,
    pub runs: usize,
    pub frame: Option<FrameSize>,
    pub measurements: Measurements,
    pub supporting: Supporting,
}
