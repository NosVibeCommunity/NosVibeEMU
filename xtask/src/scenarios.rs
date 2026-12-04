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

/// Reads the runner's report: `mode <rung>`, then `pass <name>`, `fail <name> <why>` or `error <why>` lines. An
/// `error` line (they could not run, or the run's teardown failed after its scenarios) makes the rung not run, naming
/// how many had passed before it.
pub fn parse_report(text: &str) -> Outcome {
    let (mut passed, mut failed, mut error) = (Vec::new(), Vec::new(), None);
    for line in text.lines() {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "pass" => passed.push(rest.to_owned()),
            "fail" => failed.push(rest.split(' ').next().unwrap_or(rest).to_owned()),
            "error" => error = error.or_else(|| Some(rest.to_owned())),
            _ => {}
        }
    }
    match error {
        Some(why) if passed.is_empty() && failed.is_empty() => Outcome::NotRun(why),
        Some(why) => Outcome::NotRun(format!(
            "{why} (after {} of {} scenarios passed)",
            passed.len(),
            passed.len() + failed.len()
        )),
        None => Outcome::Ran { passed, failed },
    }
}

/// A rung's outcome from its report and the runner's exit status: a run whose report passes but whose runner failed
/// (it exits 0 only when every scenario passed and the run ended cleanly) did not pass.
pub fn outcome(report: Option<&str>, exit: Result<(), String>) -> Outcome {
    let Some(text) = report else {
        return Outcome::NotRun("the scenario runner wrote no report (it did not build or start)".to_owned());
    };
    let outcome = parse_report(text);
    match exit {
        Err(why) if outcome.passed() => Outcome::NotRun(format!(
            "the runner failed although its report lists only passes: {why}"
        )),
        _ => outcome,
    }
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
    // Both must pass: the report (which names the scenarios and why one failed or the run could not run or end), and
    // the exit status (0 only when every scenario passed and the run ended cleanly).
    let exit = crate::proc::status(crate::proc::cargo(root).args(&args));
    outcome(std::fs::read_to_string(&report).ok().as_deref(), exit)
}
