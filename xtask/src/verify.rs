//! `xtask verify`: every rung of the verification ladder that exists (`AGENTS.md` §4), then the evidence block,
//! printed and written to `target/evidence.md`.

use crate::buildtime::Measurements;
use std::path::Path;

/// Marks the commit line of an evidence block from a tree with uncommitted changes; `council prepare` refuses it.
pub const DIRTY: &str = "(plus uncommitted changes)";
/// The build-time measurement the evidence block reports.
const MEASURED: &str = crate::buildtime::INCREMENTAL_SYSTEM;

pub fn run(root: &Path) -> crate::Result<()> {
    let git = |args: &[&str]| crate::proc::git(root, args);
    // The state before and after the check: a commit or an edit made while it runs also makes the evidence dirty.
    let state =
        || -> crate::Result<(String, String)> { Ok((git(&["rev-parse", "HEAD"])?, git(&["status", "--porcelain"])?)) };
    let before = state()?;

    // Rung 1. Rungs 2 and 3 (scenarios in simulator and live mode) arrive with the test kit in Phase 2.
    let report = crate::check::run(root, None);
    println!("verify: rungs 2-3 (scenarios, simulator and live) do not exist yet; they arrive in Phase 2");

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
    let range = format!("{}...HEAD", crate::council::BASE);
    let specs = match crate::council::touched_specs(root, &range) {
        Ok(specs) if specs.is_empty() => "none touched (name the spec or plan task this implements)".to_owned(),
        Ok(specs) => specs.join(", "),
        Err(_) => format!("unknown: no `{}` branch to compare with", crate::council::BASE),
    };
    let budget = crate::buildtime::load_budgets(root)?.get(MEASURED).copied();
    let measured = crate::buildtime::load_measurements(root);
    let build_time = build_time_line(&before.0, measured.as_ref(), budget);
    let block = format!(
        "### Evidence\n\
         - Commit: {sha}{dirty}   Branch: {branch}\n\
         - xtask check: {check}\n\
         - Scenarios, simulator: 0/0 (none yet: the simulator arrives in Phase 2)\n\
         - Scenarios, live: not run: live scenarios arrive in Phase 2\n\
         - Spec: {specs}\n\
         - Build time: {build_time}\n\
         - Not verified: scenario rungs (they do not exist yet)\n",
        sha = before.0,
    );
    println!("\n{block}");
    let path = root.join("target/evidence.md");
    std::fs::create_dir_all(root.join("target")).map_err(|e| e.to_string())?;
    std::fs::write(&path, &block).map_err(|e| format!("writing {}: {e}", path.display()))?;
    println!("verify: evidence block written to target/evidence.md");
    report.into_result()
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
