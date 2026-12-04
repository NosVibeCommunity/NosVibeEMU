//! `xtask mem [--sim]` and `xtask bench`: the runtime budgets of plan §11 (`docs/spec/toolkit/budgets.md`).
//!
//! The measurements are tests (they check their own budgets, so the ones that run on every pull request gate through
//! `xtask check`'s `nextest`); these commands run them, with `NOSVIBE_MEASUREMENTS` naming a folder under
//! `target/budgets/` where each test writes its numbers, then print every number beside its budget from the `runtime`
//! section of `xtask/budgets.json`.
//!
//! - `mem --sim`: the deterministic ones, in the simulator (allocations on the hot paths, the size estimators, maps
//!   idling out); a debug build, seconds.
//! - `mem`: those, then the live ones against the `server` binary, optimised: start time, idle server, each extra
//!   channel, idle in-world session (100 bots). Needs PostgreSQL (`persistence::scratch`).
//! - `bench`: optimised: the time of one packet through the shard, and the shard step p99 with 100 bots acting twice
//!   a second. Needs PostgreSQL.

use std::path::{Path, PathBuf};

/// The measurements of each run, with the test filter that makes them.
struct Run {
    /// A short name, also the folder under `target/budgets/`.
    name: &'static str,
    /// The `cargo nextest run` arguments after `run`.
    args: &'static [&'static str],
    /// The measurements it must report (each has a budget).
    budgeted: &'static [&'static str],
}

const SIM: Run = Run {
    name: "sim",
    args: &["-p", "testkit", "-E", "test(/^cases::budgets::/)"],
    budgeted: &[
        "inbound_packet_allocations",
        "mv_broadcast_allocations",
        "player_entity_bytes",
        "map_instance_bytes",
        "cold_map_bytes",
        "idle_out_residue_bytes",
    ],
};

const LIVE_MEMORY: Run = Run {
    name: "live-memory",
    args: &[
        "--release",
        "-p",
        "server",
        "--run-ignored",
        "only",
        "--test-threads",
        "1",
        "-E",
        "test(=cases::budgets::memory)",
    ],
    budgeted: &[
        "start_ms",
        "idle_server_rss_bytes",
        "extra_channel_rss_bytes",
        "idle_session_bytes",
    ],
};

const DISPATCH: Run = Run {
    name: "dispatch",
    args: &[
        "--release",
        "-p",
        "testkit",
        "--run-ignored",
        "only",
        "-E",
        "test(=cases::budgets::bench_packet_dispatch)",
    ],
    budgeted: &["packet_dispatch_ns"],
};

const STEP: Run = Run {
    name: "step",
    args: &[
        "--release",
        "-p",
        "server",
        "--run-ignored",
        "only",
        "--test-threads",
        "1",
        "-E",
        "test(=cases::budgets::step)",
    ],
    budgeted: &["step_p99_ns"],
};

/// `xtask mem [--sim]`.
pub fn mem(root: &Path, sim_only: bool) -> crate::Result<()> {
    if sim_only {
        run_all(root, &[SIM])
    } else {
        run_all(root, &[SIM, LIVE_MEMORY])
    }
}

/// `xtask bench`.
pub fn bench(root: &Path) -> crate::Result<()> {
    run_all(root, &[DISPATCH, STEP])
}

fn run_all(root: &Path, runs: &[Run]) -> crate::Result<()> {
    crate::slot::ensure()?;
    let budgets = crate::buildtime::load_section(root, "runtime")?;
    let mut failures = Vec::new();
    for run in runs {
        let dir = folder(root, run.name);
        let _ = std::fs::remove_dir_all(&dir);
        let mut command = crate::proc::cargo(root);
        command
            .args(["nextest", "run", "--no-tests=fail"])
            .args(run.args)
            .env(MEASUREMENTS_ENV, &dir);
        println!("{}: {}", run.name, run.args.join(" "));
        if let Err(error) = crate::proc::status(&mut command) {
            failures.push(format!("{}: {error}", run.name));
        }
        let measured = read_measurements(&dir);
        print!("{}", table(&measured, &budgets));
        failures.extend(
            missing(run.budgeted, &measured)
                .into_iter()
                .map(|name| format!("{name}: not measured")),
        );
        failures.extend(over_budget(&measured, &budgets));
    }
    if failures.is_empty() {
        println!("budgets: pass");
        Ok(())
    } else {
        failures.iter().for_each(|failure| println!("budgets: {failure}"));
        Err(format!(
            "{} budget checks failed (xtask/budgets.json, `runtime`)",
            failures.len()
        ))
    }
}

/// The variable the measuring tests read (`testkit::budgets::MEASUREMENTS_ENV`).
pub const MEASUREMENTS_ENV: &str = "NOSVIBE_MEASUREMENTS";

/// The measurements in `dir`: each file's name and number, by name; unreadable files are left out.
pub fn read_measurements(dir: &Path) -> Vec<(String, f64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut measured: Vec<(String, f64)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let value = std::fs::read_to_string(entry.path()).ok()?.trim().parse().ok()?;
            Some((name, value))
        })
        .collect();
    measured.sort_by(|a, b| a.0.cmp(&b.0));
    measured
}

/// One line per measurement: its number, its budget (or "reported only"), and whether it passes.
pub fn table(measured: &[(String, f64)], budgets: &crate::buildtime::Times) -> String {
    measured
        .iter()
        .map(|(name, value)| match budgets.get(name) {
            Some(budget) => format!(
                "  {name:<30} {value:>14}  budget {budget:>14}  {}\n",
                if value <= budget { "ok" } else { "OVER" }
            ),
            None => format!("  {name:<30} {value:>14}  (reported only)\n"),
        })
        .collect()
}

/// The names of `expected` with no measurement.
pub fn missing<'a>(expected: &[&'a str], measured: &[(String, f64)]) -> Vec<&'a str> {
    expected
        .iter()
        .copied()
        .filter(|name| !measured.iter().any(|(measured, _)| measured == name))
        .collect()
}

/// One line per measurement above its budget.
pub fn over_budget(measured: &[(String, f64)], budgets: &crate::buildtime::Times) -> Vec<String> {
    measured
        .iter()
        .filter_map(|(name, value)| {
            let budget = budgets.get(name)?;
            (value > budget).then(|| format!("{name}: {value} exceeds its budget of {budget}"))
        })
        .collect()
}

/// `target/budgets/<run>`, for the report of a run.
pub fn folder(root: &Path, run: &str) -> PathBuf {
    root.join("target/budgets").join(run)
}
