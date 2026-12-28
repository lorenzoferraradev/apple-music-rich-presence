mod config;

use std::process::ExitCode;

use config::AppConfig;

fn main() -> ExitCode {
    println!("Apple Music Rich Presence v{}", env!("CARGO_PKG_VERSION"));

    match AppConfig::load() {
        Ok(cfg) => {
            println!("Configuration loaded successfully.");
            println!("Discord Application ID: {}", cfg.discord_app_id);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Configuration error: {err}");
            eprintln!("Copy `.env.example` to `.env` or set the `DISCORD_APP_ID` environment variable.");
            ExitCode::FAILURE
        }
    }
}
