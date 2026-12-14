#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::{Duration, Instant};

use hop::frames::client::{FrameClientError, attach_when_up};
use hop::frames::wire::{DaemonMessage, RoleRequest, VERSION, length_prefix};

fn welcome_one_client(path: &Path) {
    let listener = UnixListener::bind(path).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let mut prefix = [0u8; 4];
    stream.read_exact(&mut prefix).unwrap();
    let mut hello = vec![0u8; u32::from_le_bytes(prefix) as usize];
    stream.read_exact(&mut hello).unwrap();
    let welcome = DaemonMessage::Welcome {
        version: VERSION,
        tile_width: 128,
        tile_height: 64,
    }
    .encode();
    stream.write_all(&length_prefix(&welcome)).unwrap();
    stream.write_all(&welcome).unwrap();
    std::thread::sleep(Duration::from_millis(200));
}

#[test]
fn a_capture_source_waits_for_a_frame_socket_that_comes_up_late() {
    let state = tempfile::tempdir().unwrap();
    let path = state.path().join("frames.sock");
    let late = path.clone();
    let hopd = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        welcome_one_client(&late);
    });
    let attached = attach_when_up(&path, &RoleRequest::Capture, Duration::from_secs(10));
    assert!(attached.is_ok(), "{:?}", attached.err());
    hopd.join().unwrap();
}

#[test]
fn a_capture_source_gives_up_when_the_frame_socket_never_comes_up() {
    let state = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let attached = attach_when_up(
        &state.path().join("frames.sock"),
        &RoleRequest::Capture,
        Duration::from_millis(500),
    );
    assert!(matches!(attached, Err(FrameClientError::Io(_))));
    assert!(started.elapsed() < Duration::from_secs(3));
}
