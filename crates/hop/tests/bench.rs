#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hop::bench::events;
use hop::bench::reference;
use hop::bench::report::{
    FrameSize, Measured, Measurements, Report, SCHEMA, Samples, Supporting, TextSharpness, median,
};
use hop::bench::sharpness::{self, against_reference};
use hop::bench::usage::{Process, device_utilization, parse_ps_time};
use hop::frames::canvas::{Canvas, Size};
use hop::frames::wire::TileBatch;
use hop_codec::{ChangedTile, Rect};
use proptest::prelude::*;

const SIZE: Size = Size {
    width: 256,
    height: 128,
};

fn canvas_of(size: Size, pixels: Vec<u8>) -> Canvas {
    Canvas::default()
        .apply(&TileBatch {
            seq: 1,
            echoes_marker: None,
            received_age_micros: 0,
            width: size.width,
            height: size.height,
            full: true,
            tiles: vec![ChangedTile {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: size.width,
                    height: size.height,
                },
                bytes: Arc::from(pixels),
            }],
        })
        .unwrap()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn schema() -> jsonschema::Validator {
    let text = std::fs::read_to_string(repo_root().join("bench/schema.json")).unwrap();
    jsonschema::validator_for(&serde_json::from_str(&text).unwrap()).unwrap()
}

fn assert_valid(json: &serde_json::Value) {
    let validator = schema();
    let errors: Vec<String> = validator
        .iter_errors(json)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

fn waiting() -> Measured {
    Measured::Waiting {
        reason: "not measured in this test".to_owned(),
    }
}

fn report() -> Report {
    let measured = Samples::of_runs(vec![vec![10.0, 12.0], vec![11.0]]).measured("unused");
    Report {
        schema: SCHEMA.to_owned(),
        machine: "beta".to_owned(),
        peer: "alpha".to_owned(),
        transport: Some("loopback".to_owned()),
        commit: "0123abc".to_owned(),
        notes: BTreeMap::from([("scenario".to_owned(), "test".to_owned())]),
        started_at_millis: 1,
        seconds_per_run: 5.0,
        runs: 2,
        frame: Some(FrameSize {
            width: 800,
            height: 600,
        }),
        measurements: Measurements {
            input_to_photon_ms: measured.clone(),
            frame_rate_fps: measured.clone(),
            text_sharpness: TextSharpness {
                ssim: measured.clone(),
                psnr_db: Measured::Lossless,
                mean_squared_error: measured.clone(),
            },
            click_to_screen_ms: measured.clone(),
            back_ms: waiting(),
            cpu_percent: BTreeMap::from([("hopd".to_owned(), measured.clone())]),
            gpu_percent: waiting(),
        },
        supporting: Supporting {
            hopd_input_echoed_ms: measured.clone(),
            viewer_presented_fps: waiting(),
            batches_per_second: measured.clone(),
            attach_to_first_picture_ms: measured.clone(),
            link_round_trip_ms: measured,
            wake_enqueue_to_ack_ms: waiting(),
        },
    }
}

#[test]
fn a_report_validates_against_the_committed_schema() {
    assert_valid(&serde_json::to_value(report()).unwrap());
}

#[test]
fn the_schema_refuses_a_report_missing_a_measurement() {
    let json = serde_json::to_value(report()).unwrap();
    let without_back = match json {
        serde_json::Value::Object(top) => serde_json::Value::Object(
            top.into_iter()
                .map(|(key, value)| match (key.as_str(), value) {
                    ("measurements", serde_json::Value::Object(inner)) => (
                        key,
                        serde_json::Value::Object(
                            inner
                                .into_iter()
                                .filter(|(name, _)| name != "back_ms")
                                .collect(),
                        ),
                    ),
                    (_, value) => (key, value),
                })
                .collect(),
        ),
        other => other,
    };
    assert!(!schema().is_valid(&without_back));
}

#[test]
fn every_committed_baseline_validates() {
    let baselines = repo_root().join("bench/baseline");
    let files: Vec<PathBuf> = std::fs::read_dir(&baselines)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect()
        })
        .unwrap_or_default();
    files.iter().for_each(|path| {
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_valid(&json);
    });
}

#[test]
fn spread_is_the_range_of_the_run_medians() {
    let measured = Samples::of_runs(vec![vec![1.0, 2.0, 30.0], vec![4.0], vec![]]).measured("x");
    assert_eq!(
        measured,
        Measured::Measured {
            median: 3.0,
            min: 2.0,
            max: 4.0,
            spread: 2.0,
            per_run: vec![2.0, 4.0],
            samples: 4,
        }
    );
}

#[test]
fn no_samples_in_any_run_is_waiting_with_the_reason() {
    assert_eq!(
        Samples::of_runs(vec![vec![], vec![]]).measured("needs the desk"),
        Measured::Waiting {
            reason: "needs the desk".to_owned()
        }
    );
}

#[test]
fn the_reference_pattern_received_unchanged_is_lossless() {
    let found = against_reference(&canvas_of(SIZE, reference::pixels(SIZE))).unwrap();
    assert_eq!(found.mean_squared_error, 0.0);
    assert_eq!(found.psnr_db(), None);
    assert!((found.ssim - 1.0).abs() < 1e-12);
}

#[test]
fn a_scrolled_reference_is_matched_at_its_step() {
    let found = against_reference(&canvas_of(SIZE, reference::scrolled(SIZE, 5))).unwrap();
    assert_eq!(found.step, 5);
    assert_eq!(found.mean_squared_error, 0.0);
}

#[test]
fn a_softened_reference_scores_below_lossless() {
    let softened: Vec<u8> = reference::pixels(SIZE)
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[blue, green, red, _]| {
            let average = ((u16::from(*blue) + u16::from(*green) + u16::from(*red)) / 3) as u8;
            let toward = |channel: u8| ((u16::from(channel) + u16::from(average)) / 2) as u8;
            [toward(*blue), toward(*green), toward(*red), 255]
        })
        .collect();
    let found = against_reference(&canvas_of(SIZE, softened)).unwrap();
    assert!(found.mean_squared_error > 0.0);
    assert!(found.psnr_db().unwrap() > 20.0);
    assert!(found.ssim < 1.0);
}

#[test]
fn no_picture_at_all_has_no_sharpness() {
    assert_eq!(against_reference(&Canvas::default()), None);
}

#[test]
fn a_screen_without_the_reference_has_no_sharpness() {
    let grey = vec![128u8; SIZE.width as usize * SIZE.height as usize * 4];
    assert_eq!(against_reference(&canvas_of(SIZE, grey)), None);
}

proptest! {
    #[test]
    fn ssim_of_a_picture_with_itself_is_one(bytes in proptest::collection::vec(any::<u8>(), 16 * 16 * 4)) {
        let size = Size::new(16, 16);
        prop_assert!((sharpness::ssim(size, &bytes, &bytes) - 1.0).abs() < 1e-9);
        prop_assert_eq!(sharpness::mean_squared_error(&bytes, &bytes), 0.0);
    }

    #[test]
    fn the_median_lies_between_the_extremes(samples in proptest::collection::vec(-1e6f64..1e6, 1..50)) {
        let middle = median(&samples).unwrap();
        let low = samples.iter().copied().fold(f64::INFINITY, f64::min);
        let high = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        prop_assert!(low <= middle && middle <= high);
    }
}

#[test]
fn ps_cpu_time_parses_minutes_and_hours() {
    assert_eq!(parse_ps_time("0:01.50").unwrap().as_millis(), 1500);
    assert_eq!(parse_ps_time("1:02:03.00").unwrap().as_secs(), 3723);
    assert_eq!(parse_ps_time(""), None);
}

#[test]
fn ioreg_gpu_utilization_takes_the_busiest_device() {
    let ioreg = r#"| "PerformanceStatistics" = {"Device Utilization %"=12,"Renderer Utilization %"=10} "PerformanceStatistics" = {"Device Utilization %"=37}"#;
    assert_eq!(device_utilization(ioreg), Some(37.0));
    assert_eq!(device_utilization("nothing here"), None);
}

#[test]
fn a_process_is_given_as_label_and_pid() {
    assert_eq!(
        "hopd=42".parse::<Process>().unwrap(),
        Process {
            label: "hopd".to_owned(),
            pid: 42
        }
    );
    assert!("hopd".parse::<Process>().is_err());
}

#[test]
fn events_are_read_for_the_peer_and_after_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let metrics = dir.path().join("metrics.jsonl");
    std::fs::write(
        &metrics,
        [
            r#"{"at_millis":5,"mono_micros":1,"event":"view_shown","peer":"alpha","open_to_picture_micros":9000}"#,
            r#"{"at_millis":20,"mono_micros":2,"event":"view_shown","peer":"alpha","open_to_picture_micros":30000}"#,
            r#"{"at_millis":21,"mono_micros":3,"event":"view_shown","peer":"gamma","open_to_picture_micros":1}"#,
            r#"{"at_millis":22,"mono_micros":4,"event":"back_done","back_micros":4000,"returned":true}"#,
            r#"{"at_millis":23,"mono_micros":5,"event":"back_done","back_micros":1,"returned":false}"#,
            r#"{"at_millis":24,"mono_micros":6,"event":"round_trip","peer":"alpha","micros":500}"#,
            r#"{"at_millis":25,"mono_micros":7,"event":"view_rate","peer":"alpha","presented":300,"batches":300,"over_micros":5000000}"#,
            r#"{"at_millis":26,"mono_micros":8,"event":"wake_acked","peer":"alpha","id":"x","enqueue_to_ack_millis":7}"#,
            r#"{"at_millis":27,"mono_micros":9,"event":"link_up","peer":"alpha","kind":"lan","address":"a","handshake_micros":1,"outbound":"[]","inbound":"[]"}"#,
            "not json",
        ]
        .join("\n"),
    )
    .unwrap();
    let recorded = events::since(&metrics, 10, "alpha").unwrap();
    assert_eq!(recorded.view_shown_ms, vec![30.0]);
    assert_eq!(recorded.back_returned_ms, vec![4.0]);
    assert_eq!(recorded.back_not_returned, 1);
    assert_eq!(recorded.round_trip_ms, vec![0.5]);
    assert_eq!(recorded.view_rate_fps, vec![60.0]);
    assert_eq!(recorded.wake_ack_ms, vec![7.0]);
}
