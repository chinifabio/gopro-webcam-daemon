use std::process::ExitCode;

use gopro_webcam_daemon::config::Config;
use gopro_webcam_daemon::daemon;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .init();

    let (config, config_path) = match Config::load() {
        Ok(result) => result,
        Err(err) => {
            error!(error = %err, "Failed to load configuration");
            return ExitCode::FAILURE;
        }
    };

    match config_path {
        Some(path) => info!(config = %path.display(), "Loaded configuration file"),
        None => info!("No config file found; using built-in defaults"),
    }

    if let Err(err) = daemon::run(config).await {
        error!(error = %err, "Fatal daemon error");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
