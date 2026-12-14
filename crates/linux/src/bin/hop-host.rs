#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    hop_linux::host::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("hop-host runs on Linux; the macOS host is the app in macos/");
    std::process::ExitCode::FAILURE
}
