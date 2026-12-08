//! `xtask check`: the first rung of the verification ladder (`AGENTS.md` §4). Stops at the first failing step.

use crate::affected::Scope;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Outcome {
    Pass,
    Fail(String),
    Skipped(&'static str),
}

#[derive(Debug)]
pub struct Step {
    pub name: &'static str,
    pub duration: Duration,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub struct Report {
    pub steps: Vec<Step>,
    pub total: Duration,
}

impl Report {
    pub fn passed(&self) -> bool {
        !self.steps.iter().any(|s| matches!(s.outcome, Outcome::Fail(_)))
    }

    /// `fmt 0.3s, clippy 12.0s, ...` for the evidence block.
    pub fn step_summary(&self) -> String {
        let parts: Vec<String> = self
            .steps
            .iter()
            .map(|s| match &s.outcome {
                Outcome::Pass => format!("{} {}", s.name, crate::proc::secs(s.duration)),
                Outcome::Fail(_) => format!("{} FAILED {}", s.name, crate::proc::secs(s.duration)),
                Outcome::Skipped(why) => format!("{} skipped ({why})", s.name),
            })
            .collect();
        parts.join(", ")
    }

    pub fn into_result(self) -> crate::Result<()> {
        match self.steps.into_iter().find_map(|s| {
            if let Outcome::Fail(e) = s.outcome {
                Some(e)
            } else {
                None
            }
        }) {
            None => Ok(()),
            Some(error) => Err(format!("check failed: {error}")),
        }
    }
}

/// Runs every step on the whole workspace (`scope` = `None`), or clippy and the tests on `scope` only.
pub fn run(root: &Path, scope: Option<&Scope>) -> Report {
    let start = Instant::now();
    let mut steps = Vec::new();
    if let Err(e) = crate::slot::ensure() {
        steps.push(Step {
            name: "build slot",
            duration: start.elapsed(),
            outcome: Outcome::Fail(e),
        });
        return Report {
            steps,
            total: start.elapsed(),
        };
    }
    let slot = crate::slot::held().map_or("held by the parent process".to_owned(), |i| i.to_string());
    println!("check: build slot {slot}, CARGO_BUILD_JOBS={}", crate::slot::jobs());

    let selection = selection(scope);
    match &selection {
        Some(args) => println!("check: clippy and nextest with `{}`", args.join(" ")),
        None => println!("check: clippy and nextest skipped: no affected crates"),
    }
    let cargo = |args: &[&str]| -> crate::Result<()> {
        let mut command = crate::proc::cargo(root);
        crate::proc::status(command.args(args))
    };
    let mut clippy = vec!["clippy"];
    clippy.extend(selection.iter().flatten().map(String::as_str));
    clippy.extend(["--all-targets", "--", "-D", "warnings"]);
    let mut nextest = vec!["nextest", "run", "--no-tests=pass"];
    nextest.extend(selection.iter().flatten().map(String::as_str));

    type Action<'a> = Box<dyn Fn() -> crate::Result<()> + 'a>;
    // The damage lab on the recorded evidence (phase 5 D92): a `game` observation the formula does not explain fails.
    let lab = ["run", "--quiet", "-p", "damage-lab", "--", "check", "--quiet"];
    // The game data (docs/spec/content/import.md §0): every generated file of data/ is what `importer build` writes
    // from data/client/ and data/importer/ (about 3 s in a debug build).
    let data = root.join("data");
    let data = data.to_string_lossy();
    let game_data = ["run", "--quiet", "-p", "importer", "--", "build", "--check", &data];
    let plan: [(&'static str, bool, Action); 8] = [
        ("fmt", true, Box::new(|| cargo(&["fmt", "--all", "--check"]))),
        ("clippy", selection.is_some(), Box::new(|| cargo(&clippy))),
        ("deps-check", true, Box::new(|| crate::deps_check::run(root))),
        ("deny", true, Box::new(|| cargo(&["deny", "check"]))),
        ("hakari", true, Box::new(|| cargo(&["hakari", "verify"]))),
        ("nextest", selection.is_some(), Box::new(|| cargo(&nextest))),
        ("damage-lab", true, Box::new(|| cargo(&lab))),
        ("game-data", true, Box::new(|| cargo(&game_data))),
    ];
    for (name, wanted, action) in plan {
        let step_start = Instant::now();
        let outcome = if !wanted {
            Outcome::Skipped("no affected crates")
        } else {
            match action() {
                Ok(()) => Outcome::Pass,
                Err(e) => Outcome::Fail(format!("{name}: {e}")),
            }
        };
        let step = Step {
            name,
            duration: step_start.elapsed(),
            outcome,
        };
        println!("check: {:<10} {}", step.name, describe(&step));
        let failed = matches!(step.outcome, Outcome::Fail(_));
        steps.push(step);
        if failed {
            break;
        }
    }
    let report = Report {
        steps,
        total: start.elapsed(),
    };
    let verdict = if report.passed() { "pass" } else { "FAIL" };
    println!("check: {verdict} ({})", crate::proc::secs(report.total));
    report
}

/// The package arguments for clippy and nextest: `None` when nothing is affected.
fn selection(scope: Option<&Scope>) -> Option<Vec<String>> {
    match scope {
        None | Some(Scope::Workspace) => Some(vec!["--workspace".to_owned()]),
        Some(Scope::Packages(names)) if names.is_empty() => None,
        Some(Scope::Packages(names)) => Some(names.iter().flat_map(|n| ["-p".to_owned(), n.clone()]).collect()),
    }
}

fn describe(step: &Step) -> String {
    match &step.outcome {
        Outcome::Pass => format!("ok      ({})", crate::proc::secs(step.duration)),
        Outcome::Fail(_) => format!("FAILED  ({})", crate::proc::secs(step.duration)),
        Outcome::Skipped(why) => format!("skipped ({why})"),
    }
}
