#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    hop_linux::idle::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("hop-idle runs on Linux");
    std::process::ExitCode::FAILURE
}
