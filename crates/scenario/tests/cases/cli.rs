//! `scenario run` as a process: what it reports and its exit status (`docs/spec/toolkit/scenarios.md` §6).

use crate::support::root;
use std::path::PathBuf;
use std::process::Command;

/// A report file of this test's own.
fn report(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nosvibe-scenario-cli-{name}-{}.txt", std::process::id()))
}

/// A selection without a script (the fixtures' folder) is not 0 of 0 passed: it is an error, said before a server
/// starts (the scratch binary given here does not exist, and is never tried).
#[test]
fn a_selection_without_scenarios_is_an_error_before_any_server_starts() {
    for scratch in [None, Some("/nonexistent/server")] {
        let path = report(if scratch.is_some() { "empty-scratch" } else { "empty" });
        let mut command = Command::new(env!("CARGO_BIN_EXE_scenario"));
        command
            .arg("run")
            .arg(root().join("scenarios/fixtures"))
            .arg("--report")
            .arg(&path);
        if let Some(binary) = scratch {
            command.args(["--scratch", binary]);
        }
        let output = command.output().unwrap();
        let written = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains("no scenario in"), "{stderr}");
        assert!(
            written.lines().any(|line| line.starts_with("error no scenario in")),
            "{written}"
        );
    }
}
