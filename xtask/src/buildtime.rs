//! `xtask buildtime [--check] [--compare-jobs]`: build times against the budgets in `xtask/budgets.json` (plan §5.1,
//! task 0.9), and whether sccache hits across worktrees.
//!
//! Everything is measured on the committed `HEAD`, in two temporary `git worktree`s under the system temporary
//! directory, each with its own target directory. The live source tree and its target directory are never touched,
//! and both worktrees are removed at the end, also when a build fails. A run killed before that leaves them behind;
//! the next run removes them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Seconds per measurement, by name. Budgets use the same names.
pub type Times = BTreeMap<String, f64>;

/// `target/buildtime.json`: the measurements and the commit they were taken at, so evidence for another commit does
/// not reuse them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Measurements {
    pub commit: String,
    pub times: Times,
}

/// The one-line change for the incremental measurements, made in the temporary worktree only.
const PROBE: &str = "pub fn buildtime_probe() {} // xtask-buildtime-probe";
/// The incremental measurement in a game system: the first system crate in name order, or `game` (which lists the
/// systems, so it sits where a system's change lands) while there is none. Built with `testkit` as well as `server`:
/// both reach the systems through `game`.
pub const INCREMENTAL_SYSTEM: &str = "incremental_system";
const SYSTEM_PACKAGES: [&str; 4] = ["-p", "server", "-p", "testkit"];
const GAME_LIB: &str = "crates/game/src/lib.rs";
/// The incremental measurement in the crate everything depends on.
const INCREMENTAL_IDS: &str = "incremental_ids";
const IDS_LIB: &str = "crates/ids/src/lib.rs";
/// The temporary directory of a run is `<temp>/<SCRATCH_PREFIX><pid>`.
pub const SCRATCH_PREFIX: &str = "nosvibe-buildtime-";
/// Cache hits of a clean workspace build in a second worktree, after the same commit was built in the first one.
pub const CROSS_HITS: &str = "cross_worktree_sccache_hits";
pub const CROSS_MISSES: &str = "cross_worktree_sccache_misses";

pub fn run(root: &Path, check: bool, compare_jobs: bool) -> crate::Result<()> {
    crate::slot::ensure()?;
    let git = |args: &[&str]| crate::proc::git(root, args);
    remove_stale_scratch(root)?;
    // Left by versions of this command that measured in the live target directory.
    remove_dir(&root.join("target/buildtime"))?;

    let head = git(&["rev-parse", "HEAD"])?;
    let scratch = Scratch::new(root)?;
    println!(
        "buildtime: measuring HEAD {head} in temporary worktrees under {}",
        scratch.dir.display()
    );
    if !git(&["status", "--porcelain"])?.is_empty() {
        println!("buildtime: uncommitted changes are not measured");
    }
    let first = scratch.add("a", &head)?;
    let no_sccache = [("RUSTC_WRAPPER", ""), ("CARGO_BUILD_RUSTC_WRAPPER", "")];

    let mut times = Times::new();
    // 3 jobs per slot was rejected in decision 0002; the comparison only runs on request.
    let jobs: &[&str] = if compare_jobs { &["3", "6"] } else { &["6"] };
    for jobs in jobs {
        let env = [no_sccache[0], no_sccache[1], ("CARGO_BUILD_JOBS", jobs)];
        clean(&first)?;
        times.insert(
            format!("clean_no_sccache_jobs{jobs}"),
            build(&first, &["--workspace"], &env)?,
        );
    }
    // The first build fills sccache (it may already be warm); the second is the measurement.
    for _ in 0..2 {
        clean(&first)?;
        times.insert("clean_sccache_warm".into(), build(&first, &["--workspace"], &[])?);
    }
    // Each probe stays in place: the worktree is thrown away, so nothing is restored or rebuilt.
    let system = system_probe(&first)?;
    println!("buildtime: {INCREMENTAL_SYSTEM} probes {system}");
    let probed: [(&str, &str, &[&str]); 2] = [
        (INCREMENTAL_SYSTEM, &system, &SYSTEM_PACKAGES),
        (INCREMENTAL_IDS, IDS_LIB, &["-p", "server"]),
    ];
    for (name, file, packages) in probed {
        // Unmeasured: the packages as the inner loop builds them. A build of a package set after the `--workspace`
        // build recompiles `proto-derive` and its dependents with no change at all (the proc-macro's unit differs
        // between the two selections), which is not what a one-line change costs.
        build(&first, packages, &[])?;
        let path = first.join(file);
        write(&path, &format!("{}{PROBE}\n", read(&path)?))?;
        times.insert(name.into(), build(&first, packages, &[])?);
    }

    // The same commit from a second worktree: dependencies come from the same registry paths, so they should hit.
    let second = scratch.add("b", &head)?;
    let before = sccache_stats();
    build(&second, &["--workspace"], &[])?;
    let cross = match (before, sccache_stats()) {
        (Some(before), Some(after)) => Some(after.since(&before)),
        _ => None,
    };
    drop(scratch);

    if let Some(cross) = &cross {
        times.insert(CROSS_HITS.into(), cross.hits as f64);
        times.insert(CROSS_MISSES.into(), cross.misses as f64);
    }
    let measurements = Measurements {
        commit: head.clone(),
        times,
    };
    let json = serde_json::to_string_pretty(&measurements).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root.join("target")).map_err(|e| e.to_string())?;
    write(&root.join("target/buildtime.json"), &(json + "\n"))?;
    let Measurements { times, .. } = measurements;
    let budgets = load_budgets(root)?;
    for (name, seconds) in times.iter().filter(|(name, _)| !name.starts_with("cross_worktree")) {
        let budget = budgets.get(name).map_or("no budget".into(), |b| format!("budget {b}s"));
        println!(
            "buildtime: {name:<24} {seconds:>7.1}s  ({budget}; ×1.5 rounded up: {}s)",
            budget_for(*seconds)
        );
    }
    let mut failures = over_budget(&times, &budgets);
    match &cross {
        Some(cross) => println!(
            "buildtime: sccache, clean build in a second worktree: {} hits, {} misses (counters of the sccache server, \
             which other builds of this user may also feed)",
            cross.hits, cross.misses
        ),
        None => println!("buildtime: sccache, second worktree: not measured (`sccache --show-stats` failed)"),
    }
    if let Some(problem) = cross_worktree_problem(cross.as_ref()) {
        failures.push(problem);
    }
    println!("buildtime: written to target/buildtime.json");
    failures.iter().for_each(|line| println!("buildtime: {line}"));
    if check && !failures.is_empty() {
        return Err(format!(
            "{} build-time checks failed (budgets in xtask/budgets.json, sccache across worktrees)",
            failures.len()
        ));
    }
    Ok(())
}

/// A budget from a measurement: × 1.5, rounded up to a whole second.
pub fn budget_for(seconds: f64) -> f64 {
    (seconds * 1.5).ceil()
}

/// One line per budget that a measurement exceeds or that was not measured.
pub fn over_budget(measured: &Times, budgets: &Times) -> Vec<String> {
    budgets
        .iter()
        .filter_map(|(name, budget)| match measured.get(name) {
            None => Some(format!("{name}: not measured (budget {budget}s)")),
            Some(seconds) if seconds > budget => Some(format!("{name}: {seconds:.1}s exceeds the budget of {budget}s")),
            Some(_) => None,
        })
        .collect()
}

/// sccache must serve a second worktree of the same commit from the cache (task 0.9).
pub fn cross_worktree_problem(cross: Option<&CacheCounts>) -> Option<String> {
    match cross {
        None => Some("sccache across worktrees: not measured".to_owned()),
        Some(cross) if cross.hits == 0 => Some(format!(
            "sccache across worktrees: no hits ({} misses); check that cargo runs rustc through sccache",
            cross.misses
        )),
        Some(_) => None,
    }
}

/// The `build` section of `xtask/budgets.json` (seconds by measurement).
pub fn load_budgets(root: &Path) -> crate::Result<Times> {
    load_section(root, "build")
}

/// One section of `xtask/budgets.json`: `build` (seconds), `runtime` (the budgets of plan §11, units in the names,
/// `docs/spec/toolkit/budgets.md`).
pub fn load_section(root: &Path, section: &str) -> crate::Result<Times> {
    let mut file: BTreeMap<String, Times> = serde_json::from_str(&read(&root.join("xtask/budgets.json"))?)
        .map_err(|e| format!("xtask/budgets.json: {e}"))?;
    file.remove(section)
        .ok_or_else(|| format!("xtask/budgets.json has no `{section}` section"))
}

/// The last measurements, if `xtask buildtime` ran in this target directory.
pub fn load_measurements(root: &Path) -> Option<Measurements> {
    serde_json::from_str(&std::fs::read_to_string(root.join("target/buildtime.json")).ok()?).ok()
}

/// Cache hits and misses of the sccache server, all languages together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheCounts {
    pub hits: u64,
    pub misses: u64,
}

impl CacheCounts {
    /// Reads `sccache --show-stats --stats-format=json`.
    pub fn parse(json: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(json).ok()?;
        let sum = |field: &str| -> Option<u64> {
            let counts = value.get("stats")?.get(field)?.get("counts")?.as_object()?;
            Some(counts.values().filter_map(serde_json::Value::as_u64).sum())
        };
        Some(Self {
            hits: sum("cache_hits")?,
            misses: sum("cache_misses")?,
        })
    }

    fn since(&self, before: &Self) -> Self {
        Self {
            hits: self.hits.saturating_sub(before.hits),
            misses: self.misses.saturating_sub(before.misses),
        }
    }
}

fn sccache_stats() -> Option<CacheCounts> {
    let mut command = std::process::Command::new("sccache");
    let json = crate::proc::output(command.args(["--show-stats", "--stats-format=json"])).ok()?;
    CacheCounts::parse(&json)
}

/// `cargo build --quiet <args>` in a worktree, into its own target directory; the seconds it took.
fn build(worktree: &Path, args: &[&str], env: &[(&str, &str)]) -> crate::Result<f64> {
    let mut command = crate::proc::cargo(worktree);
    command
        .args(["build", "--quiet"])
        .args(args)
        .env("CARGO_TARGET_DIR", worktree.join("target"))
        .envs(env.iter().copied());
    let start = Instant::now();
    crate::proc::status(&mut command)?;
    Ok(start.elapsed().as_secs_f64())
}

fn clean(worktree: &Path) -> crate::Result<()> {
    remove_dir(&worktree.join("target"))
}

/// The temporary directory of one run and the worktrees in it; dropping it removes both, also after an error.
struct Scratch {
    root: PathBuf,
    dir: PathBuf,
    worktrees: std::cell::RefCell<Vec<PathBuf>>,
}

impl Scratch {
    fn new(root: &Path) -> crate::Result<Self> {
        let dir = std::env::temp_dir().join(format!("{SCRATCH_PREFIX}{}", std::process::id()));
        remove_dir(&dir)?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        Ok(Self {
            root: root.to_path_buf(),
            dir,
            worktrees: Default::default(),
        })
    }

    /// A detached worktree of `commit` in `<dir>/<name>`.
    fn add(&self, name: &str, commit: &str) -> crate::Result<PathBuf> {
        let path = self.dir.join(name);
        let text = path.to_string_lossy().into_owned();
        crate::proc::git(&self.root, &["worktree", "add", "--detach", "--quiet", &text, commit])?;
        self.worktrees.borrow_mut().push(path.clone());
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for path in self.worktrees.borrow().iter() {
            let text = path.to_string_lossy();
            if let Err(e) = crate::proc::git(&self.root, &["worktree", "remove", "--force", &text]) {
                eprintln!("buildtime: {e}");
            }
        }
        if let Err(e) = remove_dir(&self.dir) {
            eprintln!("buildtime: {e}");
        }
        let _ = crate::proc::git(&self.root, &["worktree", "prune"]);
    }
}

/// Removes the worktrees and directories of earlier runs whose process no longer exists: every stale worktree first,
/// then their directories (a run leaves two worktrees in one directory), then git's records of them.
pub fn remove_stale_scratch(root: &Path) -> crate::Result<()> {
    let git = |args: &[&str]| crate::proc::git(root, args);
    git(&["worktree", "prune"])?;
    let list = git(&["worktree", "list", "--porcelain"])?;
    let stale: Vec<&Path> = list
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(Path::new)
        .filter(|path| path.parent().is_some_and(is_stale))
        .collect();
    for path in &stale {
        git(&["worktree", "remove", "--force", &path.to_string_lossy()])?;
        println!("buildtime: removed {} left by an interrupted run", path.display());
    }
    let dirs: std::collections::BTreeSet<&Path> = stale.iter().filter_map(|path| path.parent()).collect();
    for dir in dirs {
        remove_dir(dir)?;
    }
    git(&["worktree", "prune"])?;
    Ok(())
}

/// A scratch directory whose process is gone.
fn is_stale(dir: &Path) -> bool {
    dir.parent() == Some(std::env::temp_dir().as_path())
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(SCRATCH_PREFIX))
            .and_then(|pid| pid.parse::<u32>().ok())
            .is_some_and(|pid| pid != std::process::id() && !Path::new(&format!("/proc/{pid}")).exists())
}

fn remove_dir(path: &Path) -> crate::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("removing {}: {e}", path.display())),
        _ => Ok(()),
    }
}

fn read(path: &Path) -> crate::Result<String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

fn write(path: &Path, text: &str) -> crate::Result<()> {
    std::fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}

/// The file [`INCREMENTAL_SYSTEM`] changes in the worktree at `root`: `crates/systems/<first>/src/lib.rs` in name
/// order, or `game`'s while no system exists.
pub fn system_probe(root: &Path) -> crate::Result<String> {
    let systems = root.join("crates/systems");
    let mut names = Vec::new();
    if systems.is_dir() {
        let entries = std::fs::read_dir(&systems).map_err(|e| format!("reading {}: {e}", systems.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("reading {}: {e}", systems.display()))?;
            if entry.path().join("src/lib.rs").is_file() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    names.sort();
    Ok(names.first().map_or_else(
        || GAME_LIB.to_owned(),
        |name| format!("crates/systems/{name}/src/lib.rs"),
    ))
}
