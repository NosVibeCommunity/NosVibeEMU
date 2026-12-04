//! The ladder's scenario rungs (`AGENTS.md` §4, `docs/spec/toolkit/scenarios.md` §6): rung 2 runs every scenario of
//! `scenarios/` twice in the simulator against its golden transcript, rung 3 runs them once live against a scratch
//! dev server the runner starts. Both run the `scenario` binary, which writes a report this module reads.

use std::path::{Path, PathBuf};

/// A scenario rung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rung {
    /// Rung 2: twice in the simulator.
    Simulator,
    /// Rung 3: once live.
    Live,
}

impl Rung {
    /// Its name in the runner's report and the report's file.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Simulator => "simulator",
            Self::Live => "live",
        }
    }
}

/// What a rung gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The scenarios ran: those that passed and those that failed, by name.
    Ran { passed: Vec<String>, failed: Vec<String> },
    /// They could not run; why.
    NotRun(String),
}

impl Outcome {
    /// Whether every scenario ran and passed (and there was at least one).
    pub fn passed(&self) -> bool {
        matches!(self, Self::Ran { passed, failed } if failed.is_empty() && !passed.is_empty())
    }

    /// Its line in the evidence block: `5/5 (a, b)`, `3/5 (failed: c, d)`, `not run: <why>`.
    pub fn evidence(&self) -> String {
        match self {
            Self::NotRun(why) => format!("not run: {why}"),
            Self::Ran { passed, failed } => {
                let total = passed.len() + failed.len();
                if total == 0 {
                    "0/0 (none found)".to_owned()
                } else if failed.is_empty() {
                    format!("{}/{total} ({})", passed.len(), passed.join(", "))
                } else {
                    format!("{}/{total} (failed: {})", passed.len(), failed.join(", "))
                }
            }
        }
    }
}

/// Reads the runner's report: `mode <rung>`, then `pass <name>`, `fail <name> <why>` or `error <why>` lines.
pub fn parse_report(text: &str) -> Outcome {
    let (mut passed, mut failed) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "pass" => passed.push(rest.to_owned()),
            "fail" => failed.push(rest.split(' ').next().unwrap_or(rest).to_owned()),
            "error" => return Outcome::NotRun(rest.to_owned()),
            _ => {}
        }
    }
    Outcome::Ran { passed, failed }
}

/// Runs a rung with the `scenario` binary (built here; rung 3 builds the `server` binary too).
pub fn run(root: &Path, target: &Path, rung: Rung) -> Outcome {
    let report = target.join(format!("scenarios-{}.txt", rung.name()));
    let _ = std::fs::remove_file(&report);
    let mut args: Vec<String> = ["run", "-q", "-p", "scenario", "--", "run", "--report"]
        .map(str::to_owned)
        .into();
    args.push(report.display().to_string());
    if rung == Rung::Live {
        let built = crate::proc::status(crate::proc::cargo(root).args(["build", "-q", "-p", "server"]));
        if let Err(error) = built {
            return Outcome::NotRun(format!("building the server: {error}"));
        }
        let server: PathBuf = target.join("debug/server");
        args.extend(["--scratch".to_owned(), server.display().to_string()]);
    }
    args.push("scenarios".to_owned());
    println!(
        "verify: rung {} ({} scenarios)",
        if rung == Rung::Simulator { 2 } else { 3 },
        rung.name()
    );
    // The exit status says less than the report: a failure is in it, and a run that could not start writes `error`.
    let _ = crate::proc::status(crate::proc::cargo(root).args(&args));
    match std::fs::read_to_string(&report) {
        Ok(text) => parse_report(&text),
        Err(_) => Outcome::NotRun("the scenario runner wrote no report (it did not build or start)".to_owned()),
    }
}
