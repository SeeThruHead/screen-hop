use clap::Parser;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match hop::cli::run(hop::cli::Cli::parse()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hop: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
