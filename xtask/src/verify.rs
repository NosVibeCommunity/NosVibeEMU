//! `xtask verify`: every rung of the verification ladder that exists (`AGENTS.md` §4), then the evidence block,
//! printed and written to `target/evidence.md`.

use std::path::Path;

/// Marks the commit line of an evidence block from a tree with uncommitted changes; `council prepare` refuses it.
pub const DIRTY: &str = "(plus uncommitted changes)";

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
    let budget = crate::buildtime::load_budgets(root)?.get("incremental_canary").copied();
    let measured = crate::buildtime::load_measurements(root).and_then(|m| m.get("incremental_canary").copied());
    let build_time = match (measured, budget) {
        (Some(s), Some(b)) => format!("incremental {s:.1}s after a one-line change in systems/canary (budget {b}s)"),
        (None, b) => format!("not measured here: run `cargo xtask buildtime` (budget {b:?}s)"),
        (Some(s), None) => format!("incremental {s:.1}s after a one-line change in systems/canary (no budget)"),
    };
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
