//! `scenario run` as a process: what it reports and its exit status (`docs/spec/toolkit/scenarios.md` §6).

use crate::support::root;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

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

/// A scenario folder of this test's own (with `fixtures/`) holding one script, `spin`, that never ends.
pub fn spinning_suite(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nosvibe-scenario-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fixtures")).unwrap();
    std::fs::write(dir.join("spin.luau"), "while true do end\n").unwrap();
    dir
}

/// Starts `command`, sends it SIGINT once it runs, and waits for it to end (killed after 20 s); its exit status.
fn interrupt(mut command: Command) -> Option<i32> {
    let mut child = command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // The handlers are installed before anything is loaded or started.
    std::thread::sleep(Duration::from_millis(1500));
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the run did not stop after SIGINT");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Ctrl-C during a long run in the simulator: the run stops at the next check with an interrupted outcome and a
/// distinct status, the report written.
#[cfg(unix)]
#[test]
fn a_signal_stops_a_simulated_run_with_its_report() {
    let suite = spinning_suite("sigint");
    let path = report("sigint");
    let mut command = Command::new(env!("CARGO_BIN_EXE_scenario"));
    command
        .arg("run")
        .arg(&suite)
        .arg("--content")
        .arg(root().join("synthetic-content"))
        .arg("--report")
        .arg(&path);
    let started = Instant::now();
    let code = interrupt(command);
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&suite);
    assert_eq!(code, Some(i32::from(scenario::cancel::EXIT_INTERRUPTED)), "{written}");
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    assert!(written.contains("fail spin interrupted by a signal"), "{written}");
    assert!(written.contains("error interrupted by a signal"), "{written}");
}

/// Ctrl-C during a live run: the teardown still lets the server's clock run again (`time.freeze off` after the
/// run's own `time.freeze on`).
#[cfg(unix)]
#[test]
fn a_signal_during_a_live_run_still_releases_the_clock() {
    use crate::cases::live_mcp::endpoint;
    use serde_json::json;
    let (mcp, calls) = endpoint(|name, _| match name {
        // A running clock refuses to advance by nothing; the run freezes it, then lets it go.
        "time.advance" => Some((crate::cases::live_mcp::runs(), true)),
        "time.freeze" => Some((json!({}).to_string(), false)),
        _ => None,
    });
    let suite = spinning_suite("live");
    let path = report("live");
    let mut command = Command::new(env!("CARGO_BIN_EXE_scenario"));
    command
        .arg("run")
        .arg(&suite)
        .args(["--live", "127.0.0.1:9", "--mcp", &mcp.to_string(), "--report"])
        .arg(&path)
        .env(scenario::scratch::TOKEN_VAR, "scenario-test-token-0123456789abcdef0123");
    let code = interrupt(command);
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&suite);
    assert_eq!(code, Some(i32::from(scenario::cancel::EXIT_INTERRUPTED)), "{written}");
    assert!(written.contains("fail spin interrupted by a signal"), "{written}");
    assert_eq!(
        calls.lock().unwrap().get("time.freeze").copied(),
        Some(2),
        "frozen, then let go: {written}"
    );
}
