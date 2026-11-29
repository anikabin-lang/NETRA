//! `netra`: command-line interface for the NETRA backend.
//!
//! Only `health` exists today. Bulk URL analysis, batch file analysis,
//! assessment retrieval and JSON reports come in later phases.

mod client;

use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::client::{ApiClient, ApiToken, ClientError};

/// NETRA: financial scam prevention for MSMEs (command-line interface).
#[derive(Debug, Parser)]
#[command(name = "netra", version, about, long_about = None)]
struct Cli {
    /// Base URL of the NETRA backend API.
    #[arg(
        long,
        env = "NETRA_API_URL",
        default_value = "http://127.0.0.1:8080",
        global = true
    )]
    api_url: String,

    /// Personal API token (not yet issued by the backend).
    #[arg(long, env = "NETRA_API_TOKEN", hide_env_values = true, global = true)]
    api_token: Option<String>,

    /// Request timeout in seconds.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=600), global = true)]
    timeout_secs: u64,

    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text, global = true)]
    output: OutputFormat,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check backend liveness and readiness (GET /health/live, /health/ready).
    Health,
}

#[derive(Debug, Serialize, Deserialize)]
struct LiveBody {
    status: String,
    service: String,
    version: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReadyBody {
    status: String,
    checks: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct HealthReport {
    api_url: String,
    live: LiveBody,
    ready: ReadyBody,
    ready_ok: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let token = cli
        .api_token
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(ApiToken::new);

    let client = match ApiClient::new(&cli.api_url, token, Duration::from_secs(cli.timeout_secs)) {
        Ok(client) => client,
        Err(err) => return fail(&err),
    };

    let result = match cli.command {
        Command::Health => health(&client, cli.output).await,
    };
    match result {
        Ok(code) => code,
        Err(err) => fail(&err),
    }
}

fn fail(err: &ClientError) -> ExitCode {
    eprintln!("error: {err}");
    ExitCode::FAILURE
}

async fn health(client: &ApiClient, output: OutputFormat) -> Result<ExitCode, ClientError> {
    let live = client
        .get_json::<LiveBody>("health/live", &[StatusCode::OK])
        .await?;
    let ready = client
        .get_json::<ReadyBody>(
            "health/ready",
            &[StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE],
        )
        .await?;
    let ready_ok = ready.status == StatusCode::OK;

    let report = HealthReport {
        api_url: client.base_url().to_string(),
        live: live.body,
        ready: ready.body,
        ready_ok,
    };

    match output {
        OutputFormat::Json => match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(err) => eprintln!("error: could not encode report: {err}"),
        },
        OutputFormat::Text => {
            println!("API:      {}", report.api_url);
            println!(
                "Live:     {} ({} {})",
                report.live.status, report.live.service, report.live.version
            );
            println!("Ready:    {}", report.ready.status);
            println!("Checks:   {}", report.ready.checks);
        }
    }

    Ok(if ready_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_health_with_defaults() {
        let cli = Cli::try_parse_from(["netra", "health"]).unwrap();
        assert!(matches!(cli.command, Command::Health));
        assert_eq!(cli.output, OutputFormat::Text);
        assert_eq!(cli.timeout_secs, 30);
    }

    #[test]
    fn global_flags_work_after_subcommand() {
        let cli = Cli::try_parse_from([
            "netra",
            "health",
            "--api-url",
            "https://netra.example",
            "--output",
            "json",
        ])
        .unwrap();
        assert_eq!(cli.api_url, "https://netra.example");
        assert_eq!(cli.output, OutputFormat::Json);
    }

    #[test]
    fn rejects_out_of_range_timeout() {
        assert!(Cli::try_parse_from(["netra", "health", "--timeout-secs", "0"]).is_err());
    }
}
