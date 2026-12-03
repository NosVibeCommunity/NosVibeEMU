//! `xtask buildtime [--check]`: build times against the budgets in `xtask/budgets.json` (plan §5.1, task 0.9).
//! Builds go to `target/buildtime`, so the normal target directory stays warm.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Seconds per measurement, by name. Budgets use the same names.
pub type Times = BTreeMap<String, f64>;

/// The one-line change for the incremental measurements, removed again afterwards.
const PROBE: &str = "pub fn buildtime_probe() {} // xtask-buildtime-probe";
const PROBED: [(&str, &str); 2] = [
    ("incremental_canary", "crates/systems/canary/src/lib.rs"),
    ("incremental_ids", "crates/ids/src/lib.rs"),
];

pub fn run(root: &Path, check: bool) -> crate::Result<()> {
    crate::slot::ensure()?;
    // A run killed during an incremental measurement leaves its probe line behind; remove it first.
    for (_, file) in PROBED {
        let path = root.join(file);
        let text = read(&path)?;
        if text.contains(PROBE) {
            write(&path, &text.replace(&format!("{PROBE}\n"), ""))?;
        }
    }
    let target = root.join("target/buildtime");
    let build = |args: &[&str], env: &[(&str, &str)]| -> crate::Result<f64> {
        let mut command = crate::proc::cargo(root);
        command
            .args(["build", "--quiet"])
            .args(args)
            .env("CARGO_TARGET_DIR", &target)
            .envs(env.iter().copied());
        let start = Instant::now();
        crate::proc::status(&mut command)?;
        Ok(start.elapsed().as_secs_f64())
    };
    let clean = || {
        std::fs::remove_dir_all(&target).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e.to_string())
            }
        })
    };
    let no_sccache = [("RUSTC_WRAPPER", ""), ("CARGO_BUILD_RUSTC_WRAPPER", "")];

    let mut times = Times::new();
    for jobs in ["3", "6"] {
        clean()?;
        let env = [no_sccache[0], no_sccache[1], ("CARGO_BUILD_JOBS", jobs)];
        times.insert(format!("clean_no_sccache_jobs{jobs}"), build(&["--workspace"], &env)?);
    }
    // The first run fills sccache (it may already be warm); the second is the measurement.
    for _ in 0..2 {
        clean()?;
        times.insert("clean_sccache_warm".into(), build(&["--workspace"], &[])?);
    }
    for (name, file) in PROBED {
        let probe = Probe::add(root.join(file))?;
        let seconds = build(&["-p", "server"], &[]);
        drop(probe);
        times.insert(name.into(), seconds?);
        build(&["-p", "server"], &[])?; // Rebuild the restored file, so the next measurement starts clean.
    }

    let json = serde_json::to_string_pretty(&times).map_err(|e| e.to_string())?;
    write(&root.join("target/buildtime.json"), &(json + "\n"))?;
    let budgets = load_budgets(root)?;
    for (name, seconds) in &times {
        let budget = budgets.get(name).map_or("no budget".into(), |b| format!("budget {b}s"));
        println!(
            "buildtime: {name:<24} {seconds:>7.1}s  ({budget}; ×1.5 rounded up: {}s)",
            budget_for(*seconds)
        );
    }
    println!("buildtime: written to target/buildtime.json");
    let over = over_budget(&times, &budgets);
    over.iter().for_each(|line| println!("buildtime: {line}"));
    if check && !over.is_empty() {
        return Err(format!(
            "{} build-time budgets exceeded (xtask/budgets.json)",
            over.len()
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

pub fn load_budgets(root: &Path) -> crate::Result<Times> {
    serde_json::from_str(&read(&root.join("xtask/budgets.json"))?).map_err(|e| format!("xtask/budgets.json: {e}"))
}

/// The last measurements, if `xtask buildtime` ran in this target directory.
pub fn load_measurements(root: &Path) -> Option<Times> {
    serde_json::from_str(&std::fs::read_to_string(root.join("target/buildtime.json")).ok()?).ok()
}

/// A probe line appended to a source file; dropping it restores the file, also when the build fails or panics.
struct Probe {
    path: PathBuf,
    original: String,
}

impl Probe {
    fn add(path: PathBuf) -> crate::Result<Self> {
        let original = read(&path)?;
        write(&path, &format!("{original}{PROBE}\n"))?;
        Ok(Self { path, original })
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if let Err(e) = write(&self.path, &self.original) {
            eprintln!("buildtime: could not restore {}: {e}", self.path.display());
        }
    }
}

fn read(path: &Path) -> crate::Result<String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

fn write(path: &Path, text: &str) -> crate::Result<()> {
    std::fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}
