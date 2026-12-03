//! The headless binary's command line: a secret given by mistake as an argument is never printed back.

use std::process::{Command, Stdio};

#[test]
fn an_unknown_argument_is_not_printed() {
    // `--password` takes no value: `hunter2` is an unknown argument, reported by its position only.
    let output = Command::new(env!("CARGO_BIN_EXE_headless"))
        .args(["--login", "127.0.0.1:9", "--account", "alice", "--password", "hunter2"])
        .env_remove("HEADLESS_SECRET")
        .stdin(Stdio::null())
        .output()
        .expect("running headless");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains("argument 6 is not understood"), "{stderr}");
    assert!(
        !stderr.contains("hunter2") && !stdout.contains("hunter2"),
        "{stderr}{stdout}"
    );
}
