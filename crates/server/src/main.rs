//! The server binary: `server run`, `server account create`, `server token issue`, `server control` (see
//! [`server::commands::USAGE`]).

use server::commands::{self, Command};
use server::logs::LogRing;
use std::process::ExitCode;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The system allocator with byte counters per thread role (plan §11; `memory`, `docs/spec/toolkit/budgets.md`): two
/// thread-local updates and two relaxed atomic additions per allocation, on paths that allocate rarely by design.
#[global_allocator]
static ALLOCATOR: telemetry::CountingAllocator = telemetry::CountingAllocator::new();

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
        Command::Run { config }
        | Command::CreateAccount { config, .. }
        | Command::IssueToken { config, .. }
        | Command::Control { config, .. } => config.clone(),
    };
    let config = match commands::load_config(&config_path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if let Command::Control { command, arguments, .. } = &command {
        // A client of the running server: no runtime, no log.
        return match commands::control_command(&config, command.as_deref(), arguments.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    // The log's recent lines are kept for `wait.log` too.
    let logs = LogRing::new();
    let printed = tracing_subscriber::fmt::layer()
        .with_target(false)
        // Standard output is for what a command prints (the launcher code); logs go to standard error.
        .with_writer(std::io::stderr);
    if tracing_subscriber::registry()
        .with(LevelFilter::from_level(config.log_level()))
        .with(printed)
        .with(logs.layer())
        .try_init()
        .is_err()
    {
        eprintln!("logging was already set up");
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.server.workers)
        .thread_name("net")
        .on_thread_start(|| telemetry::set_thread_role(telemetry::ThreadRole::Network))
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("starting the runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    // `Some` deadline after a stop of the server: the one the stop worked to.
    let outcome = runtime.block_on(async {
        match &command {
            Command::Run { .. } => {
                let config_dir = config_path.parent().unwrap_or_else(|| std::path::Path::new("."));
                commands::run(&config, config_dir, logs).await.map(Some)
            }
            Command::CreateAccount { name, role, .. } => {
                commands::create_account(&config, name, *role).await.map(|()| None)
            }
            Command::IssueToken { name, .. } => commands::issue_token(&config, name).await.map(|()| None),
            Command::Help | Command::Control { .. } => Ok(None),
        }
    });
    // Dropping the runtime would wait for whatever still runs on its blocking pool (a password hash of a connection
    // the stop cancelled) without bound: the teardown gets what is left of the stop's deadline, or the shutdown time
    // when the command did not stop a server.
    let teardown = match &outcome {
        Ok(Some(deadline)) => deadline.saturating_duration_since(std::time::Instant::now()),
        _ => config.shutdown_grace(),
    };
    runtime.shutdown_timeout(teardown);
    match outcome {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "failed");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
