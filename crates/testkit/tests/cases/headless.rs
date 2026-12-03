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

/// Council round 3 of Phase 2: the arguments were read with `std::env::args`, which panics on one that is not valid
/// UTF-8 and prints its bytes (a secret given by mistake) before the redacting report runs. Such an argument is
/// reported by its position only, flag or value.
#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_not_printed() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let secret = OsStr::from_bytes(b"hunter2\xff");
    for (args, position) in [
        (vec![OsStr::new("--login"), OsStr::new("127.0.0.1:9"), secret], 3),
        (vec![OsStr::new("--account"), secret], 2),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_headless"))
            .args(&args)
            .env_remove("HEADLESS_SECRET")
            .stdin(Stdio::null())
            .output()
            .expect("running headless");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(
            stderr.contains(&format!("argument {position} is not valid UTF-8")),
            "{stderr}"
        );
        assert!(
            !stderr.contains("hunter2") && !stdout.contains("hunter2"),
            "{stderr}{stdout}"
        );
    }
}
