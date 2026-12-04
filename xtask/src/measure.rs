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
//!   channel, idle in-world session (100 bots), and with [`FULL_CONTENT_ENV`] set the full content's start time and
//!   idle server. Needs PostgreSQL (`persistence::scratch`).
//! - `bench`: optimised: the time of one packet through the shard, the shard step p99 with 100 bots acting twice a
//!   second (needs PostgreSQL), and the instruction count of the same packet under callgrind (the `benches/`
//!   workspace; needs valgrind and `iai-callgrind-runner` 0.16.2).
//!
//! Each command ends with the gates it did not measure and why ([`not_measured`]), printed and written to
//! `target/budgets/not-measured-<command>.txt`: a gate left out is said, never passed silently.

use std::path::{Path, PathBuf};

/// The measurements of each run, with what makes them.
struct Run {
    /// A short name, also the folder under `target/budgets/`.
    name: &'static str,
    /// The `cargo nextest run` arguments after `run`; empty for [`INSTRUCTIONS`], which runs callgrind.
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

/// [`LIVE_MEMORY`] on a machine with the full content's checkout ([`FULL_CONTENT_ENV`]): its gates too.
const LIVE_MEMORY_FULL: Run = Run {
    name: LIVE_MEMORY.name,
    args: LIVE_MEMORY.args,
    budgeted: &[
        "start_ms",
        "idle_server_rss_bytes",
        "extra_channel_rss_bytes",
        "idle_session_bytes",
        "full_content_start_ms",
        "full_content_idle_server_rss_bytes",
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

/// The instruction count of one walk-shaped packet: `benches/benches/dispatch.rs` under callgrind.
const INSTRUCTIONS: Run = Run {
    name: "instructions",
    args: &[],
    budgeted: &["packet_dispatch_instructions"],
};

/// The `iai-callgrind` version of `benches/Cargo.toml`; its runner binary must be the same.
pub const IAI_CALLGRIND_VERSION: &str = "0.16.2";

/// `xtask mem [--sim]`.
pub fn mem(root: &Path, sim_only: bool) -> crate::Result<()> {
    if sim_only {
        run_all(root, &[SIM], &[], "mem-sim")
    } else {
        let full_content = full_content();
        run_all(
            root,
            &[SIM, if full_content { LIVE_MEMORY_FULL } else { LIVE_MEMORY }],
            &not_measured(Command::Mem, full_content),
            "mem",
        )
    }
}

/// `xtask bench`.
pub fn bench(root: &Path) -> crate::Result<()> {
    let full_content = full_content();
    run_all(
        root,
        &[DISPATCH, STEP, INSTRUCTIONS],
        &not_measured(Command::Bench, full_content),
        "bench",
    )
}

/// The variable that names the full content's checkout for the live measurements (`budgets.md` §2).
pub const FULL_CONTENT_ENV: &str = "NOSVIBE_FULL_CONTENT";

/// Whether [`FULL_CONTENT_ENV`] names a checkout.
fn full_content() -> bool {
    std::env::var_os(FULL_CONTENT_ENV).is_some_and(|dir| !dir.is_empty())
}

/// The command whose unmeasured gates [`not_measured`] lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `xtask mem` (live).
    Mem,
    /// `xtask bench`.
    Bench,
}

/// The gates of plan §11 and decision D26 that `command` does not measure on this machine, each with why. Printed
/// after the numbers and written to `target/budgets/not-measured-<command>.txt` (the nightly workflow turns each line into a
/// warning), so that a gate left out is never a silent pass.
#[must_use]
pub fn not_measured(command: Command, full_content: bool) -> Vec<String> {
    let mut gates = Vec::new();
    match command {
        Command::Mem => {
            if !full_content {
                gates.push(format!(
                    "full_content_start_ms and full_content_idle_server_rss_bytes: {FULL_CONTENT_ENV} names no \
                     content checkout on this machine, so only the synthetic content ran (budgets.md §2)"
                ));
            }
            gates.push(
                "allocations per walk: the movement system is batch B's; the bench system's mv stands in \
                 (budgets.md open question 3)"
                    .to_owned(),
            );
        }
        Command::Bench => {
            gates.push(
                "step_p99_ns with walking bots (checked walks, mv to 99 others): the movement system is batch B's; \
                 the number is 100 sessions' inbound traffic (budgets.md open question 3)"
                    .to_owned(),
            );
            gates.push(
                "packet_dispatch_instructions of movement's own walk: the bench system's mv stands in until batch B \
                 (budgets.md §4)"
                    .to_owned(),
            );
        }
    }
    gates
}

/// Every measurement a run of `xtask mem` or `xtask bench` must report: each needs a budget.
#[must_use]
pub fn required() -> Vec<&'static str> {
    [SIM, LIVE_MEMORY_FULL, DISPATCH, STEP, INSTRUCTIONS]
        .iter()
        .flat_map(|run| run.budgeted.iter().copied())
        .collect()
}

/// The names of `required` with no budget in `budgets`: a required measurement without one would be reported and
/// pass, whatever it measured.
pub fn unbudgeted<'a>(required: impl IntoIterator<Item = &'a str>, budgets: &crate::buildtime::Times) -> Vec<&'a str> {
    required
        .into_iter()
        .filter(|name| !budgets.contains_key(*name))
        .collect()
}

fn run_all(root: &Path, runs: &[Run], unmeasured: &[String], command: &str) -> crate::Result<()> {
    let budgets = crate::buildtime::load_section(root, "runtime")?;
    // Checked before anything is built or run: a missing budget fails the command, never a silent "reported only".
    let unset = unbudgeted(runs.iter().flat_map(|run| run.budgeted.iter().copied()), &budgets);
    if !unset.is_empty() {
        return Err(format!(
            "xtask/budgets.json (`runtime`) has no budget for {}: every required measurement needs one",
            unset.join(", ")
        ));
    }
    crate::slot::ensure()?;
    let mut failures = Vec::new();
    for run in runs {
        let dir = folder(root, run.name);
        let _ = std::fs::remove_dir_all(&dir);
        let ran = if run.args.is_empty() {
            println!("{}: benches/ under callgrind", run.name);
            instructions(root, &dir)
        } else {
            let mut command = crate::proc::cargo(root);
            command
                .args(["nextest", "run", "--no-tests=fail"])
                .args(run.args)
                .env(MEASUREMENTS_ENV, &dir);
            println!("{}: {}", run.name, run.args.join(" "));
            crate::proc::status(&mut command)
        };
        if let Err(error) = ran {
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
    let listed = root.join(format!("target/budgets/not-measured-{command}.txt"));
    let _ = std::fs::create_dir_all(root.join("target/budgets"));
    let _ = std::fs::write(
        &listed,
        unmeasured.iter().map(|gate| format!("{gate}\n")).collect::<String>(),
    );
    for gate in unmeasured {
        println!("budgets: NOT MEASURED: {gate}");
    }
    if failures.is_empty() {
        if unmeasured.is_empty() {
            println!("budgets: pass");
        } else {
            println!(
                "budgets: pass for what was measured; {} gates NOT MEASURED (above, and in {})",
                unmeasured.len(),
                listed.display()
            );
        }
        Ok(())
    } else {
        failures.iter().for_each(|failure| println!("budgets: {failure}"));
        Err(format!(
            "{} budget checks failed (xtask/budgets.json, `runtime`)",
            failures.len()
        ))
    }
}

/// Runs `benches/`'s `dispatch` benchmark under callgrind (optimised, its own workspace, its target under
/// `target/benches`) and writes its instruction count to `dir` as `packet_dispatch_instructions`.
fn instructions(root: &Path, dir: &Path) -> crate::Result<()> {
    crate::proc::output(std::process::Command::new("valgrind").arg("--version"))
        .map_err(|e| format!("valgrind is needed for the instruction counts: {e}"))?;
    // The runner is not meant to be started by hand (it says so and fails), so only its presence is checked here; the
    // benchmark's harness refuses a runner of another version with a message naming both.
    let missing = std::process::Command::new("iai-callgrind-runner")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    if missing {
        return Err(format!(
            "iai-callgrind-runner is needed: `cargo install iai-callgrind-runner --version {IAI_CALLGRIND_VERSION} \
             --locked`"
        ));
    }
    let mut command = crate::proc::cargo(root);
    command
        .args([
            "bench",
            "--locked",
            "--manifest-path",
            "benches/Cargo.toml",
            "--bench",
            "dispatch",
        ])
        .arg("--target-dir")
        .arg(root.join("target/benches"))
        .env("IAI_CALLGRIND_COLOR", "never");
    let out = crate::proc::output(&mut command)?;
    print!("{out}");
    let count = instruction_count(&out).ok_or("the benchmark printed no instruction count")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join("packet_dispatch_instructions");
    std::fs::write(&file, count.to_string()).map_err(|e| format!("{}: {e}", file.display()))
}

/// The first `Instructions:` number of an `iai-callgrind` report (`  Instructions:   4321|4300   (+0.465%)`).
#[must_use]
pub fn instruction_count(report: &str) -> Option<u64> {
    report.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("Instructions:")?;
        let number: String = rest.trim_start().chars().take_while(char::is_ascii_digit).collect();
        number.parse().ok()
    })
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
