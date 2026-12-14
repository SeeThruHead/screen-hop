#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    hop_linux::pattern::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("hop-pattern runs on Linux");
    std::process::ExitCode::FAILURE
}
