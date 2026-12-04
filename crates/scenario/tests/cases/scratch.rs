//! The scratch dev server's command (`docs/spec/toolkit/scenarios.md` §5): nothing the runner's environment says about
//! the server reaches it.

use scenario::scratch::{DATABASE_URL_VAR, TOKEN_VAR, server_command};
use std::ffi::{OsStr, OsString};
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
    let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
    let value = |name: &str| {
        envs.iter()
            .find(|(key, _)| *key == OsStr::new(name))
            .map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    };
    assert_eq!(
        value(DATABASE_URL_VAR),
        Some(Some("postgres://localhost/nosvibe_scratch_1".to_owned()))
    );
    assert_eq!(value(TOKEN_VAR), Some(Some(token.expose().to_owned())));
    assert_eq!(value("NOSVIBE_SOMETHING_LATER"), Some(None), "removed");
    assert_eq!(value("PATH"), None, "inherited as is");
    assert_eq!(value("HOME"), None, "inherited as is");
}
