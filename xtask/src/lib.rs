//! The workspace's task runner (`cargo xtask <command>`, see `AGENTS.md` §3). The logic lives here so the integration
//! tests can reach it; `main.rs` only forwards the arguments. One module per command.

pub mod affected;
pub mod args;
pub mod buildtime;
pub mod check;
pub mod council;
pub mod deps_check;
pub mod measure;
pub mod metadata;
pub mod proc;
pub mod scenarios;
pub mod slot;
pub mod verify;

use std::path::{Path, PathBuf};

/// Errors are messages for the person or agent at the terminal; nothing recovers from them.
pub type Result<T> = std::result::Result<T, String>;

/// The workspace root: `xtask` always runs from its own source tree.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// Runs one command line (without the program name).
pub fn run(args: &[String]) -> Result<()> {
    match args::parse(args)? {
        args::Command::Help => {
            print!("{}", args::USAGE);
            Ok(())
        }
        args::Command::Check { affected, base } => {
            let scope = if affected {
                Some(affected::resolve(&root(), base.as_deref())?)
            } else {
                None
            };
            check::run(&root(), scope.as_ref()).into_result()
        }
        args::Command::DepsCheck => deps_check::run(&root()),
        args::Command::Verify => verify::run(&root()),
        args::Command::CouncilPrepare { branch } => council::prepare(&root(), branch.as_deref()),
        args::Command::Buildtime { check, compare_jobs } => buildtime::run(&root(), check, compare_jobs),
        args::Command::Mem { sim } => measure::mem(&root(), sim),
        args::Command::Bench => measure::bench(&root()),
    }
}
