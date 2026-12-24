use std::process::ExitCode;

use gopro_webcam_daemon::config::Config;
use gopro_webcam_daemon::daemon;
use tracing::error;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .init();

    let config = Config::from_env();
    if let Err(err) = daemon::run(config).await {
        error!(error = %err, "Fatal daemon error");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
