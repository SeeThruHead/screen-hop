#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    hop_linux::viewer::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("hop-viewer runs on Linux; the macOS viewer is the app in macos/");
    std::process::ExitCode::FAILURE
}
