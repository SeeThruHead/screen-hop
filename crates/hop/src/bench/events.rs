use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recorded {
    pub view_shown_ms: Vec<f64>,
    pub back_returned_ms: Vec<f64>,
    pub back_not_returned: usize,
    pub hopd_input_echoed_ms: Vec<f64>,
    pub view_rate_fps: Vec<f64>,
    pub round_trip_ms: Vec<f64>,
    pub wake_ack_ms: Vec<f64>,
}

#[derive(Deserialize)]
struct Line {
    at_millis: u64,
    #[serde(flatten)]
    event: Event,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    ViewShown {
        peer: String,
        open_to_picture_micros: u64,
    },
    BackDone {
        back_micros: u64,
        returned: bool,
    },
    InputEchoed {
        peer: String,
        input_to_frame_micros: u64,
    },
    ViewRate {
        peer: String,
        presented: u64,
        over_micros: u64,
    },
    RoundTrip {
        peer: String,
        micros: u64,
    },
    WakeAcked {
        peer: String,
        enqueue_to_ack_millis: u64,
    },
    #[serde(other)]
    Other,
}

pub fn since(metrics: &Path, from_millis: u64, peer: &str) -> std::io::Result<Recorded> {
    let text = match std::fs::read_to_string(metrics) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str::<Line>(line).ok())
        .filter(|line| line.at_millis >= from_millis)
        .fold(Recorded::default(), |recorded, line| {
            recorded.with(line.event, peer)
        }))
}

fn millis(micros: u64) -> f64 {
    micros as f64 / 1000.0
}

fn and(samples: Vec<f64>, sample: f64) -> Vec<f64> {
    samples.into_iter().chain([sample]).collect()
}

impl Recorded {
    fn with(self, event: Event, peer: &str) -> Recorded {
        match event {
            Event::ViewShown {
                peer: seen,
                open_to_picture_micros,
            } if seen == peer => Recorded {
                view_shown_ms: and(self.view_shown_ms, millis(open_to_picture_micros)),
                ..self
            },
            Event::BackDone {
                back_micros,
                returned: true,
            } => Recorded {
                back_returned_ms: and(self.back_returned_ms, millis(back_micros)),
                ..self
            },
            Event::BackDone {
                returned: false, ..
            } => Recorded {
                back_not_returned: self.back_not_returned + 1,
                ..self
            },
            Event::InputEchoed {
                peer: seen,
                input_to_frame_micros,
            } if seen == peer => Recorded {
                hopd_input_echoed_ms: and(self.hopd_input_echoed_ms, millis(input_to_frame_micros)),
                ..self
            },
            Event::ViewRate {
                peer: seen,
                presented,
                over_micros,
            } if seen == peer && over_micros > 0 => Recorded {
                view_rate_fps: and(
                    self.view_rate_fps,
                    presented as f64 * 1_000_000.0 / over_micros as f64,
                ),
                ..self
            },
            Event::RoundTrip { peer: seen, micros } if seen == peer => Recorded {
                round_trip_ms: and(self.round_trip_ms, millis(micros)),
                ..self
            },
            Event::WakeAcked {
                peer: seen,
                enqueue_to_ack_millis,
            } if seen == peer => Recorded {
                wake_ack_ms: and(self.wake_ack_ms, enqueue_to_ack_millis as f64),
                ..self
            },
            _ => self,
        }
    }
}
