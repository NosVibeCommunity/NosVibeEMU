//! `scenario`: runs Luau scenarios (`docs/spec/toolkit/scenarios.md`).
//!
//! ```text
//! scenario run [<scripts or folders>...] [--bless] [--report <file>] [--content <folder>]
//! scenario run [<scripts or folders>...] --live <login addr> --mcp <addr>      (token in NOSVIBE_CONTROL_TOKEN)
//! scenario run [<scripts or folders>...] --scratch <server binary>
//! scenario api [--check]
//! ```
//!
//! `run` without a server runs each scenario twice in the simulator and checks the transcripts against each other
//! and against the golden files (`--bless` rewrites those). `--live` runs each once against a running dev server;
//! `--scratch` starts a scratch dev server for that (the live rung of `xtask verify`). Scripts default to
//! `scenarios/`. `api` writes `scenarios/api.d.luau` and `docs/spec/toolkit/scenario-api.md` from the API's
//! registration table; `--check` only says whether they are current.
//!
//! Exit status: 0 when every scenario passed, 1 when one failed, 2 when they could not run.

use scenario::backend::Mode;
use scenario::backend::live::LiveServer;
use scenario::runner::{self, Golden, Outcome, Suite};
use scenario::scratch::{ScratchServer, TOKEN_VAR};
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "usage: scenario run [<scripts or folders>...] [--bless] [--report <file>] [--content <folder>] \
                     [--live <login addr> --mcp <addr> | --scratch <server binary>]\n       \
                     scenario api [--check]";

/// Where a run's scenarios go.
enum Target {
    Simulator,
    Live { login: SocketAddr, mcp: SocketAddr },
    Scratch(PathBuf),
}

struct RunArgs {
    paths: Vec<PathBuf>,
    golden: Golden,
    report: Option<PathBuf>,
    content: Option<PathBuf>,
    target: Target,
}

fn parse_run(args: impl Iterator<Item = String>) -> Result<RunArgs, String> {
    let mut args = args.peekable();
    let (mut paths, mut report, mut content, mut live, mut mcp, mut scratch) = (vec![], None, None, None, None, None);
    let mut golden = Golden::Check;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--bless" => golden = Golden::Bless,
            "--report" => report = Some(PathBuf::from(value()?)),
            "--content" => content = Some(PathBuf::from(value()?)),
            "--live" => live = Some(value()?.parse().map_err(|e| format!("--live: {e}"))?),
            "--mcp" => mcp = Some(value()?.parse().map_err(|e| format!("--mcp: {e}"))?),
            "--scratch" => scratch = Some(PathBuf::from(value()?)),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            path => paths.push(PathBuf::from(path)),
        }
    }
    let target = match (live, mcp, scratch) {
        (None, None, None) => Target::Simulator,
        (Some(login), Some(mcp), None) => Target::Live { login, mcp },
        (None, None, Some(binary)) => Target::Scratch(binary),
        _ => return Err("--live needs --mcp, and neither goes with --scratch".into()),
    };
    if golden == Golden::Bless && !matches!(target, Target::Simulator) {
        return Err("--bless writes the simulator's transcripts: it does not go with a live run".into());
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("scenarios"));
    }
    Ok(RunArgs {
        paths,
        golden,
        report,
        content,
        target,
    })
}

/// The results of a run, printed and written to the report.
struct Results {
    mode: Mode,
    lines: String,
    passed: usize,
    total: usize,
}

impl Results {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            lines: format!("mode {}\n", mode.name()),
            passed: 0,
            total: 0,
        }
    }

    fn add(&mut self, name: &str, outcome: &Outcome) {
        self.total += 1;
        match outcome {
            Outcome::Pass => {
                self.passed += 1;
                println!("pass  {} {name}", self.mode.name());
                let _ = writeln!(self.lines, "pass {name}");
            }
            Outcome::Fail(why) => {
                println!(
                    "FAIL  {} {name}\n      {}",
                    self.mode.name(),
                    why.replace('\n', "\n      ")
                );
                let first = why.lines().next().unwrap_or("");
                let _ = writeln!(self.lines, "fail {name} {first}");
            }
        }
    }
}

/// Writes the report (when asked) and says how it went.
fn finish(results: &Results, report: Option<&Path>, error: Option<&str>) -> ExitCode {
    let mut lines = results.lines.clone();
    if let Some(error) = error {
        let _ = writeln!(lines, "error {}", error.lines().next().unwrap_or(""));
        eprintln!("scenario: {} rung not run: {error}", results.mode.name());
    } else {
        println!(
            "scenario: {}: {}/{} passed",
            results.mode.name(),
            results.passed,
            results.total
        );
    }
    if let Some(path) = report
        && let Err(e) = std::fs::write(path, lines)
    {
        eprintln!("scenario: writing {}: {e}", path.display());
        return ExitCode::from(2);
    }
    match (error, results.passed == results.total) {
        (Some(_), _) => ExitCode::from(2),
        (None, true) => ExitCode::SUCCESS,
        (None, false) => ExitCode::FAILURE,
    }
}

fn run(args: RunArgs) -> ExitCode {
    let mode = match args.target {
        Target::Simulator => Mode::Simulator,
        _ => Mode::Live,
    };
    let mut results = Results::new(mode);
    let report = args.report.as_deref();
    let suite = match runner::discover(&args.paths) {
        Ok(suite) => suite,
        Err(error) => return finish(&results, report, Some(&error)),
    };
    let content_dir = args
        .content
        .clone()
        .unwrap_or_else(|| suite.root.join("../synthetic-content"));
    match args.target {
        Target::Simulator => {
            let content = match content::load(&content_dir) {
                Ok(content) => Arc::new(content),
                Err(e) => return finish(&results, report, Some(&format!("{}: {e}", content_dir.display()))),
            };
            for scenario in &suite.scenarios {
                let outcome = runner::run_simulated(&suite, scenario, &content, args.golden);
                results.add(&scenario.name, &outcome);
            }
            finish(&results, report, None)
        }
        Target::Live { login, mcp } => {
            let token = std::env::var(TOKEN_VAR)
                .map_err(|_| format!("{TOKEN_VAR} holds MCP's token"))
                .and_then(|text| control::http::Token::new(&text).map_err(|_| format!("{TOKEN_VAR} is not a token")));
            match token {
                Ok(token) => live(&suite, login, mcp, token, &mut results, report),
                Err(error) => finish(&results, report, Some(&error)),
            }
        }
        Target::Scratch(binary) => {
            let content_dir = content_dir.canonicalize().unwrap_or(content_dir);
            let server = match ScratchServer::start(&binary, &content_dir) {
                Ok(server) => server,
                Err(error) => return finish(&results, report, Some(&error)),
            };
            let (login, mcp, token) = (server.login, server.mcp, server.token.clone());
            let code = live(&suite, login, mcp, token, &mut results, report);
            let failed = results.passed != results.total;
            if failed {
                eprintln!("scenario: the scratch server's last log lines:\n{}", server.last_log());
            }
            if !server.stop() {
                eprintln!("scenario: the scratch server did not stop cleanly");
                return ExitCode::FAILURE;
            }
            code
        }
    }
}

fn live(
    suite: &Suite,
    login: SocketAddr,
    mcp: SocketAddr,
    token: control::http::Token,
    results: &mut Results,
    report: Option<&Path>,
) -> ExitCode {
    let server = match LiveServer::connect(login, mcp, token) {
        Ok(server) => Arc::new(server),
        Err(error) => return finish(results, report, Some(&error.to_string())),
    };
    for scenario in &suite.scenarios {
        let outcome = runner::run_live(suite, scenario, &server);
        results.add(&scenario.name, &outcome);
    }
    if let Err(error) = server.release() {
        eprintln!("scenario: letting the server's clock run again: {error}");
    }
    finish(results, report, None)
}

fn api(check: bool) -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if check {
        let stale = scenario::docs::stale(&root);
        if stale.is_empty() {
            println!("scenario: the API's files are current");
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "scenario: not current: {} (run `cargo run -p scenario -- api`)",
            stale.join(", ")
        );
        return ExitCode::FAILURE;
    }
    match scenario::docs::write(&root) {
        Ok(()) => {
            println!(
                "scenario: wrote {} and {}",
                scenario::docs::DEFINITIONS,
                scenario::docs::DOCUMENT
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("scenario: {e}");
            ExitCode::from(2)
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("run") => match parse_run(args) {
            Ok(run_args) => run(run_args),
            Err(error) => {
                eprintln!("scenario: {error}\n{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("api") => match args.next().as_deref() {
            None => api(false),
            Some("--check") => api(true),
            Some(_) => {
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
