//! The scratch dev server's command (`docs/spec/toolkit/scenarios.md` §5): nothing the runner's environment says about
//! the server reaches it.

use scenario::scratch::{DATABASE_URL_VAR, TOKEN_VAR, create_private_dir, server_command, write_private};
use std::ffi::OsString;
use std::path::Path;

/// A shell set up for a shared development database (`NOSVIBE_DATABASE_URL`, a token, any other `NOSVIBE_*`): the
/// scratch server gets the scratch database and its own token, and none of the rest.
#[test]
fn an_inherited_override_does_not_reach_the_scratch_server() {
    let token = control::http::Token::new("scenario-test-token-0123456789abcdef0123").unwrap();
    let inherited = [
        "NOSVIBE_DATABASE_URL",
        "NOSVIBE_CONTROL_TOKEN",
        "NOSVIBE_SOMETHING_LATER",
        "PATH",
        "HOME",
    ]
    .map(OsString::from);
    let command = server_command(
        Path::new("server"),
        Path::new("server.toml"),
        &token,
        "postgres://localhost/nosvibe_scratch_1",
        inherited.into_iter(),
    );
    let value = |name: &str| testkit::server::child_value(&command, name);
    assert_eq!(
        value(DATABASE_URL_VAR),
        Some(Some("postgres://localhost/nosvibe_scratch_1".to_owned()))
    );
    assert_eq!(value(TOKEN_VAR), Some(Some(token.expose().to_owned())));
    assert_eq!(value("NOSVIBE_SOMETHING_LATER"), Some(None), "removed");
    assert_eq!(value("PATH"), None, "inherited as is");
    assert_eq!(value("HOME"), None, "inherited as is");
}

/// The scratch folder and its configuration (the database URL, maybe with a password) are this user's only, from
/// the moment they exist; neither is taken over when it is already there.
#[cfg(unix)]
#[test]
fn the_scratch_folder_and_configuration_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("scenario-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    create_private_dir(&dir).unwrap();
    let config = dir.join("server.toml");
    write_private(&config, "[database]\nurl = \"postgres://u:secret@db/x\"\n").unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let modes = (mode(&dir), mode(&config));
    let again = (create_private_dir(&dir).is_err(), write_private(&config, "x").is_err());
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(modes, (0o700, 0o600));
    assert_eq!(again, (true, true), "an existing folder or file is refused");
    assert!(text.contains("secret"), "the first text stays");
}

/// A signal while the scratch server starts: the start ends at the next check, and its teardown runs as for a server
/// that failed to start: the process stopped, the database dropped, the folder removed. (The flag is the process's:
/// nextest runs this test in a process of its own.)
#[cfg(unix)]
#[test]
fn a_signal_while_the_scratch_server_starts_still_tears_it_down() {
    use std::os::unix::fs::PermissionsExt;
    // A "server" that never listens, and stops cleanly on SIGTERM.
    let fake = std::env::temp_dir().join(format!("scenario-never-listens-{}", std::process::id()));
    std::fs::write(&fake, "#!/bin/sh\ntrap 'exit 0' TERM\nwhile :; do sleep 0.1; done\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let cancel = std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        scenario::cancel::request();
    });
    let started = std::time::Instant::now();
    let error = scenario::scratch::ScratchServer::start(&fake, Path::new("synthetic-content")).unwrap_err();
    cancel.join().unwrap();
    let _ = std::fs::remove_file(&fake);
    // Only the interruption: the teardown reported no problem (the server stopped cleanly, the database dropped).
    assert_eq!(error, scenario::cancel::INTERRUPTED);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    // Its folder is gone too.
    let prefix = format!("nosvibe-scenario-{}-", std::process::id());
    let folders = std::fs::read_dir(std::env::temp_dir()).unwrap();
    let left: Vec<_> = folders
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A signal while the scratch database is made, its server accepting and never speaking PostgreSQL: the start ends
/// soon with the interrupted outcome, nothing left behind (no creation was sent, no folder made, no process started).
#[test]
fn a_signal_while_the_scratch_database_connection_hangs_stops_the_start() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().take(4).collect();
        std::thread::sleep(std::time::Duration::from_secs(60));
        drop(held);
    });
    let slot = persistence::scratch::ScratchSlot::at(format!("postgres://scratch@{addr}/postgres"));
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        scenario::cancel::request();
    });
    let started = std::time::Instant::now();
    // The binary is never started: the start ends before it.
    let error = scenario::scratch::ScratchServer::start_in(
        &slot,
        Path::new("/nonexistent/server"),
        Path::new("synthetic-content"),
    )
    .unwrap_err();
    assert_eq!(error, scenario::cancel::INTERRUPTED);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(!slot.attempted(), "no creation was sent");
    let prefix = format!("nosvibe-scenario-{}-", std::process::id());
    let left: Vec<_> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
