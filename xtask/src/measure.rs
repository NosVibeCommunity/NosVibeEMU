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
//!   channel, idle in-world session (100 bots), and on the full game data (the repository's `data/`, or the folder
//!   [`FULL_CONTENT_ENV`] names) its start time, idle server, load from files, texts' heap bytes, one-portal and
//!   one-item reloads. Needs PostgreSQL (`persistence::scratch`).
//! - `bench`: optimised: the time of one packet through the shard (the bench system's walk-shaped packet,
//!   movement's own `walk`, and a `wear` with a swap), of one stat sheet rebuild, of the AI's map tick with 200
//!   monsters chasing 100 players and of one path search at its cap, the shard step p99 with 100 bots walking twice a
//!   second, then the same while the content is reloaded every 2 s with each shard's commit step, then among 200
//!   monsters (needs PostgreSQL), and the
//!   instruction counts of the same three packets under callgrind (the `benches/` workspace; needs valgrind and
//!   `iai-callgrind-runner` 0.16.2).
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
        "walk_allocations",
        "equip_allocations",
        "stat_recompute_allocations",
        "ai_tick_allocations",
        "hit_pipeline_allocations",
        "skill_dispatch_allocations",
        "mate_attack_allocations",
        "transform_allocations",
        "buff_cycle_allocations",
        "player_entity_bytes",
        "social_bytes_per_player",
        "bazaar_bytes_per_listing",
        "stat_sheet_bytes",
        "stat_sheet_transformed_bytes",
        "map_instance_bytes",
        "monster_entity_bytes",
        "mate_entity_bytes",
        "mate_sheet_bytes",
        "active_map_50_monsters_bytes",
        "cold_map_bytes",
        "idle_out_residue_bytes",
        "content_version_unshared_bytes",
        "content_version_unshared_bytes_item",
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

/// [`LIVE_MEMORY`] with the full game data (`data/`, or [`FULL_CONTENT_ENV`]): its gates too.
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
        "content_load_full_ms",
        "content_reload_one_ms",
        "content_text_bytes",
        "item_reload_one_ms",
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
        // One at a time: wall-clock timings measured in parallel slow each other down (an AI tick read 301 µs in
        // parallel against 75-99 µs alone, task 5.6's council fixes).
        "--test-threads",
        "1",
        "--no-fail-fast",
        "-E",
        "test(=cases::budgets::bench_packet_dispatch) | test(=cases::budgets::bench_walk_dispatch) \
         | test(=cases::budgets::bench_equip_dispatch) | test(=cases::budgets::bench_stat_recompute) \
         | test(=cases::budgets::bench_ai_tick) | test(=cases::budgets::bench_path_search) \
         | test(=cases::budgets::bench_skill_dispatch) | test(=cases::budgets::bench_buff_cycle) \
         | test(=cases::budgets::bench_mate_attack)",
    ],
    budgeted: &[
        "packet_dispatch_ns",
        "walk_dispatch_ns",
        "equip_dispatch_ns",
        "stat_recompute_ns",
        "ai_tick_ns",
        "path_search_ns",
        "skill_dispatch_ns",
        "buff_cycle_ns",
        "mate_attack_ns",
    ],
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
        "test(=cases::budgets::step) | test(=cases::budgets::durable)",
    ],
    budgeted: &[
        "durable_answer_ms",
        "step_p99_ns",
        "reload_step_p99_ns",
        "content_commit_step_ns",
        "busy_map_tick_p99_ns",
    ],
};

/// The instruction counts of `benches/benches/dispatch.rs` under callgrind, one per benchmark function, each written
/// as `<function>_instructions`.
const INSTRUCTIONS: Run = Run {
    name: "instructions",
    args: &[],
    budgeted: &[
        "packet_dispatch_instructions",
        "walk_dispatch_instructions",
        "equip_dispatch_instructions",
        "hit_pipeline_instructions",
    ],
};

/// The `iai-callgrind` version of `benches/Cargo.toml`; its runner binary must be the same.
pub const IAI_CALLGRIND_VERSION: &str = "0.16.2";

/// `xtask mem [--sim]`.
pub fn mem(root: &Path, sim_only: bool) -> crate::Result<()> {
    if sim_only {
        run_all(root, &[SIM], &[], "mem-sim")
    } else {
        let full_content = full_content(root);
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
    let full_content = full_content(root);
    run_all(
        root,
        &[DISPATCH, STEP, INSTRUCTIONS],
        &not_measured(Command::Bench, full_content),
        "bench",
    )
}

/// The variable that names another full content folder than the repository's `data/` for the measurements
/// (`budgets.md` §2).
pub const FULL_CONTENT_ENV: &str = "NOSVIBE_FULL_CONTENT";

/// Whether the full game data is there: [`FULL_CONTENT_ENV`] names a folder, or the repository has `data/`.
fn full_content(root: &Path) -> bool {
    std::env::var_os(FULL_CONTENT_ENV).is_some_and(|dir| !dir.is_empty()) || root.join("data/content.toml").is_file()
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
                    "full_content_start_ms, full_content_idle_server_rss_bytes, content_load_full_ms, \
                     content_reload_one_ms, content_text_bytes and item_reload_one_ms: the checkout has no data/ and \
                     {FULL_CONTENT_ENV} names no folder, so only the synthetic content ran (budgets.md §2)"
                ));
            }
        }
        // Every gate of `bench` runs on any machine with valgrind, the runner binary and PostgreSQL; without them the
        // command fails rather than skips.
        Command::Bench => {}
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

/// Runs `benches/`'s `dispatch` benchmarks under callgrind (optimised, its own workspace, its target under
/// `target/benches`) and writes each one's instruction count to `dir` as `<function>_instructions`.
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
    let counts = instruction_counts(&out);
    if counts.is_empty() {
        return Err("the benchmarks printed no instruction count".to_owned());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (function, count) in counts {
        let file = dir.join(format!("{function}_instructions"));
        std::fs::write(&file, count.to_string()).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

/// Each benchmark's function and its `Instructions:` number, from an `iai-callgrind` report: a benchmark's line
/// (`dispatch::dispatch::walk_dispatch accepted:warm_walks()`, its function last of the path before the space), then
/// its counts (`  Instructions:   4321|4300   (+0.465%)`).
#[must_use]
pub fn instruction_counts(report: &str) -> Vec<(String, u64)> {
    let mut counts = Vec::new();
    let mut function = None;
    for line in report.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("Instructions:") {
            let number: String = rest.trim_start().chars().take_while(char::is_ascii_digit).collect();
            if let (Some(function), Ok(number)) = (function.take(), number.parse()) {
                counts.push((function, number));
            }
        } else if !line.starts_with(' ')
            && let Some(path) = line.split(' ').next().filter(|path| path.contains("::"))
        {
            function = path.rsplit("::").next().map(str::to_owned);
        }
    }
    counts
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
