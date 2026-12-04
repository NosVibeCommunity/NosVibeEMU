//! Child processes: cargo and git.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// A `cargo` command in the workspace root, with `CARGO_BUILD_JOBS` set and the held build slot passed on.
pub fn cargo(root: &Path) -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root).env("CARGO_BUILD_JOBS", crate::slot::jobs());
    if let Some(index) = crate::slot::held() {
        command.env(crate::slot::HELD_ENV, index.to_string());
    }
    command
}

/// Runs a command with the terminal as its output; an error when it fails.
pub fn status(command: &mut Command) -> crate::Result<()> {
    let status = command
        .status()
        .map_err(|e| format!("starting {}: {e}", describe(command)))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} failed ({status})", describe(command)))
    }
}

/// Runs a command and returns its standard output; an error with its standard error when it fails.
pub fn output(command: &mut Command) -> crate::Result<String> {
    let out = command
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("starting {}: {e}", describe(command)))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{} failed: {}", describe(command), stderr.trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{}: output is not UTF-8: {e}", describe(command)))
}

/// `git <args>` in the workspace root; the trimmed standard output.
pub fn git(root: &Path, args: &[&str]) -> crate::Result<String> {
    output(Command::new("git").current_dir(root).args(args)).map(|s| s.trim_end().to_owned())
}

/// `12.3s`, or `2m 05s` from a minute on.
pub fn secs(duration: Duration) -> String {
    let total = duration.as_secs_f64();
    if total < 60.0 {
        format!("{total:.1}s")
    } else {
        format!("{}m {:02}s", total as u64 / 60, total as u64 % 60)
    }
}

fn describe(command: &Command) -> String {
    let mut words = vec![command.get_program().to_string_lossy().into_owned()];
    words.extend(command.get_args().map(|a| a.to_string_lossy().into_owned()));
    format!("`{}`", words.join(" "))
}
