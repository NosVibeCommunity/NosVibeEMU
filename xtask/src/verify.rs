//! `xtask verify`: every rung of the verification ladder (`AGENTS.md` §4): `check`, the scenarios twice in the
//! simulator, the scenarios live against a scratch dev server; then the evidence block, printed and written to
//! `target/evidence.md`. It fails when a rung fails or could not run, after writing the block.

use crate::buildtime::Measurements;
use crate::scenarios::{Outcome, Rung};
use std::path::Path;

/// Marks the commit line of an evidence block from a tree with uncommitted changes.
pub const DIRTY: &str = "(plus uncommitted changes)";
/// The branch the evidence block's spec line compares with.
const BASE: &str = "dev";
/// The build-time measurement the evidence block reports.
const MEASURED: &str = crate::buildtime::INCREMENTAL_SYSTEM;

/// The specs a range touches, for the evidence block.
fn touched_specs(root: &Path, range: &str) -> crate::Result<Vec<String>> {
    let names = crate::proc::git(root, &["diff", "--name-only", range, "--", "docs/spec/"])?;
    Ok(names.lines().map(str::to_owned).collect())
}

pub fn run(root: &Path) -> crate::Result<()> {
    let git = |args: &[&str]| crate::proc::git(root, args);
    // The state before and after the check: a commit or an edit made while it runs also makes the evidence dirty.
    let state =
        || -> crate::Result<(String, String)> { Ok((git(&["rev-parse", "HEAD"])?, git(&["status", "--porcelain"])?)) };
    let before = state()?;

    // Rung 1, then the scenario rungs: 2 (twice in the simulator) and 3 (live against a scratch dev server).
    let report = crate::check::run(root, None);
    let target = crate::metadata::Metadata::load(root)
        .map(|m| m.target_directory)
        .ok()
        .filter(|t| !t.as_os_str().is_empty())
        .unwrap_or_else(|| root.join("target"));
    let simulator = crate::scenarios::run(root, &target, Rung::Simulator);
    let live = crate::scenarios::run(root, &target, Rung::Live);

    let dirty = if before.1.is_empty() && state()? == before {
        String::new()
    } else {
        format!(" {DIRTY}")
    };
    let branch = Some(git(&["branch", "--show-current"])?)
        .filter(|b| !b.is_empty())
        .unwrap_or("detached".into());
    let check = format!(
        "{} ({}): {}",
        if report.passed() { "pass" } else { "fail" },
        crate::proc::secs(report.total),
        report.step_summary()
    );
    let range = format!("{BASE}...HEAD");
    let specs = match touched_specs(root, &range) {
        Ok(specs) if specs.is_empty() => "none touched (name the spec this implements)".to_owned(),
        Ok(specs) => specs.join(", "),
        Err(_) => format!("unknown: no `{BASE}` branch to compare with"),
    };
    let budget = crate::buildtime::load_budgets(root)?.get(MEASURED).copied();
    let measured = crate::buildtime::load_measurements(root);
    let build_time = build_time_line(&before.0, measured.as_ref(), budget);
    let block = format!(
        "### Evidence\n\
         - Commit: {sha}{dirty}   Branch: {branch}\n\
         - xtask check: {check}\n\
         - Scenarios, simulator: {simulator}\n\
         - Scenarios, live: {live}\n\
         - Spec: {specs}\n\
         - Build time: {build_time}\n\
         - Not verified: {unverified}\n",
        sha = before.0,
        simulator = simulator.evidence(),
        live = live.evidence(),
        unverified = not_verified(&simulator, &live),
    );
    println!("\n{block}");
    let path = root.join("target/evidence.md");
    std::fs::create_dir_all(root.join("target")).map_err(|e| e.to_string())?;
    std::fs::write(&path, &block).map_err(|e| format!("writing {}: {e}", path.display()))?;
    println!("verify: evidence block written to target/evidence.md");
    report.into_result()?;
    for (rung, outcome) in [(Rung::Simulator, &simulator), (Rung::Live, &live)] {
        if !outcome.passed() {
            return Err(format!("scenarios, {}: {}", rung.name(), outcome.evidence()));
        }
    }
    Ok(())
}

/// The "Not verified" line: the scenario rungs that did not pass; what only the owner's real client checks stays for
/// the author to add.
pub fn not_verified(simulator: &Outcome, live: &Outcome) -> String {
    let missing: Vec<String> = [("simulator", simulator), ("live", live)]
        .into_iter()
        .filter(|(_, outcome)| !outcome.passed())
        .map(|(name, outcome)| format!("scenarios, {name} ({})", outcome.evidence()))
        .collect();
    if missing.is_empty() {
        "nothing the ladder covers".to_owned()
    } else {
        missing.join("; ")
    }
}

/// The "Build time" line of the evidence block: the measurement only if it was taken at `head`.
pub fn build_time_line(head: &str, measured: Option<&Measurements>, budget: Option<f64>) -> String {
    let budget = budget.map_or("no budget".to_owned(), |b| format!("budget {b}s"));
    match measured {
        Some(m) if m.commit != head => format!(
            "not measured for this commit (target/buildtime.json is from {}): run `cargo xtask buildtime` ({budget})",
            m.commit
        ),
        Some(m) => match m.times.get(MEASURED) {
            Some(s) => format!("incremental {s:.1}s after a one-line change in a game system ({budget})"),
            None => format!("not measured: target/buildtime.json has no `{MEASURED}` ({budget})"),
        },
        None => format!("not measured here: run `cargo xtask buildtime` ({budget})"),
    }
}
