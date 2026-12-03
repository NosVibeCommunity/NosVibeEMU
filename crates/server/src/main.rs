//! The server binary: `server run`, `server account create`, `server token issue` (see [`server::commands::USAGE`]).

use server::commands::{self, Command};
use std::process::ExitCode;

fn main() -> ExitCode {
    let command = match commands::parse_args(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let config_path = match &command {
        Command::Help => {
            println!("{}", commands::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Run { config } | Command::CreateAccount { config, .. } | Command::IssueToken { config, .. } => {
            config.clone()
        }
    };
    let config = match commands::load_config(&config_path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if tracing_subscriber::fmt()
        .with_max_level(config.log_level())
        .with_target(false)
        // Standard output is for what a command prints (the launcher code); logs go to standard error.
        .with_writer(std::io::stderr)
        .try_init()
        .is_err()
    {
        eprintln!("logging was already set up");
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.server.workers)
        .thread_name("net")
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("starting the runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = runtime.block_on(async {
        match &command {
            Command::Run { .. } => commands::run(&config).await,
            Command::CreateAccount { name, role, .. } => commands::create_account(&config, name, *role).await,
            Command::IssueToken { name, .. } => commands::issue_token(&config, name).await,
            Command::Help => Ok(()),
        }
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "failed");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
