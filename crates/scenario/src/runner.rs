//! Running scenarios: one script in a Luau VM over a [`Backend`] ([`run_script`]); every scenario twice in the
//! simulator against its golden transcript ([`run_simulated`]); once live ([`run_live`], the whole suite with
//! [`run_live_suite`]).

use crate::api::{self, Session};
use crate::backend::Backend;
use crate::backend::live::{LiveBackend, LiveServer};
use crate::backend::sim::SimBackend;
use content::Content;
use mlua::{Lua, LuaOptions, StdLib, VmState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one run of a script may take on the wall clock before it is stopped (a loop that never ends).
pub const WALL_LIMIT: Duration = Duration::from_secs(120);
/// How much memory a script's VM may take.
pub const MEMORY_LIMIT: usize = 256 * 1024 * 1024;
/// The libraries a script has: no `os` (the wall clock and the date would make two runs differ), no `debug`.
fn libraries() -> StdLib {
    StdLib::COROUTINE | StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::BIT | StdLib::MATH | StdLib::BUFFER
}
/// The seed of `math.random`, so two runs draw the same numbers.
const MATH_SEED: u32 = 1;

/// A scenario: a script under the scenarios' folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    /// Its name: its path under the folder without `.luau` (`presence/enter_map`).
    pub name: String,
    /// Its file.
    pub path: PathBuf,
}

impl Scenario {
    /// Its golden transcript: `<name>.transcript` beside the script.
    #[must_use]
    pub fn golden(&self) -> PathBuf {
        self.path.with_extension("transcript")
    }
}

/// Where scenarios live: the folder holding `fixtures/`, the scripts under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suite {
    /// The folder (`scenarios/`).
    pub root: PathBuf,
    /// The scenarios, by name.
    pub scenarios: Vec<Scenario>,
}

impl Suite {
    /// The fixtures' folder.
    #[must_use]
    pub fn fixtures(&self) -> PathBuf {
        self.root.join("fixtures")
    }
}

/// Finds the scenarios of `paths` (scripts, or folders searched for `*.luau` without the `*.d.luau` type
/// definitions) and their folder: the nearest one up from the first path that holds `fixtures/`.
///
/// # Errors
/// A message when a path does not exist, no folder holds `fixtures/`, or a script lies outside it.
pub fn discover(paths: &[PathBuf]) -> Result<Suite, String> {
    let first = paths.first().ok_or("no scenario given")?;
    let first = first.canonicalize().map_err(|e| format!("{}: {e}", first.display()))?;
    let root = first
        .ancestors()
        .find(|dir| dir.join("fixtures").is_dir())
        .ok_or_else(|| format!("no folder above {} holds fixtures/", first.display()))?
        .to_path_buf();
    let mut files = Vec::new();
    for path in paths {
        let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        collect(&path, &mut files).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    files.sort();
    files.dedup();
    let mut scenarios = Vec::with_capacity(files.len());
    for path in files {
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| format!("{} is outside {}", path.display(), root.display()))?;
        let name = relative.with_extension("").to_string_lossy().replace('\\', "/");
        scenarios.push(Scenario { name, path });
    }
    Ok(Suite { root, scenarios })
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    } else {
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        if name.ends_with(".luau") && !name.ends_with(".d.luau") {
            files.push(path.to_path_buf());
        }
    }
    Ok(())
}

/// Runs a script on `backend`, then ends its world; the simulator's transcript, if any. Whether the script failed or
/// not, the world is ended (live mode lets every client go, so the next scenario starts clean).
///
/// # Errors
/// The failure as a message: the script's error with its line, or the world's.
pub fn run_script(
    name: &str,
    source: &str,
    fixtures: &Path,
    backend: Box<dyn Backend>,
) -> Result<Option<String>, String> {
    run_script_within(name, source, fixtures, backend, WALL_LIMIT)
}

/// [`run_script`] with another wall-clock limit than [`WALL_LIMIT`] (tests of the limit).
///
/// # Errors
/// As [`run_script`].
pub fn run_script_within(
    name: &str,
    source: &str,
    fixtures: &Path,
    backend: Box<dyn Backend>,
    limit: Duration,
) -> Result<Option<String>, String> {
    // One deadline for the run: the VM's interrupt stops a script that computes too long, and every wait the API makes
    // (inside a Rust callback, where the interrupt cannot run) is cut there.
    let deadline = Instant::now() + limit;
    let lua = Lua::new_with(libraries(), LuaOptions::new()).map_err(|e| format!("the Luau VM: {e}"))?;
    let ran = vm(&lua, name, deadline).and_then(|()| {
        lua.set_app_data(Session::new(backend, fixtures.to_path_buf(), deadline));
        lua.load(source).set_name(format!("@{name}.luau")).exec()
    });
    let Some(mut session) = lua.remove_app_data::<Session>() else {
        return Err(ran
            .err()
            .map_or_else(|| "the VM lost its session".to_owned(), |e| e.to_string()));
    };
    let finished = session.backend().finish();
    match (ran, finished) {
        (Err(error), Ok(_)) => Err(error.to_string()),
        (Err(error), Err(also)) => Err(format!("{error}\n(and ending the world: {also})")),
        (Ok(()), finished) => finished.map_err(|e| format!("ending the world: {e}")),
    }
}

/// Prepares a VM: limits, the API, the seed, then the sandbox (globals read-only; the script writes its own).
fn vm(lua: &Lua, name: &str, deadline: Instant) -> mlua::Result<()> {
    lua.set_memory_limit(MEMORY_LIMIT)?;
    lua.set_interrupt(move |_| {
        if crate::cancel::requested() {
            Err(mlua::Error::runtime(crate::cancel::INTERRUPTED))
        } else if Instant::now() > deadline {
            Err(mlua::Error::runtime(format!(
                "the scenario ran for more than {} s",
                WALL_LIMIT.as_secs()
            )))
        } else {
            Ok(VmState::Continue)
        }
    });
    api::install(lua)?;
    lua.load(format!("math.randomseed({MATH_SEED})"))
        .set_name(format!("@{name}:setup"))
        .exec()?;
    let globals = lua.globals();
    for removed in REMOVED_GLOBALS {
        globals.raw_set(*removed, mlua::Value::Nil)?;
    }
    lua.sandbox(true)
}

/// Base functions a script does not get: `require` reads files relative to the working directory, `loadstring`
/// compiles code at run time, `collectgarbage` and `gcinfo` read the VM's memory (which differs between runs).
/// Outside the spec's list (`docs/spec/toolkit/scenarios.md` §2).
pub const REMOVED_GLOBALS: &[&str] = &["require", "loadstring", "collectgarbage", "gcinfo"];

/// How a scenario ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It passed.
    Pass,
    /// It failed; why.
    Fail(String),
}

/// What the simulator rung does with golden transcripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Golden {
    /// Compares the transcript with the golden file.
    Check,
    /// Writes the transcript as the golden file.
    Bless,
}

/// The first line of a golden file, before the transcript.
fn golden_header(name: &str) -> String {
    format!("# {name}: the simulator's transcript (`cargo run -p scenario -- run --bless` rewrites it)\n")
}

/// Runs a scenario twice in the simulator on `content`, read from `folder`, and compares the two transcripts (plan
/// §15.5), then the first with its golden file (or writes it).
#[must_use]
pub fn run_simulated(
    suite: &Suite,
    scenario: &Scenario,
    content: &Arc<Content>,
    folder: &Path,
    golden: Golden,
) -> Outcome {
    let source = match std::fs::read_to_string(&scenario.path) {
        Ok(source) => source,
        Err(e) => return Outcome::Fail(format!("{}: {e}", scenario.path.display())),
    };
    let fixtures = suite.fixtures();
    let run = || -> Result<String, String> {
        // Each run's world gets a version object of its own (the tables shared): the suite's stays out of its store,
        // so the run releases its start version past `retain` as a server does.
        let start = Arc::new(content.share());
        let backend = SimBackend::new(start, Some(folder.to_owned())).map_err(|e| e.to_string())?;
        run_script(&scenario.name, &source, &fixtures, Box::new(backend)).map(Option::unwrap_or_default)
    };
    let first = match run() {
        Ok(transcript) => transcript,
        Err(error) => return failed(error),
    };
    let second = match run() {
        Ok(transcript) => transcript,
        Err(error) => return failed(format!("the second run failed: {error}")),
    };
    if let Some(difference) = first_difference(&first, &second) {
        return Outcome::Fail(format!("the two runs differ (plan §15.5): {difference}"));
    }
    let text = golden_header(&scenario.name) + &first;
    let path = scenario.golden();
    match golden {
        Golden::Bless => match std::fs::write(&path, &text) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(format!("writing {}: {e}", path.display())),
        },
        Golden::Check => match std::fs::read_to_string(&path) {
            Err(_) => Outcome::Fail(format!(
                "no golden transcript {}: run with --bless and review it",
                path.display()
            )),
            Ok(stored) => match first_difference(&stored, &text) {
                None => Outcome::Pass,
                Some(difference) => Outcome::Fail(format!(
                    "the transcript differs from {} ({difference}); if the change is meant, run with --bless and \
                     review the diff",
                    path.display()
                )),
            },
        },
    }
}

/// Where two texts first differ, by line: `line <n>: <first> | <second>`.
#[must_use]
pub fn first_difference(first: &str, second: &str) -> Option<String> {
    let (mut a, mut b) = (first.lines(), second.lines());
    for line in 1.. {
        match (a.next(), b.next()) {
            (None, None) => return None,
            (x, y) if x == y => {}
            (x, y) => {
                return Some(format!(
                    "line {line}: `{}` | `{}`",
                    x.unwrap_or("(end)"),
                    y.unwrap_or("(end)")
                ));
            }
        }
    }
    None
}

/// Runs a scenario once on a live server.
#[must_use]
pub fn run_live(suite: &Suite, scenario: &Scenario, server: &Arc<LiveServer>) -> Outcome {
    let source = match std::fs::read_to_string(&scenario.path) {
        Ok(source) => source,
        Err(e) => return Outcome::Fail(format!("{}: {e}", scenario.path.display())),
    };
    let backend = match LiveBackend::new(Arc::clone(server)) {
        Ok(backend) => backend,
        Err(e) => return Outcome::Fail(format!("the client's runtime: {e}")),
    };
    match run_script(&scenario.name, &source, &suite.fixtures(), Box::new(backend)) {
        Ok(_) => Outcome::Pass,
        Err(error) => failed(error),
    }
}

/// Runs every scenario of `suite` once on `server`, each outcome to `each`, then lets the server's clock run again if
/// the run froze it. A signal stops the run before the next scenario: none starts after it, the release still runs.
///
/// # Errors
/// When the clock cannot be let go.
pub fn run_live_suite(
    suite: &Suite,
    server: &Arc<LiveServer>,
    mut each: impl FnMut(&Scenario, &Outcome),
) -> Result<(), String> {
    for scenario in &suite.scenarios {
        if crate::cancel::requested() {
            break;
        }
        each(scenario, &run_live(suite, scenario, server));
    }
    server
        .release()
        .map_err(|error| format!("teardown: letting the server's clock run again: {error}"))
}

/// A scenario that failed with `error`: when a signal stopped the run, [`crate::cancel::INTERRUPTED`] instead (what
/// the script was doing then is not its failure).
fn failed(error: String) -> Outcome {
    if crate::cancel::requested() {
        Outcome::Fail(crate::cancel::INTERRUPTED.to_owned())
    } else {
        Outcome::Fail(error)
    }
}
