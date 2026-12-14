use clap::Parser;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match hop::cli::run(hop::cli::Cli::parse()).await {
        Ok(code) => std::process::ExitCode::from(code),
        Err(error) => {
            eprintln!("hop: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
