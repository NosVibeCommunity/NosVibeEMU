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
